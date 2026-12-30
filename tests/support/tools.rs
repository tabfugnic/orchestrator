use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::{exit, Command},
};

fn var(key: &str) -> String {
    env::var(key).unwrap()
}

fn git(args: &[&str]) -> String {
    let output = Command::new("git").args(args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end_matches('\n')
        .to_owned()
}

fn append(key: &str, line: &str) {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(var(key))
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

fn codex(args: &[String]) {
    assert_eq!(args[0], "exec");
    assert!(!Path::new("local-only").exists());
    assert!(!Path::new("greeting.txt").exists());
    assert!(env::var_os("LINEAR_API_KEY").unwrap_or_default().is_empty());
    let prompt = io::read_to_string(io::stdin()).unwrap();
    assert!(prompt.contains("Follow the instructions"));
    if args[2] == "read-only" {
        assert_eq!(args[3], "--ephemeral");
        assert!(prompt.starts_with("Check the exact greeting\n"));
        assert!(!prompt.contains("Candidate review instructions"));
        if prompt.contains("Worker verification for these commits: Stale") {
            assert!(prompt.contains("The base branch moved or disappeared"));
        }
        if prompt.contains("TEST-1") {
            assert!(prompt.contains("alpha\nWelcome users\nKeep greetings short"));
        }
        if prompt.contains("Added greeting") {
            exit(9);
        }
        let head = fs::read_to_string(var("HEAD_LOG")).unwrap();
        let base = git(&["rev-parse", "HEAD"]);
        assert!(prompt.contains(&format!("git diff {base} {}", head.trim())));
        match var("MODE").as_str() {
            "error" => {
                println!("Approve");
                exit(1);
            }
            "empty" => return,
            "unexplained" => {
                println!("Changes required");
                return;
            }
            "stale" => fs::write(var("HEAD_LOG"), "changed\n").unwrap(),
            _ => {}
        }
        if git(&["show", &format!("{}:greeting.txt", head.trim())]) == "hello" {
            println!("Approve");
        } else {
            println!("Changes required\ngreeting.txt:1 contains goodbye. Replace with hello to meet the request and check the first line.");
        }
        return;
    }

    assert_eq!(args[2], "workspace-write");
    assert!(prompt.starts_with("Base planner instructions\n\nBase worker instructions\n"));
    assert!(prompt.contains("Write hello to greeting.txt"));
    append("TRACE", env::current_dir().unwrap().to_str().unwrap());
    if prompt.contains("TEST-1") {
        let greeting = var("GREETING");
        if greeting == "goodbye" {
            // The worker must use both files from the base commit.
            fs::write("bin/verify", "exit 0\n").unwrap();
            fs::write("REVIEW.md", "Candidate review instructions").unwrap();
        }
        fs::write("greeting.txt", format!("{greeting}\n")).unwrap();
        println!("Added greeting");
    } else if prompt.contains("TEST-2") {
        println!("Nothing to change");
    } else if prompt.contains("TEST-3") {
        fs::write("broken", "partial\n").unwrap();
        eprintln!("agent error");
        exit(2);
    } else {
        exit(3);
    }
}

fn github(args: &[String]) {
    const URL: &str = "https://github.com/example/repo/pull/7";
    assert_eq!(args[0], "pr");
    match args[1].as_str() {
        "view" => print!("{}", fs::read_to_string(var("HEAD_LOG")).unwrap()),
        "comment" => {
            assert_eq!(args[2], URL);
            assert_eq!(args[3], "--body");
            if var("MODE") == "unpublished" {
                exit(1);
            }
            fs::write(var("REPORT"), format!("{}\n", args[4])).unwrap();
        }
        "create" => {
            let remote = git(&["ls-remote", "origin", &format!("refs/heads/{}", args[3])]);
            let (head, _) = remote.split_once('\t').unwrap();
            fs::write(var("HEAD_LOG"), format!("{head}\n")).unwrap();
            append("PR_LOG", &args.join(" "));
            println!("{URL}");
        }
        _ => exit(1),
    }
}

fn main() {
    let args: Vec<_> = env::args().collect();
    match Path::new(&args[0]).file_name().unwrap().to_str().unwrap() {
        "codex" => codex(&args[1..]),
        "gh" => github(&args[1..]),
        "post-receive" => {
            let input = io::read_to_string(io::stdin()).unwrap();
            let new = input.split_whitespace().nth(1).unwrap();
            git(&["update-ref", "refs/heads/stable", new]);
        }
        _ => panic!("Unknown test command"),
    }
}

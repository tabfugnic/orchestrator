#[path = "support/linear.rs"]
mod linear;

use linear::{Claim, Linear};
use std::{
    collections::HashSet,
    env, fs, io,
    net::TcpListener,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn poll(worker: &mut Command, linear: &mut Linear, expected: i32) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    worker.env(
        "LINEAR_ENDPOINT",
        format!("http://{}/graphql", listener.local_addr().unwrap()),
    );
    thread::scope(|scope| {
        let run = scope.spawn(|| worker.output().unwrap());
        while !run.is_finished() {
            match listener.accept() {
                Ok((stream, _)) => linear.respond(stream),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2))
                }
                Err(e) => panic!("Cannot accept Linear request. {e}"),
            }
        }
        let output = run.join().unwrap();
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    })
}

fn setup(root: &Path, repo: &Path) -> Command {
    let tools = root.join("tools");
    assert!(Command::new("rustc")
        .args(["--edition=2021", "tests/support/tools.rs", "-o"])
        .arg(&tools)
        .status()
        .unwrap()
        .success());
    for name in ["codex", "gh"] {
        symlink(&tools, root.join(name)).unwrap();
    }
    fs::create_dir_all(repo.join("bin")).unwrap();
    fs::write(repo.join("AGENTS.md"), "Write hello to greeting.txt").unwrap();
    fs::write(repo.join("PLANNER.md"), "Base planner instructions").unwrap();
    fs::write(repo.join("WORKER.md"), "Base worker instructions").unwrap();
    fs::write(repo.join("REVIEW.md"), "Check the exact greeting").unwrap();
    fs::write(
        repo.join("bin/verify"),
        r#"set -eu
test -z "${LINEAR_API_KEY:-}${GH_TOKEN:-}${GITHUB_TOKEN:-}${PRIVATE_VALUE:-}"
test ! -e local-only
test ! -e "$PRIVATE_PATH_SENTINEL"
echo "Checked $(git rev-parse HEAD) against $1"
cat greeting.txt
if grep -qx unavailable greeting.txt; then
    echo "Missing test tool"
    exit 127
fi
grep -qx hello greeting.txt
"#
        .replace(
            "$PRIVATE_PATH_SENTINEL",
            repo.join("local-only").to_str().unwrap(),
        ),
    )
    .unwrap();

    let mut worker = Command::new(env!("CARGO_BIN_EXE_orchestrator"));
    worker
        .arg("--once")
        .env(
            "PATH",
            format!("{}:{}", root.display(), env::var("PATH").unwrap()),
        )
        .env("NO_PROXY", "127.0.0.1")
        .env("TRACE", root.join("trace"))
        .env("PR_LOG", root.join("prs"))
        .env("PRIVATE_VALUE", "secret")
        .env("GH_TOKEN", "secret")
        .env("GITHUB_TOKEN", "secret")
        .env("LINEAR_API_KEY", "test-key")
        .env("LINEAR_TEAM_ID", "test-team")
        .env("REPO_PATH", repo)
        .env("BASE_BRANCH", "stable")
        .env("GREETING", "hello")
        .env("MODE", "ok")
        .env("HEAD_LOG", root.join("head"))
        .env("REPORT", root.join("review"));
    worker
}

#[test]
fn checks_blockers_before_claiming() {
    let root = tempfile::tempdir().unwrap();
    let mut worker = setup(root.path(), &root.path().join("repo"));
    let mut linear = Linear::new();
    // Stop at claim confirmation so the error identifies the selected issue.
    linear.claim = Claim::WrongState;
    linear.links[0].push(
        r#"{"type":"blocks","issue":{"state":{"type":"started"}}}"#
            .parse()
            .unwrap(),
    );
    linear.links[1].push(r#"{"type":"blocks","issue":null}"#.parse().unwrap());
    linear.links[2].push(r#"{"type":"related"}"#.parse().unwrap());
    let error = poll(&mut worker, &mut linear, 1);
    assert!(error.contains("TEST-2 skipped"), "{error}");
    assert!(error.contains("claim failed for TEST-3"), "{error}");

    linear.links[0][0]["issue"]["state"]["type"] = "completed".into();
    let error = poll(&mut worker, &mut linear, 1);
    assert!(error.contains("claim failed for TEST-1"), "{error}");
}

#[test]
fn worker_flow() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let repo = root.join("repo");
    let origin = root.join("remote.git");
    let mut worker = setup(root, &repo);
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "-b", "stable"]);
    git(&["config", "user.name", "Worker"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["clone", "-q", "--bare", ".", origin.to_str().unwrap()]);
    git(&["remote", "add", "origin", origin.to_str().unwrap()]);
    fs::write(repo.join("local-only"), "private").unwrap();

    let mut linear = Linear::new();
    let trace = root.join("trace");
    poll(&mut worker, &mut linear, 1);
    assert!(!trace.exists());
    linear.claim = Claim::WrongState;
    poll(&mut worker, &mut linear, 1);
    assert!(!trace.exists());
    linear.claim = Claim::Confirmed;
    fs::write(repo.join("PLANNER.md"), "Local planner draft").unwrap();
    fs::write(repo.join("WORKER.md"), "Local draft").unwrap();
    for expected in [0, 0, 1, 0] {
        poll(&mut worker, &mut linear, expected);
    }
    assert_eq!(
        linear.states,
        [
            "In Progress",
            "In Progress",
            "In Progress",
            "Backlog",
            "Todo"
        ]
    );
    let comments = &linear.comments;
    assert_eq!(
        comments
            .iter()
            .map(|c| c["issueId"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["1", "2", "3"]
    );
    assert!(comments[0]["body"]
        .as_str()
        .unwrap()
        .contains("https://github.com/example/repo/pull/7"));
    assert!(comments[2]["body"].as_str().unwrap().contains("Run failed"));
    assert!(comments[1]["body"]
        .as_str()
        .unwrap()
        .contains("without changes"));
    assert_eq!(
        fs::read_to_string(trace)
            .unwrap()
            .lines()
            .collect::<HashSet<_>>()
            .len(),
        3
    );
    assert_eq!(git(&["worktree", "list"]).matches('[').count(), 1);
    assert_eq!(
        git(&["status", "--porcelain"]),
        "M PLANNER.md\n M WORKER.md\n?? local-only"
    );
    let refs = git(&["ls-remote", "--heads", "origin", "codex/TEST-1-*"]);
    let branch = refs.split_whitespace().nth(1).unwrap();
    assert_eq!(
        git(&[
            "--git-dir",
            origin.to_str().unwrap(),
            "show",
            &format!("{branch}:greeting.txt")
        ]),
        "hello"
    );
    let branch_count = || git(&["ls-remote", "--heads", "origin"]).lines().count();
    assert_eq!(branch_count(), 2);
    let read = |name| fs::read_to_string(root.join(name)).unwrap();
    let pr = read("prs");
    assert_eq!(pr.matches("pr create").count(), 1);
    assert!(pr.contains("--base stable"));
    assert!(pr.contains("https://linear.app/test/1"));
    assert!(pr.contains("Added greeting"));
    let isolated = Command::new("/usr/bin/bwrap")
        .args(["--unshare-all", "--ro-bind", "/", "/", "true"])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let head = git(&["rev-parse", branch]);
    let verify = |candidate: &str, code: i32, status: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_orchestrator"))
            .env_clear()
            .env("REPO_PATH", &repo)
            .env("PRIVATE_VALUE", "secret")
            .env("POLL_SECONDS", "invalid")
            .args(["verify", &base, candidate])
            .output()
            .unwrap();
        let report = String::from_utf8(output.stdout).unwrap();
        assert!(
            report.contains(&format!("Base {base}\nHead {candidate}")),
            "{report}"
        );
        let (code, status) = if isolated {
            (code, status)
        } else {
            (2, "Unavailable")
        };
        assert_eq!(output.status.code(), Some(code), "{report}");
        assert!(
            report.ends_with(&format!("Independent verification — {status}\n")),
            "{report}"
        );
        if isolated {
            assert!(
                report.contains(&format!("Checked {candidate} against {base}")),
                "{report}"
            );
        }
    };
    verify(&head, 0, "Passed");
    if isolated {
        assert!(pr.contains("Independent verification — Passed"), "{pr}");
        assert!(pr.contains(&format!("Checked {head} against {base}")));
    } else {
        assert!(
            pr.contains("Independent verification — Unavailable"),
            "{pr}"
        );
    }
    assert!(read("review").contains("Approve"));
    assert!(read("review").contains(&head));

    let latest_pr = || read("prs").rsplit("pr create").next().unwrap().to_owned();
    linear.states[0] = "Todo";
    worker.env("GREETING", "goodbye");
    poll(&mut worker, &mut linear, 0);
    verify(read("head").trim(), 1, "Failed");
    if isolated {
        let pr = latest_pr();
        assert!(pr.contains("Independent verification — Failed"), "{pr}");
        assert!(pr.contains(&format!("Checked {} against {base}", read("head").trim())));
        assert!(pr.contains("goodbye"));
    }
    assert!(read("review").contains("Changes required"));
    assert!(read("review").contains("greeting.txt:1 contains goodbye"));
    assert_eq!(branch_count(), 3);
    assert_eq!(linear.comments.len(), 4);

    linear.states[0] = "Todo";
    worker.env("GREETING", "unavailable");
    poll(&mut worker, &mut linear, 0);
    verify(read("head").trim(), 2, "Unavailable");
    let pr = latest_pr();
    assert!(
        pr.contains("Independent verification — Unavailable"),
        "{pr}"
    );
    if isolated {
        assert!(pr.contains("Missing test tool"));
    }

    for mode in ["error", "empty", "unexplained", "stale", "unpublished"] {
        linear.states[0] = "Todo";
        worker.env("MODE", mode).env("GREETING", "hello");
        fs::remove_file(root.join("review")).unwrap();
        poll(&mut worker, &mut linear, 1);
        let body = linear.comments.last().unwrap()["body"].as_str().unwrap();
        assert!(body.contains("Independent review incomplete"));
        assert!(body.contains("/pull/7"));
        if mode == "unpublished" {
            assert!(!root.join("review").exists());
        } else {
            assert!(read("review").contains("No recommendation"));
            assert!(!read("review").contains("Approve"));
        }
        assert_eq!(git(&["worktree", "list"]).lines().count(), 1);
    }

    // Move the base after verification, when the bare repository receives the push.
    fs::create_dir_all(origin.join("hooks")).unwrap();
    symlink(root.join("tools"), origin.join("hooks/post-receive")).unwrap();
    linear.states[0] = "Todo";
    worker.env("MODE", "ok").env("GREETING", "hello");
    poll(&mut worker, &mut linear, 0);
    let pr = latest_pr();
    assert!(
        pr.contains("Independent verification — Stale") && pr.contains(&base),
        "{pr}"
    );

    // Fetch from the fixture itself so each commit becomes the next base.
    git(&["remote", "set-url", "origin", "."]);
    for file in ["REVIEW.md", "WORKER.md", "PLANNER.md"] {
        let before = read("trace");
        for contents in [Some(" \n\t"), None] {
            let path = repo.join(file);
            match contents {
                Some(text) => fs::write(path, text).unwrap(),
                None => fs::remove_file(path).unwrap(),
            }
            git(&["commit", "-qm", "Invalid role instructions", file]);
            linear.states[0] = "Todo";
            let error = poll(&mut worker, &mut linear, 1);
            assert!(error.contains(file), "{error}");
            if file == "REVIEW.md" {
                assert!(read("review").contains("No recommendation"));
            } else {
                assert_eq!(read("trace"), before);
            }
        }
        git(&["checkout", &base, "--", file]);
        git(&["commit", "-qm", "Restore role instructions", file]);
    }
}

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    process::Command,
    time::Duration,
};

const BIN: &str = env!("CARGO_BIN_EXE_orchestrator");

// The SDK sends compact JSON. Check the fields the worker controls.
fn respond(mut stream: TcpStream, issue: u8, claim: &str) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let headers = reader
        .by_ref()
        .lines()
        .map(Result::unwrap)
        .take_while(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    assert!(headers.starts_with("post /graphql "));
    assert!(headers.contains("authorization: test-key"));
    let size = headers
        .split("content-length: ")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).unwrap();
    let body = String::from_utf8(bytes).unwrap();
    let data = if body.contains("commentCreate") {
        assert!(body.contains(&format!(r#""issueId":"{issue}""#)));
        r#"{"commentCreate":{"success":true,"comment":{"id":"posted"}}}"#.to_owned()
    } else if body.contains("issueUpdate") {
        assert!(body.contains(&format!(r#""id":"{issue}""#)));
        assert!(body.contains(r#""stateId":"started""#));
        let success = claim != "rejected";
        let (id, name) = if claim == "confirmed" {
            ("started", "In Progress")
        } else {
            ("todo", "Todo")
        };
        format!(
            r#"{{"issueUpdate":{{"success":{success},"issue":{{"id":"{issue}","state":{{"id":"{id}","name":"{name}"}}}}}}}}"#
        )
    } else {
        for field in [
            r#""first":1"#,
            r#""team":{"id":{"eq":"test-team"}"#,
            r#""state":{"name":{"eq":"Todo"}"#,
        ] {
            assert!(body.contains(field), "{body}");
        }
        assert!(!body.contains("project"));
        let project = match issue {
            1 => r#"{"id":"alpha"}"#,
            2 => r#"{"id":"beta"}"#,
            _ => "null",
        };
        let node = if issue == 0 {
            String::new()
        } else {
            format!(
                r#"{{
              "id":"{issue}", "identifier":"TEST-{issue}", "title":"Sample",
              "description":"Follow the instructions", "url":"https://linear.app/test/{issue}",
              "project":{project}, "state":{{"id":"todo","name":"Todo"}},
              "team":{{"id":"test-team","states":{{"nodes":[{{"id":"started","name":"In Progress"}}]}}}}
            }}"#
            )
        };
        format!(r#"{{"issues":{{"nodes":[{node}]}}}}"#)
    };
    let reply = format!(r#"{{"data":{data}}}"#);
    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
    body
}

#[test]
fn worker_flow() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "-b", "stable"]);
    git(&["config", "user.name", "Worker"]);
    git(&["config", "user.email", "test@example.com"]);
    fs::write(repo.join("AGENTS.md"), "Write hello to greeting.txt").unwrap();
    fs::write(repo.join("REVIEW.md"), "Check the exact greeting").unwrap();
    fs::create_dir(repo.join("bin")).unwrap();
    fs::write(
        repo.join("bin/verify"),
        include_str!("fixtures/verify").replace(
            "$PRIVATE_PATH_SENTINEL",
            repo.join("local-only").to_str().unwrap(),
        ),
    )
    .unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["clone", "-q", "--bare", ".", "../remote.git"]);
    git(&["remote", "add", "origin", "../remote.git"]);
    fs::write(repo.join("local-only"), "private").unwrap();
    let script = |name: &str, text: &str| {
        let path = root.join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    script("gh", include_str!("fixtures/gh"));
    script("codex", include_str!("fixtures/codex"));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let poll = |issue, claim: &str, greeting: &str, mode: &str, expected| {
        let mut child = Command::new(BIN)
            .arg("--once")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .env(
                "PATH",
                format!("{}:{}", root.display(), std::env::var("PATH").unwrap()),
            )
            .env("NO_PROXY", "127.0.0.1")
            .env(
                "LINEAR_ENDPOINT",
                format!("http://{}/graphql", server.local_addr().unwrap()),
            )
            .env("LINEAR_API_KEY", "test-key")
            .env("LINEAR_TEAM_ID", "test-team")
            .env("PRIVATE_VALUE", "secret")
            .env("GH_TOKEN", "secret")
            .env("GITHUB_TOKEN", "secret")
            .env("TRACE", root.join("trace"))
            .env("PR_LOG", root.join("prs"))
            .env("HEAD_LOG", root.join("head"))
            .env("REPORT", root.join("review"))
            .env("REPO_PATH", &repo)
            .env("BASE_BRANCH", "stable")
            .env("GREETING", greeting)
            .env("MODE", mode)
            .spawn()
            .unwrap();
        let mut requests = Vec::new();
        while child.try_wait().unwrap().is_none() {
            match server.accept() {
                Ok((stream, _)) => requests.push(respond(stream, issue, claim)),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("{e}"),
            }
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        assert_eq!(
            requests.len(),
            if issue == 0 {
                1
            } else if claim == "confirmed" {
                3
            } else {
                2
            }
        );
        if issue != 0 {
            assert!(requests[1].contains("issueUpdate"));
        }
        requests.pop().unwrap()
    };
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    for claim in ["rejected", "wrong-state"] {
        poll(1, claim, "hello", "ok", 1);
        assert!(!root.join("trace").exists());
    }
    assert!(
        poll(1, "confirmed", "hello", "ok", 0).contains("https://github.com/example/repo/pull/7")
    );
    assert!(poll(2, "confirmed", "hello", "ok", 0).contains("without changes"));
    assert!(poll(3, "confirmed", "hello", "ok", 1).contains("Run failed"));
    poll(0, "confirmed", "hello", "ok", 0);
    assert_eq!(
        read("trace")
            .lines()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        3
    );
    assert_eq!(git(&["worktree", "list"]).lines().count(), 1);
    assert_eq!(git(&["status", "--porcelain"]), "?? local-only");
    let branches = || git(&["ls-remote", "--heads", "origin"]).lines().count();
    assert_eq!(branches(), 2);
    let head = || read("head").trim().to_owned();
    assert_eq!(
        git(&[
            "--git-dir",
            "../remote.git",
            "show",
            &format!("{}:greeting.txt", head())
        ]),
        "hello"
    );
    let pr = || read("prs").rsplit("pr create").next().unwrap().to_owned();
    assert_eq!(read("prs").matches("pr create").count(), 1);
    for field in [
        "--base stable",
        "https://linear.app/test/1",
        "Added greeting",
    ] {
        assert!(pr().contains(field));
    }
    let isolated = Command::new("/usr/bin/bwrap")
        .args(["--unshare-all", "--ro-bind", "/", "/", "true"])
        .output()
        .is_ok_and(|o| o.status.success());
    let check = |status: &str, code| {
        let (status, code) = if isolated {
            (status, code)
        } else {
            ("Unavailable", 2)
        };
        let label = format!("Independent verification — {status}");
        assert!(pr().contains(&label), "{}", pr());
        let candidate = head();
        let manual = Command::new(BIN)
            .current_dir(&repo)
            .env_remove("REPO_PATH")
            .env_remove("LINEAR_API_KEY")
            .env("POLL_SECONDS", "invalid")
            .args(["verify", &base, &candidate])
            .output()
            .unwrap();
        assert_eq!(manual.status.code(), Some(code), "{manual:?}");
        let out = String::from_utf8(manual.stdout).unwrap();
        for field in [&base, &candidate, &label] {
            assert!(out.contains(field), "{out}");
            assert!(pr().contains(field));
        }
        if isolated {
            let checked = format!("Checked {candidate} against {base}");
            assert!(pr().contains(&checked) && out.contains(&checked));
        }
    };
    check("Passed", 0);
    assert!(read("review").contains("Approve") && read("review").contains(&head()));
    poll(1, "confirmed", "goodbye", "ok", 0);
    check("Failed", 1);
    if isolated {
        assert!(pr().contains("goodbye"));
    }
    assert!(
        read("review").contains("Changes required")
            && read("review").contains("greeting.txt:1 contains goodbye")
    );
    assert_eq!(branches(), 3);
    poll(1, "confirmed", "unavailable", "ok", 0);
    check("Unavailable", 2);
    if isolated {
        assert!(pr().contains("Missing test tool"));
    }
    for mode in ["error", "empty", "stale", "unpublished"] {
        fs::remove_file(root.join("review")).unwrap();
        let comment = poll(1, "confirmed", "hello", mode, 1);
        assert!(comment.contains("Independent review incomplete") && comment.contains("/pull/7"));
        if mode == "unpublished" {
            assert!(!root.join("review").exists());
        } else {
            assert!(
                read("review").contains("No recommendation") && !read("review").contains("Approve")
            );
        }
        assert_eq!(git(&["worktree", "list"]).lines().count(), 1);
    }
    fs::create_dir_all(root.join("remote.git/hooks")).unwrap();
    script(
        "remote.git/hooks/post-receive",
        "#!/bin/sh\nread old new ref\ngit update-ref refs/heads/stable $new\n",
    );
    poll(1, "confirmed", "hello", "ok", 0);
    assert!(pr().contains("Independent verification — Stale") && pr().contains(&base));
}

#[test]
fn verify_defaults_and_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .current_dir(tmp.path())
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "--allow-empty",
        "-m",
        "No verifier",
    ]);
    git(&["update-ref", "refs/remotes/origin/stable", "HEAD"]);
    let verify = |args: &[&str]| {
        let output = Command::new(BIN)
            .arg("verify")
            .args(args)
            .env("REPO_PATH", tmp.path())
            .env("BASE_BRANCH", "stable")
            .env_remove("LINEAR_API_KEY")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
    };
    assert!(verify(&[]).contains("Cannot read bin/verify from the trusted base"));
    assert!(verify(&["missing"]).contains("Cannot resolve missing"));
    assert!(verify(&["--once"]).contains("usage: orchestrator verify"));
}

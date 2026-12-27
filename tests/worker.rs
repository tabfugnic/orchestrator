mod support;

use std::collections::HashSet;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use support::{Claim, Linear};

fn executable(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{script}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn worker_flow() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let repo = root.join("repo");
    let origin = root.join("remote.git");
    let remote = origin.to_str().unwrap();
    fs::create_dir_all(repo.join("bin")).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "-b", "stable"]);
    git(&["config", "user.name", "Worker"]);
    git(&["config", "user.email", "test@example.com"]);
    fs::write(repo.join("AGENTS.md"), "Write hello to greeting.txt").unwrap();
    fs::write(repo.join("REVIEW.md"), "Check the exact greeting").unwrap();
    let private = repo.join("local-only");
    fs::write(
        repo.join("bin/verify"),
        include_str!("support/verify.sh")
            .replace("$PRIVATE_PATH_SENTINEL", private.to_str().unwrap()),
    )
    .unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["clone", "-q", "--bare", ".", remote]);
    git(&["remote", "add", "origin", remote]);
    fs::write(private, "private").unwrap();
    executable(&root.join("codex"), include_str!("support/codex.sh"));
    executable(&root.join("gh"), include_str!("support/gh.sh"));
    let report = root.join("review");
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    let latest_pr = || read("prs").rsplit("pr create").next().unwrap().to_owned();
    let path = env::var_os("PATH").unwrap();
    let mut worker = Command::new(env!("CARGO_BIN_EXE_orchestrator"));
    worker
        .arg("--once")
        .env(
            "PATH",
            env::join_paths(std::iter::once(root.to_owned()).chain(env::split_paths(&path)))
                .unwrap(),
        )
        .env("NO_PROXY", "127.0.0.1")
        .env("TRACE", root.join("trace"))
        .env("PR_LOG", root.join("prs"))
        .env("PRIVATE_VALUE", "secret")
        .env("GH_TOKEN", "secret")
        .env("GITHUB_TOKEN", "secret")
        .env("LINEAR_API_KEY", "test-key")
        .env("LINEAR_TEAM_ID", "test-team")
        .env("REPO_PATH", &repo)
        .env("BASE_BRANCH", "stable")
        .env("GREETING", "hello")
        .env("MODE", "ok")
        .env("HEAD_LOG", root.join("head"))
        .env("REPORT", &report);

    let mut linear = Linear::new();
    linear.poll(&mut worker, 1);
    assert!(!root.join("trace").exists());
    // A successful mutation must also confirm the requested state.
    linear.claim = Claim::WrongState;
    linear.poll(&mut worker, 1);
    assert!(!root.join("trace").exists());
    linear.claim = Claim::Confirmed;
    for code in [0, 0, 1, 0] {
        linear.poll(&mut worker, code);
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
    for (comment, expected) in comments.iter().zip([
        "https://github.com/example/repo/pull/7",
        "without changes",
        "Run failed",
    ]) {
        assert!(comment["body"].as_str().unwrap().contains(expected));
    }
    assert_eq!(read("trace").lines().collect::<HashSet<_>>().len(), 3);
    assert_eq!(git(&["worktree", "list"]).matches('[').count(), 1);
    assert_eq!(git(&["status", "--porcelain"]), "?? local-only");
    let refs = git(&["ls-remote", "--heads", "origin", "codex/TEST-1-*"]);
    let branch = refs.split_whitespace().nth(1).unwrap();
    assert_eq!(
        git(&[
            "--git-dir",
            remote,
            "show",
            &format!("{branch}:greeting.txt")
        ]),
        "hello"
    );
    let branches = || git(&["ls-remote", "--heads", "origin"]).lines().count();
    assert_eq!(branches(), 2);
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

    linear.states[0] = "Todo";
    linear.poll(worker.env("GREETING", "goodbye"), 0);
    if isolated {
        let pr = latest_pr();
        assert!(pr.contains("Independent verification — Failed"), "{pr}");
        assert!(pr.contains(&format!("Checked {} against {base}", read("head").trim())));
        assert!(pr.contains("goodbye"));
    }
    assert!(read("review").contains("Changes required"));
    assert!(read("review").contains("greeting.txt:1 contains goodbye"));
    assert_eq!(branches(), 3);
    assert_eq!(linear.comments.len(), 4);

    linear.states[0] = "Todo";
    linear.poll(worker.env("GREETING", "unavailable"), 0);
    let pr = latest_pr();
    assert!(
        pr.contains("Independent verification — Unavailable"),
        "{pr}"
    );
    if isolated {
        assert!(pr.contains("Missing test tool"));
    }

    worker.env("GREETING", "hello");
    for mode in ["error", "empty", "stale", "unpublished"] {
        linear.states[0] = "Todo";
        fs::remove_file(&report).unwrap();
        linear.poll(worker.env("MODE", mode), 1);
        let body = linear.comments.last().unwrap()["body"].as_str().unwrap();
        assert!(body.contains("Independent review incomplete"));
        assert!(body.contains("/pull/7"));
        if mode == "unpublished" {
            assert!(!report.exists());
        } else {
            assert!(read("review").contains("No recommendation"));
            assert!(!read("review").contains("Approve"));
        }
        assert_eq!(git(&["worktree", "list"]).lines().count(), 1);
    }

    // Move the base after verification to simulate a concurrent update.
    fs::create_dir_all(origin.join("hooks")).unwrap();
    executable(
        &origin.join("hooks/post-receive"),
        "read old new ref\ngit update-ref refs/heads/stable $new\n",
    );
    linear.states[0] = "Todo";
    linear.poll(worker.env("MODE", "ok"), 0);
    let pr = latest_pr();
    assert!(
        pr.contains("Independent verification — Stale") && pr.contains(&base),
        "{pr}"
    );
}

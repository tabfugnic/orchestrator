use crate::runner::git;
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

pub struct Evidence {
    pub status: &'static str,
    pub output: String,
}

pub fn manual(args: &[String]) -> Result<i32> {
    const USAGE: &str = "usage: orchestrator verify [BASE [HEAD]]";
    if args == ["--help"] {
        println!("{USAGE}\nCheck committed revisions in REPO_PATH or the current directory. Defaults to origin/<BASE_BRANCH> (origin/main) and HEAD.");
        return Ok(0);
    }
    ensure!(
        args.len() <= 2 && args.iter().all(|arg| !arg.starts_with('-')),
        USAGE
    );
    let repo = std::env::var_os("REPO_PATH")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ".".into())
        .canonicalize()
        .context("Check REPO_PATH or the current directory")?;
    let resolve = |revision: &str| {
        git(
            &repo,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{revision}^{{commit}}"),
            ],
        )
        .with_context(|| format!("Cannot resolve {revision}. Check the revision or fetch it first"))
    };
    let branch = std::env::var("BASE_BRANCH").unwrap_or_else(|_| "main".into());
    let base = resolve(
        args.first()
            .map_or(&format!("refs/remotes/origin/{branch}"), String::as_str),
    )?;
    let head = resolve(args.get(1).map_or("HEAD", String::as_str))?;
    println!("Base {base}\nCandidate {head} (uncommitted changes excluded)");
    let evidence = run(&repo, &base, &head);
    println!(
        "Independent verification — {}\n{}",
        evidence.status, evidence.output
    );
    Ok(match evidence.status {
        "Passed" => 0,
        "Failed" => 1,
        _ => 2,
    })
}

pub fn run(repo: &Path, base: &str, head: &str) -> Evidence {
    attempt(repo, base, head).unwrap_or_else(|error| Evidence {
        status: "Unavailable",
        output: format!("{error}. Check the repository and sandbox setup and rerun verification."),
    })
}

fn attempt(repo: &Path, base: &str, head: &str) -> Result<Evidence> {
    let temp = tempfile::tempdir()?;
    let checkout = temp.path().join("checkout");
    // Copy only the two snapshots. Never mount the worker's Git directory.
    let git = |dir: &Path, args: &[&str]| -> Result<Vec<u8>> {
        let result = Command::new("git")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(dir)
            .args(args)
            .stdin(Stdio::null())
            .output()?;
        ensure!(
            result.status.success(),
            "git {} failed while preparing verification",
            args[0]
        );
        Ok(result.stdout)
    };
    git(temp.path(), &["init", "--template=", "checkout"])?;
    git(
        &checkout,
        &[
            "fetch",
            "--depth=1",
            "--no-tags",
            repo.to_str().context("Invalid repository path")?,
            base,
            head,
        ],
    )?;
    let script = git(
        &checkout,
        &["cat-file", "blob", &format!("{base}:bin/verify")],
    )
    .context("Cannot read bin/verify from the trusted base")?;
    ensure!(
        !script.iter().all(u8::is_ascii_whitespace),
        "The base verifier is empty"
    );
    let verifier = temp.path().join("verify");
    fs::write(&verifier, script)?;

    // Merge diagnostics into one pipe and keep draining it after the excerpt fills.
    let mut child = Command::new("timeout")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-k",
            "10s",
            "20m",
            "/bin/sh",
            "-c",
            r#"exec "$@" 2>&1"#,
            "verify",
            "bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind",
            "/bin",
            "/bin",
            "--ro-bind",
            "/lib",
            "/lib",
            "--ro-bind-try",
            "/lib64",
            "/lib64",
            "--ro-bind-try",
            "/opt/orchestrator-verify",
            "/opt/orchestrator-verify",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "CARGO_HOME",
            "/tmp/cargo",
            "--setenv",
            "CARGO_NET_OFFLINE",
            "true",
            "--setenv",
            "PATH",
            "/opt/orchestrator-verify/bin:/usr/bin:/bin",
            "--ro-bind",
        ])
        .arg(verifier)
        .args(["/verify", "--bind"])
        .arg(checkout)
        .args([
            "/work",
            "--chdir",
            "/work",
            "/bin/sh",
            "-c",
            r#"
            git checkout --quiet --detach "$1" || exit 125
            if test -f /opt/orchestrator-verify/config.toml; then
                mkdir /tmp/cargo && cp /opt/orchestrator-verify/config.toml /tmp/cargo/ || exit 125
            fi
            echo 'Running the trusted bin/verify'
            exec /bin/sh /verify "$2"
        "#,
            "verify",
            head,
            base,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context("Cannot start verification")?;
    let mut pipe = child.stdout.take().unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    let mut started = false;
    let mut truncated = false;
    loop {
        let n = pipe.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..n]);
        if bytes.len() > 12000 {
            started |= bytes.starts_with(b"Running the trusted bin/verify\n");
            truncated = true;
            bytes.drain(..bytes.len() - 12000);
        }
    }
    started |= bytes.starts_with(b"Running the trusted bin/verify\n");
    let exit = child.wait()?;
    let status = match exit.code() {
        _ if !started => "Unavailable",
        Some(0) => "Passed",
        Some(124..=127) | None => "Unavailable",
        _ => "Failed",
    };
    let excerpt = String::from_utf8_lossy(&bytes);
    let note = if truncated {
        "Earlier output omitted.\n"
    } else {
        ""
    };
    Ok(Evidence {
        status,
        output: format!("{exit}\n{note}{excerpt}"),
    })
}

use crate::runner::{git, Changes};
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    env,
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

// Only the container checks out candidate files. Keep setup errors distinct
// from a nonzero exit from the approved script.
const RUN: &str = r#"
set -eu
work=$(mktemp -d)
mkdir "$work/repo"
cd "$work/repo"
cp -R "$1" .git
git config --file .git/config core.bare false
if ! git show "$2:bin/verify" > ../verify 2>/dev/null || ! test -s ../verify; then
    echo "The base has no usable bin/verify. Ask a maintainer to check the base commit."
    exit 2
fi
git checkout --quiet --detach "$3"
test "$(git rev-parse HEAD)" = "$3"
if sh ../verify "$2" 2>&1; then
    printf '\nVerification completed.\n'
else
    code=$?
    printf '\nbin/verify exited with status %s.\n' "$code"
    case "$code" in 126|127) exit 2 ;; *) exit 10 ;; esac
fi
"#;

pub struct Report {
    pub status: &'static str,
    pub evidence: String,
}

fn run(repo: &Path, changes: &Changes) -> Result<Report> {
    // Export only two snapshots, without the worker's Git config or remotes.
    let input = tempfile::tempdir()?;
    git(input.path(), &["init", "--bare", "--template="])?;
    git(
        input.path(),
        &[
            "fetch",
            "--no-tags",
            "--depth=1",
            "--no-write-fetch-head",
            repo.to_str().context("invalid repository path")?,
            &changes.base,
            &changes.head,
        ],
    )?;
    let mut command = Command::new("podman");
    command.env_clear();
    for key in ["PATH", "HOME", "XDG_RUNTIME_DIR"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    let mut child = command
        .args([
            "run",
            "--rm",
            "--pull=never",
            "--network=none",
            "--http-proxy=false",
            "--cap-drop=all",
            "--security-opt=no-new-privileges",
            "--pids-limit=512",
            "--memory=4g",
            "--timeout=1200",
            "--log-driver=none",
            "--volume",
            &format!("{}:/input:ro,Z", input.path().display()),
            "--entrypoint=/bin/sh",
            "localhost/orchestrator-verify:latest",
            "-c",
            RUN,
            "verify",
            "/input",
            &changes.base,
            &changes.head,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;

    // Drain large builds without retaining an unbounded log in the worker.
    let mut stream = child.stdout.take().unwrap();
    let mut tail = VecDeque::new();
    let mut buffer = [0; 8192];
    let mut truncated = false;
    loop {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        tail.extend(&buffer[..n]);
        if tail.len() > 12000 {
            truncated = true;
            tail.drain(..tail.len() - 12000);
        }
    }
    let log = String::from_utf8_lossy(tail.make_contiguous());
    let exit = child.wait()?;
    let status = match exit.code() {
        Some(0) if log.ends_with("\nVerification completed.\n") => "Passed",
        Some(10) => "Failed",
        _ => "Unavailable",
    };
    let mut evidence = if truncated {
        "Earlier output omitted.\n".to_owned()
    } else {
        String::new()
    };
    evidence.extend(
        log.chars()
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t'),
    );
    if status == "Unavailable" {
        evidence.push_str(&format!(
            "\nPodman ended with {exit}. Check the local image and run limits."
        ));
    }
    evidence = evidence.replace('`', "ˋ");
    Ok(Report { status, evidence })
}

pub fn check(repo: &Path, changes: &Changes) -> Report {
    run(repo, changes).unwrap_or_else(|_| Report {
        status: "Unavailable",
        evidence: "The worker could not collect results. Check Git access and rootless Podman."
            .into(),
    })
}

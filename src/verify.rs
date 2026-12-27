use crate::runner::Changes;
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

pub fn run(repo: &Path, changes: &Changes) -> Evidence {
    attempt(repo, changes).unwrap_or_else(|error| Evidence {
        status: "Unavailable",
        output: format!("{error}. Check the worker setup and rerun verification."),
    })
}

fn attempt(repo: &Path, changes: &Changes) -> Result<Evidence> {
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
            &changes.base,
            &changes.head,
        ],
    )?;
    let script = git(
        &checkout,
        &["cat-file", "blob", &format!("{}:bin/verify", changes.base)],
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
            &changes.head,
            &changes.base,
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

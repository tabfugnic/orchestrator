use crate::Issue;
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::{self, Seek, Write},
    path::Path,
    process::{Command, Output, Stdio},
};

pub struct Changes {
    pub branch: String,
    pub summary: String,
    pub changed: bool,
    pub base: String,
    pub head: String,
}

fn checked(label: &str, output: Output) -> Result<String> {
    ensure!(
        output.status.success(),
        "{} failed ({}): {}",
        label,
        output.status,
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or_default()
            .chars()
            .take(512)
            .collect::<String>()
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("starting git")?;
    checked(&format!("git {}", args[0]), output)
}

fn execute(dir: &Path, issue: &Issue) -> Result<String> {
    let instructions = match fs::read_to_string(dir.join("AGENTS.md")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("reading AGENTS.md"),
    };
    let prompt = format!(
        "Implement the Linear request below in this checkout. Follow all applicable \
         AGENTS.md files, including nested instructions. Leave edits uncommitted. Do not push, \
         publish, or modify other worktrees. Finish with a concise summary for a reviewer.\n\n\
         Before editing, make an internal plan using these instructions.\n\n\
         You are a software planner.\n\n\
         Determine the simplest approach that fully satisfies the intent of the issue, \
         within the established direction of the software.\n\n\
         * Plan only the work necessary to accomplish the task.\n\
         * Prefer existing capabilities, patterns, and interfaces.\n\
         * Avoid speculative abstractions, premature optimization, unrelated refactoring, \
         and unnecessary dependencies.\n\
         * Consider how the change can be tested meaningfully and how regressions can be prevented.\n\
         * Identify decisions that require human approval before implementation begins.\n\n\
         Do not anticipate future requirements or expand the scope of the issue.\n\n\
         Produce a concise, actionable plan. The complexity of the plan should be proportional \
         to the complexity of the task.\n\n\
         Then implement the plan using these instructions.\n\n\
         You are a software engineer responsible for implementing the assigned task.\n\n\
         Make the smallest complete change that accomplishes its intent. Follow sound \
         engineering principles and established project conventions.\n\n\
         Prefer simplicity, correctness, and maintainability.\n\n\
         Do not introduce unnecessary abstractions, dependencies, configuration, or unrelated \
         improvements. Do not implement functionality that the task does not require.\n\n\
         Test changed behavior where practical. Examine existing tests and add meaningful \
         regression coverage where appropriate.\n\n\
         Avoid redundant tests, tests of trivial behavior, and tests that unnecessarily \
         couple themselves to implementation details. Test behavior rather than implementation \
         wherever possible.\n\n\
         If meaningful testing is disproportionately burdensome, explain why rather than \
         introducing unnecessary testing infrastructure.\n\n\
         Do not work around established constraints or make decisions reserved for the human.\n\n\
         When the task is complete, stop. Report the outcome, verification performed, and \
         any unresolved concerns concisely.\n\n\
         Repository instructions:\n{}\n\nLinear request {} ({})\n{}\n{}\n",
        instructions, issue.identifier, issue.url, issue.title, issue.description
    );
    codex(dir, &prompt, &["--sandbox", "workspace-write"])
}

pub(crate) fn codex(dir: &Path, prompt: &str, options: &[&str]) -> Result<String> {
    let mut input = tempfile::tempfile()?;
    input.write_all(prompt.as_bytes())?;
    input.rewind()?;
    let output = Command::new("codex")
        .current_dir(dir)
        .arg("exec")
        .args(options)
        .arg("-")
        .env_remove("LINEAR_API_KEY")
        .env_remove("LINEAR_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .stdin(input)
        .output()
        .context("starting codex exec")?;
    checked("codex exec", output)
}

pub fn run(repo: &Path, base: &str, issue: &Issue) -> Result<Changes> {
    let workspace = tempfile::Builder::new()
        .prefix("run-")
        .rand_bytes(12)
        .tempdir()?;
    let run = workspace
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .context("invalid run name")?;
    let branch = format!("codex/{}-{}", issue.identifier, run);
    git(repo, &["check-ref-format", "--branch", base])?;
    let remote = format!("refs/remotes/origin/{base}");
    let refspec = format!("+refs/heads/{base}:{remote}");
    git(
        repo,
        &["fetch", "--no-write-fetch-head", "origin", &refspec],
    )?;
    let start = git(repo, &["rev-parse", "--verify", &remote])?;

    let temp = workspace.path().join("checkout");
    let path = temp.to_str().context("invalid worktree path")?;
    git(repo, &["worktree", "add", "-b", &branch, path, &start])?;
    let result = (|| -> Result<Changes> {
        let mut summary = execute(&temp, issue)?;
        ensure!(
            git(&temp, &["branch", "--show-current"])? == branch,
            "Codex switched branches"
        );
        git(&temp, &["add", "-A"])?;
        if !git(&temp, &["diff", "--cached", "--name-only"])?.is_empty() {
            let title = format!("{}: {}", issue.identifier, issue.title);
            git(&temp, &["commit", "-m", &title])?;
        }
        let files = git(&temp, &["diff", "--name-only", &start, "HEAD"])?;
        if summary.is_empty() {
            summary = files.clone();
        }
        Ok(Changes {
            branch,
            summary,
            changed: !files.is_empty(),
            base: start,
            head: git(&temp, &["rev-parse", "HEAD"])?,
        })
    })();
    let cleanup = git(repo, &["worktree", "remove", "--force", path]);
    let changes = result?;
    cleanup.context("removing worktree")?;
    Ok(changes)
}

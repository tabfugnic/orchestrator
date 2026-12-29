use crate::{
    publish::execute,
    runner::{codex, git, Changes},
    Issue,
};
use anyhow::{ensure, Context, Result};
use std::path::Path;

fn current(repo: &Path, url: &str, head: &str) -> Result<bool> {
    let oid = execute(
        repo,
        "gh",
        &[
            "pr",
            "view",
            url,
            "--json",
            "headRefOid",
            "--jq",
            ".headRefOid",
        ],
    )?;
    Ok(oid.trim() == head)
}

fn evaluate(repo: &Path, issue: &Issue, changes: &Changes, verification: &str) -> Result<String> {
    let base = &changes.base;
    let head = &changes.head;
    let guide = git(repo, &["show", &format!("{base}:REVIEW.md")])
        .context("Cannot read REVIEW.md. Check that the base branch contains REVIEW.md.")?;
    ensure!(
        !guide.is_empty(),
        "REVIEW.md is empty. Add reviewer instructions to the base branch."
    );
    // Only trusted base instructions should be auto-loaded by the CLI.
    let workspace = tempfile::tempdir()?;
    let dir = workspace.path();
    let path = dir.to_str().context("invalid review path")?;
    git(repo, &["worktree", "add", "--detach", path, base])?;
    let prompt = format!(
        "{guide}\n\n\
         Approved base (current checkout): {base}\n\
         Candidate: {head}\n\
         git diff {base} {head}\n\
         git show {head}:path\n\n\
         Linear issue: {} ({})\n{}\n{}\n\n\
         Linear project context (if available):\n{}\n\n\
         Worker verification for these commits: {verification}",
        issue.identifier, issue.url, issue.title, issue.description, issue.project_context
    );
    let result = codex(
        dir,
        &prompt,
        &[
            "--sandbox",
            "read-only",
            "--ephemeral",
            "--ignore-user-config",
            "--no-read-memories",
            "-c",
            "approval_policy=\"never\"",
        ],
    );
    git(repo, &["worktree", "remove", "--force", path])?;
    let report = result?;
    let (verdict, details) = report.split_once('\n').unwrap_or((&report, ""));
    ensure!(
        verdict.trim() == "Approve"
            || (matches!(
                verdict.trim(),
                "Changes required" | "Human judgment required"
            ) && !details.trim().is_empty()),
        "invalid review"
    );
    Ok(report)
}

pub fn post(
    repo: &Path,
    url: &str,
    issue: &Issue,
    changes: &Changes,
    verification: &str,
) -> Result<()> {
    let head = &changes.head;
    let result = (|| {
        ensure!(current(repo, url, head)?, "unexpected PR head");
        let report = evaluate(repo, issue, changes, verification)?;
        ensure!(current(repo, url, head)?, "PR head changed during review");
        Ok::<_, anyhow::Error>(report)
    })();
    let feedback = result
        .as_deref()
        .unwrap_or("**Review failed or stale.** No recommendation. A human review is needed.");
    let body = format!("## Independent review\n\nCandidate `{head}` against `{}`. Disregard if the PR head differs.\n\n{feedback}", changes.base);
    execute(repo, "gh", &["pr", "comment", url, "--body", &body])?;
    result.map(drop)
}

use crate::{runner::Changes, Issue};
use anyhow::{ensure, Context, Result};
use std::path::Path;
use std::process::Command;

pub(crate) fn execute(repo: &Path, program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .current_dir(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .output()
        .with_context(|| format!("starting {program}"))?;
    ensure!(
        output.status.success(),
        "{program} {} failed ({}): {}",
        args[0],
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn pr_url(output: &str) -> Result<String> {
    let url = output.trim();
    let (repository, number) = url
        .split_once("/pull/")
        .context("gh did not return a pull request URL")?;
    ensure!(
        repository.starts_with("https://")
            && !repository.contains(char::is_whitespace)
            && number.parse::<u64>().is_ok(),
        "invalid pull request URL from gh"
    );
    Ok(url.to_owned())
}

pub fn publish(
    repo: &Path,
    base: &str,
    issue: &Issue,
    changes: &Changes,
) -> Result<Option<(String, &'static str)>> {
    if !changes.changed {
        return Ok(None);
    }

    let report = crate::verify::check(repo, changes);
    // The checkout may be on an unrelated branch. Push only the completed run.
    let head = format!("refs/heads/{}", changes.branch);
    execute(
        repo,
        "git",
        &["push", "origin", &format!("{}:{head}", changes.head)],
    )?;

    let target = format!("refs/heads/{base}");
    let refs = execute(repo, "git", &["ls-remote", "origin", &target, &head])?;
    let matches = |oid: &str, name: &str| refs.lines().any(|line| line == format!("{oid}\t{name}"));
    let status = if matches(&changes.base, &target) && matches(&changes.head, &head) {
        report.status
    } else {
        "Stale"
    };
    let title = format!("{}: {}", issue.identifier, issue.title);
    let body = format!(
        "Linear issue: [{}]({})\n\n## Independent verification — {status}\n\n\
         Trusted base `{}`  \nCandidate `{}`\n\n\
         Use this result only while both commits match. If unavailable or stale, check the worker image and rerun the trusted base script before merging.\n\n\
         **bin/verify output** (stops at the first failure)\n\n```text\n{}\n```\n\n## Summary\n\n{}",
        issue.identifier, issue.url, changes.base, changes.head,
        if report.evidence.trim().is_empty() { "No output captured." } else { &report.evidence },
        changes.summary
    );
    let output = execute(
        repo,
        "gh",
        &[
            "pr",
            "create",
            "--head",
            &changes.branch,
            "--base",
            base,
            "--title",
            &title,
            "--body",
            &body,
        ],
    )?;
    Ok(Some((pr_url(&output)?, status)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_a_single_pr_link() {
        let url = "https://github.com/example/repo/pull/34";
        assert_eq!(pr_url(&format!("{url}\n")).unwrap(), url);
        assert!(pr_url("").is_err());
        assert!(pr_url("https://github.com/example/repo").is_err());
        assert!(pr_url(&format!("{url}\nunexpected output")).is_err());
    }

    #[test]
    fn unchanged_run_requires_no_repository() {
        let issue = Issue {
            id: "1".into(),
            identifier: "PLAID-12".into(),
            url: "https://linear.app/example/issue/PLAID-12".into(),
            title: "Sample".into(),
            description: String::new(),
        };
        let changes = Changes {
            branch: "sample".into(),
            summary: "Already implemented".into(),
            changed: false,
            head: String::new(),
            base: String::new(),
        };
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(
            publish(empty.path(), "main", &issue, &changes).unwrap(),
            None
        );
    }
}

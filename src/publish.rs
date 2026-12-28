use crate::{runner::Changes, verify, Issue};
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
) -> Result<Option<(String, String)>> {
    if !changes.changed {
        return Ok(None);
    }

    let mut evidence = verify::run(repo, &changes.base, &changes.head);
    let head = format!("refs/heads/{}", changes.branch);
    execute(
        repo,
        "git",
        &["push", "origin", &format!("{}:{head}", changes.head)],
    )?;
    let target = format!("refs/heads/{base}");
    let remote = execute(repo, "git", &["ls-remote", "origin", &head, &target])?;
    let matches =
        |oid: &str, name: &str| remote.lines().any(|line| line == format!("{oid}\t{name}"));
    ensure!(
        matches(&changes.head, &head),
        "The pushed branch changed before PR creation"
    );
    if !matches(&changes.base, &target) {
        evidence.output = format!(
            "The base branch moved or disappeared. Previous result: {}\n{}",
            evidence.status, evidence.output
        );
        evidence.status = "Stale";
    }

    let title = format!("{}: {}", issue.identifier, issue.title);
    let log = evidence
        .output
        .replace('\0', "�")
        .replace('\r', "\n")
        .replace('`', "′");
    let body = format!(
        "## Independent verification — {}\n\nBase `{}` · Candidate `{}`\n\n\
         The required check is `bin/verify` from the base commit. Compare both IDs with the current PR. \
         If either ID differs, rerun verification before merging.\n\n```text\n{}\n```\n\n\
         Linear issue: [{}]({})\n\n## Summary\n\n{}",
        evidence.status, changes.base, changes.head, log,
        issue.identifier, issue.url, changes.summary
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
    Ok(Some((
        pr_url(&output)?,
        format!("{}\n{log}", evidence.status),
    )))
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
            project_context: String::new(),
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

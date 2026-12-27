mod linear;
mod publish;
mod review;
mod runner;
mod verify;

use anyhow::{ensure, Context, Result};
use linear::LinearClient;
use std::{env, time::Duration};

#[derive(Clone)]
struct Issue {
    id: String,
    identifier: String,
    url: String,
    title: String,
    description: String,
}

async fn tick(linear: &LinearClient, repo: &std::path::Path, base: &str) -> Result<()> {
    if let Some(issue) = linear.claim_next().await? {
        eprintln!("Claimed {}", issue.identifier);
        let checkout = repo.to_owned();
        let branch = base.to_owned();
        let request = issue.clone();
        let result = tokio::task::spawn_blocking(move || {
            let changes = runner::run(&checkout, &branch, &request)?;
            let Some((url, verification)) =
                publish::publish(&checkout, &branch, &request, &changes)?
            else {
                return Ok(None);
            };
            let feedback = review::post(&checkout, &url, &request, &changes, verification);
            Ok::<_, anyhow::Error>(Some((url, feedback)))
        })
        .await?;
        let message = match result {
            Ok(Some((url, Err(error)))) => {
                let message = format!("Independent review incomplete for {url}. Check the PR and worker logs before deciding.");
                linear.comment(&issue.id, &message).await?;
                return Err(error).context(message);
            }
            Ok(Some((url, Ok(())))) => format!("Ready for human review: {url}"),
            Ok(None) => "Codex completed without changes. No pull request was opened.".into(),
            Err(error) => {
                if let Err(e) = linear.comment(
                    &issue.id,
                    "Run failed. Inspect worker logs and check for an existing PR before retrying.",
                ).await {
                    eprintln!("Failure comment failed: {e:#}");
                }
                return Err(error).with_context(|| format!("{} failed", issue.identifier));
            }
        };
        println!("{} {message}", issue.identifier);
        linear.comment(&issue.id, &message).await?;
    }
    Ok(())
}

fn required(key: &str) -> Result<String> {
    env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .with_context(|| format!("set {key}"))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "verify") {
        let code = verify::manual(&args[1..]).unwrap_or_else(|error| {
            eprintln!("Verification unavailable. {error:#}");
            2
        });
        std::process::exit(code);
    }
    let once = args == ["--once"];
    ensure!(
        once || args.is_empty(),
        "usage: orchestrator [--once] | orchestrator verify [BASE [HEAD]]"
    );
    let interval = env::var("POLL_SECONDS")
        .unwrap_or_else(|_| "60".into())
        .parse::<u64>()?;
    ensure!(interval > 0, "POLL_SECONDS must be positive");
    let linear = LinearClient::new(
        required("LINEAR_API_KEY")?,
        required("LINEAR_TEAM_ID")?,
        env::var("LINEAR_ENDPOINT").ok().as_deref(),
    )?;
    let repo = std::path::PathBuf::from(required("REPO_PATH")?).canonicalize()?;
    let base = env::var("BASE_BRANCH").unwrap_or_else(|_| "main".into());
    loop {
        let result = tick(&linear, &repo, &base).await;
        if once {
            return result;
        }
        if let Err(e) = result {
            eprintln!("{e:#}")
        }
        tokio::time::sleep(Duration::from_secs(interval)).await;
    }
}

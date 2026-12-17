mod linear;

use anyhow::{ensure, Context, Result};
use linear::LinearClient;
use std::{env, time::Duration};

struct Issue {
    id: String,
    identifier: String,
    url: String,
    title: String,
    description: String,
}

async fn tick(linear: &LinearClient) -> Result<()> {
    if let Some(issue) = linear.claim_next().await? {
        println!(
            "{} {} {}\n{}",
            issue.identifier, issue.url, issue.title, issue.description
        );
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
    let once = args == ["--once"];
    ensure!(once || args.is_empty(), "usage: orchestrator [--once]");
    let interval = env::var("POLL_SECONDS")
        .unwrap_or_else(|_| "60".into())
        .parse::<u64>()?;
    ensure!(interval > 0, "POLL_SECONDS must be positive");
    let linear = LinearClient::new(
        required("LINEAR_API_KEY")?,
        required("LINEAR_PROJECT_ID")?,
        env::var("LINEAR_ENDPOINT").ok().as_deref(),
    )?;
    loop {
        let result = tick(&linear).await;
        if once {
            return result;
        }
        if let Err(e) = result {
            eprintln!("{e:#}")
        }
        tokio::time::sleep(Duration::from_secs(interval)).await;
    }
}

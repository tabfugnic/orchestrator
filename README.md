# Orchestrator

Linear owns pending work. When idle, the worker looks up one **Todo** issue in the configured project and moves it to the team's **In Progress** state. Only a confirmed update produces a work request. Each claim starts a local Codex run in a temporary Git worktree.

## Setup

Use Rust 1.90+ and a Linear personal API key with issue read and update access. Copy the project UUID using Linear's Copy model UUID action. Configure a trusted project with Backlog as its default. Every Todo issue is eligible, including existing issues on startup and automated transitions.

```bash
cargo build --release --locked
export REPO_PATH=/absolute/path/to/clone
export BASE_BRANCH=main
export LINEAR_PROJECT_ID='your-project-uuid'
read -rsp 'Linear API key> ' LINEAR_API_KEY
export LINEAR_API_KEY
./target/release/orchestrator --once
```

Omit `--once` to repeat after POLL_SECONDS (default 60). Each poll can claim one issue. Linear requests use lineark-sdk. LINEAR_ENDPOINT overrides https://api.linear.app/graphql for testing and receives the key.

Run **one worker per project**. For continuous operation on Linux, [install the systemd user service](systemd/README.md). Stop it before running `--once` against that project. Linear's read and update are separate requests. Concurrent workers can claim the same issue, and a human edit between requests can be overwritten. No local queue or execution history is maintained. After interruption, inspect In Progress issues manually before moving one back to Todo for another attempt.

Run `cargo test --locked` for project scope, readiness and workflow state tests.

## Execution

Install Git 2.29+ and Codex CLI, configure Git identity and origin access, then run `codex login`. The worker fetches BASE_BRANCH (default main) from origin. It runs `codex exec --sandbox workspace-write` with the requirements and repository instructions. It removes the temporary checkout and keeps the local branch under `codex/<identifier>-run-<random suffix>`. Failures are logged with the issue identifier. Use a trusted repository and a dedicated account because worktrees share Git metadata. Inspect `git worktree list` after an interruption.

## Human review

Install GitHub CLI, run `gh auth login`, verify that `gh repo view` matches origin and configure noninteractive pushes. Grant the Linear key permission to comment. The worker pushes changes, opens a PR and comments with its URL. No changes or a failed run also produce a comment. The issue stays In Progress for human review. Check logs and GitHub if reporting fails. There is no automatic retry or merge.

The integration test requires Python 3 and loopback networking. It uses real Git and lineark-sdk with stand-ins for Linear, Codex and GitHub. For a live check, keep one control issue in Backlog and move a sample issue to Todo. Run twice with `--once` and follow the single PR link in Linear to verify the diff.

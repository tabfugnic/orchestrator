# Orchestrator

Linear owns pending work. When idle, the worker looks up one **Todo** issue in the configured project and moves it to the team's **In Progress** state. Only a confirmed update produces a work request. This intake stage prints the claimed requirements.

## Setup

Use Rust 1.90+ and a Linear personal API key with issue read and update access. Copy the project UUID using Linear's Copy model UUID action. Configure a trusted project with Backlog as its default. Every Todo issue is eligible, including existing issues on startup and automated transitions.

```bash
cargo build --release --locked
export LINEAR_PROJECT_ID='your-project-uuid'
read -rsp 'Linear API key> ' LINEAR_API_KEY
export LINEAR_API_KEY
./target/release/orchestrator --once
```

Omit `--once` to repeat after POLL_SECONDS (default 60). Each poll can claim one issue. Linear requests use lineark-sdk. LINEAR_ENDPOINT overrides https://api.linear.app/graphql for testing and receives the key.

Run **one worker per project**. Linear's read and update are separate requests. Concurrent workers can claim the same issue, and a human edit between requests can be overwritten. No local queue or execution history is maintained. After interruption, inspect In Progress issues manually before moving one back to Todo for another attempt.

Run `cargo test --locked` for project scope, readiness and workflow state tests.

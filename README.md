# Orchestrator

Linear owns pending work. When idle, the worker looks up one **Todo** issue in the configured team and moves it to the team's **In Progress** state. Only a confirmed update produces a work request. Each claim starts a local Codex run in a temporary Git worktree.

## Setup

Use Rust 1.90+ and a Linear personal API key with issue read and update access. Copy the team UUID using Linear's Copy model UUID action. Replace `LINEAR_PROJECT_ID` with `LINEAR_TEAM_ID` when upgrading. Review the team's Todo list before starting. All Todo issues in the team are eligible, including standalone issues and issues in any project. Projects provide planning and review context only.

Set **Backlog** as the team's default and have a human move approved issues to **Todo**. The worker checks the current state only, so disable automated transitions to Todo.

```bash
cargo build --release --locked
export REPO_PATH=/absolute/path/to/clone
export BASE_BRANCH=main
export LINEAR_TEAM_ID='your-team-uuid'
read -rsp 'Linear API key> ' LINEAR_API_KEY
export LINEAR_API_KEY
./target/release/orchestrator --once
```

Omit `--once` to repeat after POLL_SECONDS (default 60). Each poll can claim one issue. Linear requests use lineark-sdk. LINEAR_ENDPOINT overrides https://api.linear.app/graphql for testing and receives the key.

Run **one worker per team**. Linear's read and update are separate requests. Concurrent workers can claim the same issue, and a human edit between requests can be overwritten. No local queue or execution history is maintained. After interruption, inspect In Progress issues manually before moving one back to Todo for another attempt.

## Required verification

Human maintainers own the checks and protected paths in `verify.sh` on the
trusted base branch. From the repository root, run `bash verify.sh --local`
during development. Install rustfmt and Clippy with
`rustup component add rustfmt clippy`. The integration test needs Git,
Python 3 and loopback networking. No live service credentials are needed.

All four commands must exit successfully, in order.

```bash
cargo fmt --all -- --check
cargo build --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

### Reviewing a candidate

Local results are advisory. Before accepting a change, a human reviewer
must obtain the full base commit ID independently from the trusted branch
and use a fresh, isolated clone at the proposed commit with that base
available. Use a trusted toolchain and environment without credentials.
Run the following in Bash from the clone root, using these instructions
from the base and setting `BASE` to that trusted ID.

```bash
policy=$(git show "${BASE:?set BASE to the trusted commit}:verify.sh") &&
  bash -c "$policy" verify.sh --review "$BASE"
```

Review stops before Cargo if the checkout contains local files or changes,
or if the proposal adds, removes or modifies protected paths. These cover
the script, README, repository instructions, Git attributes, GitHub automation, Cargo
configuration, manifest, lockfile, build script, Rust toolchain and lint
or formatting settings, and integration tests. Treat a missing policy or
any failure as unverified. Never fall back to the candidate's script.

Maintainers must review protected changes separately and explicitly adopt
them on the trusted branch before evaluating dependent work against a new
base. This includes the initial adoption of this policy. Review inline test
and lint changes in Rust source manually. The script checks configuration
integrity at startup and does not sandbox candidate code. The worker
continues to open PRs for human review without enforcing this gate.

## Execution

Install Git 2.29+ and Codex CLI, configure Git identity and origin access, then run `codex login`. The worker fetches BASE_BRANCH (default main) from origin. It runs `codex exec --sandbox workspace-write` with the requirements and repository instructions. It removes the temporary checkout and keeps the local branch under `codex/<identifier>-run-<random suffix>`. Failures are logged with the issue identifier. Use a trusted repository and a dedicated account because worktrees share Git metadata. Inspect `git worktree list` after an interruption.

## Human review

Install GitHub CLI, run `gh auth login`, verify that `gh repo view` matches origin and configure noninteractive pushes. Grant the Linear key permission to comment. The worker pushes changes, opens a PR and comments with its URL. No changes or a failed run also produce a comment. The issue stays In Progress for human review. Check logs and GitHub if reporting fails. There is no automatic retry or merge.

The integration test requires Python 3 and loopback networking. It uses real Git and lineark-sdk with stand-ins for Linear, Codex and GitHub. For a live check, keep one control issue in Backlog and move a sample issue to Todo. Run twice with `--once` and follow the single PR link in Linear to verify the diff.

## Linux user service

Run these commands from the source directory as the account configured above.
Use a dedicated clone with a credential-free origin URL. Keep credentials in
the account's credential helpers and CLI login stores. Never put tokens in the
unit, command arguments, repository or diagnostic output.

```bash
cargo build --release --locked
install -Dm755 target/release/orchestrator ~/.local/bin/orchestrator
install -Dm644 systemd/orchestrator.service ~/.config/systemd/user/orchestrator.service
install -d -m700 ~/.config/orchestrator
# First install only. Repeating this copy overwrites the local configuration.
install -m600 systemd/worker.env.example ~/.config/orchestrator/worker.env
systemctl --user daemon-reload
```

Edit `~/.config/orchestrator/worker.env` privately, keeping it owner-only
(mode 600). Fill in the Linear key, team UUID and absolute clone path.
Adjust the branch, polling interval and literal PATH as needed. The service
doesn't load shell profiles. Include the directories containing Git, gh,
Codex and any runtime such as Node.

Before starting, check access without a terminal in a transient user service.
This omits the Linear key, checks read and push access without updating refs,
prints the GitHub repository to confirm, and checks Codex login. A nonzero
exit means a check failed. Ensure any required credential helper or SSH agent
is available to the user manager even after logout.

```bash
systemd-run --user --wait --pipe --collect \
  -p "EnvironmentFile=$HOME/.config/orchestrator/worker.env" \
  -p UnsetEnvironment=LINEAR_API_KEY /bin/sh -ec '
    cd "$REPO_PATH"
    export GIT_TERMINAL_PROMPT=0 GH_PROMPT_DISABLED=1
    git ls-remote --exit-code origin "refs/heads/${BASE_BRANCH:-main}" >/dev/null
    git push --dry-run origin HEAD:refs/heads/codex/access-check
    gh repo view --json nameWithOwner
    codex login status
  ' </dev/null
```

Start only when ready to claim Todo issues. To start at boot and keep running
after logout, enable lingering for this account (may require an administrator).

```bash
loginctl enable-linger "$USER"
systemctl --user enable --now orchestrator.service
systemctl --user status orchestrator.service
journalctl --user -u orchestrator.service -n 50
```

The journal shows service events and completed runs. The unit discards stderr,
including claim and error messages, because external tools can include secrets
in diagnostics. The worker continues polling after individual errors. A failed
process restarts after 30 seconds.

**Stop the service before using `--once` on the same team.** Wait for active
work to finish when possible. `systemctl --user stop orchestrator.service`
stays stopped until explicitly started or the enabled unit starts at the next
user manager startup. Use `disable --now` instead to prevent future autostart.
Review interrupted issues, worktrees, branches and PRs manually. Restarting
doesn't resume interrupted jobs. After a one-off run,
use `systemctl --user start orchestrator.service` to resume polling.
Restart a running service after editing worker.env to load the new values.

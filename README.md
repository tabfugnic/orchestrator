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

## Prepare independent verification

1. Install rootless Podman on the Linux worker with cgroup v2. Use a dedicated
   account. Check that Podman has no default secret mounts or injected credentials.
2. As that account, build the offline image from a clean, human-approved
   checkout before starting the worker. Repeat after approved changes to the
   toolchain or dependencies. This step needs network access.

   ```sh
   podman build -f Containerfile.verify -t localhost/orchestrator-verify:latest .
   ```

3. Check the first PR for **Independent verification**. The worker copies
   the fetched base and candidate Git snapshots into a disposable container.
   It runs the base's `bin/verify` with the base commit ID in a clean candidate
   checkout. The container has no external network, worker checkout or shared
   Cargo cache. Each run has 4 GiB of memory and 20 minutes.

The PR includes both commit IDs and the last 12,000 bytes of combined script
output. **Failed** means the script stopped at a failed step. **Unavailable**
means the worker could not confirm completion. Check Podman, the local image,
the time limit and the base script. **Stale** means a remote revision changed.
Compare both IDs with GitHub before relying on a pass. For missing or outdated
evidence, repeat the trusted procedure in an isolated environment on the
current pair. The worker still opens the PR for a human decision.

## Required verification

From the repository root, run `./bin/verify` with rustfmt and Clippy installed
(`rustup component add rustfmt clippy`). The worker integration test also needs
Git, Python 3 and loopback networking. No live service credentials are needed.

The [verification script](bin/verify) checks formatting without rewriting files,
builds the orchestrator, runs Clippy on all targets with warnings treated as
errors, and runs unit and integration tests. Cargo uses the committed lockfile
for the build, lint and test steps. Any failed step stops verification.

For independent review, use the [trusted base procedure](REVIEW.md#required-verification).

## Execution

Install Git 2.29+ and Codex CLI, configure Git identity and origin access, then run `codex login`. The worker fetches BASE_BRANCH (default main) from origin. It runs `codex exec --sandbox workspace-write` with the requirements and repository instructions. It removes the temporary checkout and keeps the local branch under `codex/<identifier>-run-<random suffix>`. Failures are logged with the issue identifier. Use a trusted repository and a dedicated account because worktrees share Git metadata. Inspect `git worktree list` after an interruption.

## Human review

Follow the [independent reviewer guide](REVIEW.md) when evaluating agent-produced changes.

Install GitHub CLI, run `gh auth login`, verify that `gh repo view` matches origin and configure noninteractive pushes. Grant the Linear key permission to comment. The worker pushes changes, opens a PR and comments with its URL. No changes or a failed run also produce a comment. The issue stays In Progress for human review. Check logs and GitHub if reporting fails. There is no automatic retry or merge.

After opening a PR the worker starts a fresh, ephemeral, read-only Codex session.
Use a CLI supporting `--ephemeral`, `--ignore-user-config` and `--no-read-memories`.
The reviewer gets the original issue and the fetched base's REVIEW.md in a
detached base checkout. It inspects the proposed commit through Git. This is
static review. The reviewer receives the verification status. Read the supporting
output in the PR body.

Grant GitHub CLI permission to read and comment on PRs. The worker checks the
PR head before and after review and posts an advisory comment with both commit
IDs. Compare them to the current revisions before relying on it. Later pushes
do not trigger another review. A stale or failed review produces a warning
instead of a recommendation. If posting fails, check Linear for the PR link.
The worker never submits a binding review or changes the PR in response.

The integration test requires Python 3 and loopback networking. It uses real Git and lineark-sdk with stand-ins for Linear, Codex, Podman and GitHub. For a live check, keep one control issue in Backlog and move a sample issue to Todo. Run twice with `--once` and follow the single PR link in Linear to verify the diff.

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

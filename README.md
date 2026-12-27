# Orchestrator

The worker claims one Linear issue at a time, runs Codex in a temporary Git
worktree and opens a GitHub pull request (PR) if the files change. The issue
stays **In Progress** for a human to review. The worker never merges a PR.

To check a change locally, go to [Required verification](#required-verification).
To evaluate a PR, follow the [independent reviewer guide](REVIEW.md).

## Prepare the Linear team

1. Check that the team has states named exactly **Todo** and **In Progress**.
   Set **Backlog** as the default. Disable automatic moves to **Todo** so a
   human decides which issues are ready.
2. Use **Copy model UUID** on the team in Linear. Set `LINEAR_TEAM_ID` to
   that UUID. When upgrading, replace `LINEAR_PROJECT_ID` with this setting.
3. Review the team's **Todo** list before starting. Every issue there is
   eligible, including standalone issues and issues in any project. Projects
   provide planning and review context only.
4. Create a Linear personal API key that can read and update issues and
   post comments.

**Run only one worker per team.** The worker reads an issue and moves it to
**In Progress** in separate requests. Two workers could claim the same issue,
and the update could overwrite a human edit. Work starts only after Linear
confirms the issue ID and new state.

## Prepare the worker account

Use a dedicated account and a dedicated clone of a trusted repository.
Worktrees share Git metadata. Keep tokens out of the origin URL, repository,
command arguments and diagnostic output.

1. Install Rust 1.90+, Git 2.29+, GitHub CLI (`gh`) and Codex CLI. The
   reviewer needs `--ephemeral`, `--ignore-user-config` and `--no-read-memories`.
2. In the target clone, configure Git identity and noninteractive fetch and
   push access to `origin`. Check that the base branch contains a nonempty
   `REVIEW.md` for the automated reviewer.
3. Run `gh auth login` with access to create, read and comment on PRs.
   In the clone, check that `gh repo view` shows the repository at `origin`.
4. Run `codex login` as the worker account.

## Run one poll

For continuous operation on Linux, you can skip this example and
[install the user service](#linux-user-service).

**This is a live run.** Stop any service polling the same team first.
From the orchestrator source directory, use Bash and replace the clone path
and team UUID below. Leave `LINEAR_ENDPOINT` unset for normal use. It
overrides `https://api.linear.app/graphql` for testing and receives the key.

```bash
cargo build --release --locked
export REPO_PATH=/absolute/path/to/clone
export BASE_BRANCH=main
export LINEAR_TEAM_ID='your-team-uuid'
read -rsp 'Linear API key> ' LINEAR_API_KEY
echo
export LINEAR_API_KEY
./target/release/orchestrator --once
```

With no eligible issue, the worker exits silently. Without `--once`, it
waits `POLL_SECONDS` after each poll, including after errors, then polls
again. Use a positive whole number of seconds (default 60).
`BASE_BRANCH` defaults to `main`.

For a live check, keep a control issue in **Backlog** and put only one sample
issue requiring a file change in **Todo**. Run the worker twice with
`--once`. Expect the sample in **In Progress**, the control still in
**Backlog** and one PR. Follow the link in Linear to check the diff.

## Check the result

1. The worker fetches the base branch from `origin` and runs
   `codex exec --sandbox workspace-write` with the issue and repository
   instructions. It commits changes, removes the worktree and keeps the
   local branch `codex/<identifier>-run-<random suffix>`.
2. If the files changed, the worker pushes that branch and opens a PR.
   A fresh, read-only Codex session uses the fetched base's `REVIEW.md`
   and the original issue to inspect the proposed commit through Git from
   a detached base worktree. It receives no independent verification results.
   Check [verification evidence](REVIEW.md#required-verification) separately.
3. The worker checks the PR head before and after review. It posts an
   advisory PR comment with both commit IDs or a warning if review failed
   or became stale. Compare both IDs with the current revisions. Later
   pushes do not trigger another review. The worker does not submit a
   binding review or edit the PR in response.
4. Check Linear for the PR link, a no-change report or a failure message.
   If the PR comment failed, look for the link in Linear. If reporting
   failed, check GitHub and the available worker logs.

## Recover after an interruption

The worker keeps no local queue or run history. It does not resume or retry
a claimed issue automatically. Before returning an issue to **Todo**, check
**In Progress** in Linear and search GitHub for an existing PR. In the
target clone, run `git worktree list` and `git branch --list 'codex/*'`
to find unfinished work.

## Required verification

From the repository root, run `./bin/verify` with rustfmt and Clippy installed
(`rustup component add rustfmt clippy`). The worker integration test also needs
Git, Python 3 and loopback networking. It uses real Git and `lineark-sdk`
with stand-ins for Linear, Codex and GitHub. No live credentials are needed.

The [verification script](bin/verify) checks formatting without rewriting files,
builds the orchestrator, runs Clippy on all targets with warnings treated as
errors, and runs unit and integration tests. Cargo uses the committed lockfile
for the build, lint and test steps. Any failed step stops verification.

For independent review, use the [trusted base procedure](REVIEW.md#required-verification).

## Linux user service

Run these commands from the source directory as the account configured above.
Use the account's credential helpers and CLI login stores. Keep tokens out
of the [unit file](systemd/orchestrator.service).

```bash
cargo build --release --locked
install -Dm755 target/release/orchestrator ~/.local/bin/orchestrator
install -Dm644 systemd/orchestrator.service ~/.config/systemd/user/orchestrator.service
install -d -m700 ~/.config/orchestrator
if [ ! -e ~/.config/orchestrator/worker.env ]; then
  install -m600 systemd/worker.env.example ~/.config/orchestrator/worker.env
fi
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
If a run stopped early, [check for unfinished work](#recover-after-an-interruption).
After a one-off run, use `systemctl --user start orchestrator.service` to resume polling.
After editing `worker.env`, run `systemctl --user restart orchestrator.service`
when the worker is idle to load the new values.

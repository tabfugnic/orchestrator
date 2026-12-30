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
3. Review the team's **Todo** list before starting. The worker considers
   standalone issues and issues in any project. It skips an issue until
   every issue blocking it has a **Completed** workflow status type.
   If the worker cannot verify the blockers, check its logs and make sure
   the API key can read the linked issues.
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
   push access to `origin`. Check that the base branch contains human-approved,
   nonempty instruction files for the planner (`PLANNER.md`), worker
   (`WORKER.md`) and automated reviewer (`REVIEW.md`).
3. Run `gh auth login` with access to create, read and comment on PRs.
   In the clone, check that `gh repo view` shows the repository at `origin`.
4. Run `codex login` as the worker account.
5. [Prepare the verification sandbox](#prepare-the-verification-sandbox).

## Prepare the verification sandbox

Use Linux with Bubblewrap (`bwrap`), GNU `timeout` and permission to create
user and network namespaces. The worker starts with an empty environment,
a private network and a fresh checkout. It mounts the system tools and
libraries in `/usr`, `/bin`, `/lib` and `/lib64` read-only. Keep credentials
out of these directories and the optional tool directory below. The worker
never falls back to running the checks directly on the host.

For this repository, install Git, a C linker and a standalone
Rust toolchain with rustfmt and Clippy in the system paths or under
`/opt/orchestrator-verify/bin`. Rustup proxies that depend on your home
directory cannot find their toolchain inside the sandbox.

Cargo runs offline. From a trusted base checkout, have an administrator
prepare a dedicated `/opt/orchestrator-verify` directory. With write access
to that directory, run the following and repeat when the lockfile changes.

```sh
cargo vendor --locked /opt/orchestrator-verify/vendor > /opt/orchestrator-verify/config.toml
```

Keep this directory read-only for the worker. The sandbox copies the
configuration into a temporary Cargo home. Run `cargo test --test worker`
on the host to exercise the PR flow. When Bubblewrap can create namespaces,
the test checks passing and failing candidates. Otherwise it checks that
the worker reports verification as unavailable.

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
2. If files changed, the worker runs the fetched base’s `bin/verify` with
   the base commit ID against the exact candidate. It pushes that commit
   and opens a PR even if checks fail or cannot run. The PR shows both
   commit IDs, the script result and up to the last 12,000 bytes of output.
   **Unavailable** includes setup errors and the 20-minute timeout.
   **Stale** means the base changed before publication. Compare both IDs
   before merging and rerun checks for any new revision.

   A fresh, read-only Codex session uses the fetched base's `REVIEW.md`
   and the original issue to inspect the proposed commit through Git from
   a detached base worktree. It receives the verification status, the same
   log excerpt as the PR and any available Linear project name, summary
   and overview.
   Check [verification evidence](REVIEW.md#required-verification) separately.
   To [rerun verification](#rerun-verification-from-the-approved-base), use the approved base.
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

### Verify committed changes independently

The standard build and [installation](#linux-user-service) include verification.
You need the [verification sandbox](#prepare-the-verification-sandbox) and
the tools your repository's checks use. The command needs no Linear or
GitHub credentials, separate verifier installation or Python runtime.

1. Use a trusted orchestrator binary. Go to the repository root or set
   `REPO_PATH` to that directory. The environment variable takes precedence.
2. Fetch the approved base and candidate commits yourself. The command uses
   local Git references and excludes all uncommitted changes.
3. Run `orchestrator verify` to check `HEAD` against `origin/main`.
   Set `BASE_BRANCH` to change the default branch. To choose commits directly,
   use `orchestrator verify [base [head]]`. For example, to check a PR
   against an independently approved base, run
   `orchestrator verify "${BASE:?set BASE to the approved commit}" HEAD`.
4. Compare the printed IDs with the intended commits. The command runs the
   base's `bin/verify` in the same isolated checkout as the worker, passes
   the base ID as its argument and prints the last 12,000 bytes of output.
   It does not publish results or start a poll.

Exit code 0 means the checks passed. For 1, inspect the failing check.
For 2, check the arguments, local commits, base script and sandbox setup,
then retry. An unavailable result gives no evidence that the checks passed.

### Check local edits in this repository

From the repository root, run `./bin/verify` with rustfmt and Clippy installed
(`rustup component add rustfmt clippy`). The worker integration test also needs
Git and loopback networking. It uses real Git and `lineark-sdk`
with stand-ins for Linear, Codex and GitHub. No live credentials are needed.

The [verification script](bin/verify) checks formatting without rewriting files,
builds the orchestrator, runs Clippy on all targets with warnings treated as
errors, and runs unit and integration tests. Cargo uses the committed lockfile
for the build, lint and test steps. Any failed step stops verification.

### Rerun verification from the approved base

Humans own `bin/verify`, `PLANNER.md`, `WORKER.md`, `REVIEW.md` and all `AGENTS.md` files. Use
their versions from the human-approved base commit. Set `BASE` to that
commit's full Git ID independently of the builder. From the root of a clean
candidate checkout in a trusted build environment, run the base script
against the candidate files.

```sh
(
    set -eu
    verifier=$(mktemp)
    trap 'rm -f "$verifier"' EXIT
    git show "${BASE:?set BASE to the approved commit}:bin/verify" > "$verifier"
    sh "$verifier" "$BASE"
)
```

The base script stops before Cargo if the candidate changes protected
instructions, the verifier, Cargo manifest, lockfile, Cargo configuration,
build script, toolchain selection, rustfmt or Clippy settings. Report any
such change for explicit human approval in a separate baseline update.
If the base lacks a verifier, humans must review and adopt the initial
script first. Never substitute the candidate script for missing evidence.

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

# Continuous polling on Linux

Use the same dedicated account for installation, Git, gh and Codex. Follow the
[worker setup](../README.md) for permissions, Git identity, origin and CLI
logins. Skip the shell exports and foreground run. Run **one worker per
project** across all hosts. Stop the service before using `--once` on that
project. Every Todo issue is eligible immediately at startup.

## Install and configure

From the repository root, run these commands once as the worker account.
The last command replaces any existing configuration, so skip it on upgrades.

```bash
cargo build --release --locked
install -Dm755 target/release/orchestrator ~/.local/bin/orchestrator
install -Dm644 systemd/orchestrator.service ~/.config/systemd/user/orchestrator.service
install -dm700 ~/.config/orchestrator
install -m600 systemd/worker.env.example ~/.config/orchestrator/worker.env
```

Edit `~/.config/orchestrator/worker.env` privately. Fill in the Linear personal
key, project UUID and absolute path to the target clone. Check the base branch
and positive polling interval in seconds. Use literal values without `export`
or shell expansion. Leave `LINEAR_ENDPOINT` unset for production.

Keep the file outside Git with mode 0600. Never put tokens in unit files,
remote URLs, command lines or logs. Use credential helpers and CLI login
stores. Avoid shell tracing, environment dumps and verbose HTTP logging.
The worker logs errors from external tools, so check diagnostics for secrets
before sharing. Processes running as this account may access its credentials.

## Check noninteractive access

The user manager does not source shell startup files. If necessary, adjust
PATH in the installed unit and match it in the check below. Run from the
target clone with the configured branch substituted for main.

```bash
systemd-run --user --wait --pipe --collect --working-directory="$PWD" \
  --setenv="PATH=$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin" \
  --setenv=GIT_TERMINAL_PROMPT=0 /bin/sh -ec '
    git ls-remote --exit-code origin refs/heads/main >/dev/null
    git push --dry-run origin HEAD:refs/heads/orchestrator-access-check
    gh auth status
    gh repo view --json nameWithOwner,viewerPermission
    codex login status
  ' </dev/null
```

Require success without prompts, the expected GitHub repository and write
access. The dry run leaves the remote unchanged. For SSH, configure a trusted
host key and credentials available to the user manager. A desktop keyring or
session agent may be unavailable after logout. Repeat checks after a cold
start if relying on unattended access.

## Operate

```bash
systemd-analyze --user verify ~/.config/systemd/user/orchestrator.service
systemctl --user daemon-reload
systemctl --user enable --now orchestrator.service
systemctl --user status orchestrator.service
journalctl --user -u orchestrator.service -n 50 -f
```

Idle polls are silent. Claims, outcomes and errors appear in the journal.
The worker waits POLL_SECONDS after each completed iteration, including
handled errors. A failed process restarts after 10 seconds.

```bash
systemctl --user stop orchestrator.service
systemctl --user is-active orchestrator.service  # expect inactive
```

A manual stop stays stopped until started again or the enabled unit is
activated on a subsequent user manager startup. Use `systemctl --user start
orchestrator.service` to resume. Stop while idle before upgrades or edits,
reload the manager after unit changes and start to reread the environment.
After interruption inspect In Progress issues, branches, `git worktree list`
and existing PRs before manually returning work to Todo. Restarting does
not recover jobs.

Normally the user manager starts at login and can stop after the last logout.
For boot without login and continued operation after logout, enable lingering
with `loginctl enable-linger "$USER"` (may require administrator approval).
Check with `loginctl show-user "$USER" -p Linger`. Home and credentials must
also be accessible at boot.

## Verify behavior

After building the release, run `python3 tests/systemd_idle.py` from the
repository root with a running systemd user manager. It verifies a temporary
copy of the unit with local binary and environment paths using
`systemd-analyze --user verify`. A loopback Linear stub returns no work.
The test observes two polls, kills only that idle test worker, checks for a
delayed restart with a new PID and more polls, then stops it and checks for
12 seconds that it stays inactive. It removes the temporary unit on exit.

### Live smoke test

This publishes a real branch and PR. Use an authorized test repository and
trusted project with no other workers or pending Todo issues.

1. Record the state and comments of a Backlog control. Start the service
   and move exactly one small, actionable code change to Todo.
2. Watch the journal for its claim and completion. Confirm In Progress in
   Linear and follow the single review link to the expected GitHub PR.
   Check the base branch, issue reference and diff.
3. Wait at least another full polling interval after completion plus request
   time. Check the journal for errors, search GitHub across all PR states by
   issue identifier and refresh Linear. Require one PR, one review link,
   no second claim and no changes, comments or PR for the Backlog control.
   Leave review and merge to a human.

## Uninstall

Stop while idle. Remove the private file only if retiring its configuration.

```bash
systemctl --user disable --now orchestrator.service
rm ~/.config/systemd/user/orchestrator.service
systemctl --user daemon-reload
rm ~/.local/bin/orchestrator ~/.config/orchestrator/worker.env
```

If lingering was enabled solely for this worker, undo it with
`loginctl disable-linger "$USER"`.

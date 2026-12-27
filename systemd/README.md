# Run one worker with systemd

Use the same Linux account as in the [setup and execution instructions](../README.md).
Run these commands from the source root without sudo. Keep **one worker per
project** across all hosts. Stop the service before running `--once` against
that project and wait for it to finish before starting the service again.

## Install and configure

For a first install with the default user configuration paths, run

```bash
cargo build --release --locked
install -Dm755 target/release/orchestrator ~/.local/bin/orchestrator
install -Dm644 systemd/orchestrator.service ~/.config/systemd/user/orchestrator.service
install -d -m700 ~/.config/orchestrator
config="$HOME/.config/orchestrator/worker.env"
test -e "$config" || install -m600 systemd/worker.env.example "$config"
chmod 600 "$config"
"${EDITOR:-vi}" "$config"
```

Edit only the private copy. Set the absolute clone path, base branch, Linear
project UUID and personal key (read, update and comment). Use a positive
poll interval in seconds. Leave LINEAR_ENDPOINT unset for production.
Use plain KEY=value lines without `export`, tilde or variable expansion.
The user manager does not run shell startup files. Override PATH in the file
if needed, including directories for Git, gh, Codex and their runtimes.

Keep the directory at 0700 and file at 0600. Use account credential stores
and a credential-free origin URL. Never put tokens in the repository, unit,
command arguments or logs. Avoid debug tracing and environment dumps.
Tool errors can reach the journal, so check for secrets before sharing logs.
Use a trusted account and repository since processes running as this user
can access the file.

## Check access before starting

Run a transient service with the same environment and no terminal. Check
the printed repository name against the intended origin. The Git dry run
contacts the push endpoint without updating refs. The Codex check makes a
small read-only model request and may incur usage.

```bash
systemd-analyze --user verify ~/.config/systemd/user/orchestrator.service
systemd-run --user --wait --pipe --collect \
  -p "Environment=PATH=$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin" \
  -p "EnvironmentFile=$HOME/.config/orchestrator/worker.env" \
  /bin/sh -ec '
    unset LINEAR_API_KEY LINEAR_TOKEN GH_TOKEN GITHUB_TOKEN
    export GIT_TERMINAL_PROMPT=0 GH_PROMPT_DISABLED=1
    cd "$REPO_PATH"
    git ls-remote --exit-code origin "refs/heads/$BASE_BRANCH" >/dev/null
    git push --dry-run origin HEAD:refs/heads/codex/access-check
    gh auth status
    gh repo view --json nameWithOwner --jq .nameWithOwner
    codex login status
    codex exec --sandbox read-only "Reply OK without using tools."
  ' </dev/null
```

Require success without prompts. If access depends on an interactive SSH
agent or unlocked desktop keyring, configure credentials available to the
user manager and repeat the check under the intended login conditions.

## Operate

Starting immediately considers every Todo issue. Check the project first.

```bash
systemctl --user daemon-reload
systemctl --user enable --now orchestrator.service
systemctl --user status orchestrator.service
journalctl --user -u orchestrator.service -n 50 -f
```

Ctrl-C exits the log viewer. Successful empty polls are silent. Poll errors
are logged and the loop continues. A failed process restarts after 10 seconds.
To stop, preferably while idle, run

```bash
systemctl --user stop orchestrator.service
```

A manual stop stays stopped until started again or the enabled unit is
activated at the next manager startup. Use `systemctl --user start orchestrator.service`
to resume. Changes to worker.env take effect on the next start. Reload the
manager after unit edits. After interruption inspect In Progress issues,
worktrees, branches and PRs before manually retrying. There is no job recovery.

Normally the user manager starts at login and can stop after the last logout.
For operation through logout or at boot before login, enable lingering with
`loginctl enable-linger "$USER"` (may need administrator approval). Verify with
`loginctl show-user "$USER" -p Linger`. Ensure home and credentials are
available before login.

## Verify the lifecycle without live work

After the release build, run `python3 tests/systemd.py` on a systemd host
with loopback available. It verifies a temporary copy of the unit with
systemd-analyze, substituting the release binary and a disposable environment.
A local Linear stub returns no issues. The test observes two polls, kills
only the idle test worker, checks for a delayed restart with a new PID and
more polls, then stops it and checks for inactivity beyond the restart delay.
It removes the temporary unit. Never kill a busy worker to test restart.

## Live smoke test

1. Use a trusted test project and repository where opening a PR is authorized.
   Record the state and comments of a Backlog control. Make one small,
   concrete file change request the only Todo issue.
2. Start the service. Watch for one claim and a review URL. Confirm the
   issue is In Progress and its Linear comment links to exactly one GitHub
   PR with the expected base and diff.
3. Wait at least two poll intervals after completion. Check the journal for
   failures, search GitHub for the identifier across all PR states and
   confirm there is still one PR and one link. Verify the control remains
   in Backlog with unchanged comments and no branch or PR. Leave review
   and merge to a human.

## Uninstall

```bash
systemctl --user disable --now orchestrator.service
rm ~/.config/systemd/user/orchestrator.service ~/.local/bin/orchestrator
systemctl --user daemon-reload
rm ~/.config/orchestrator/worker.env
rmdir ~/.config/orchestrator
```

Revoke a dedicated key when retired. Run `loginctl disable-linger "$USER"`
only if you enabled it solely for this worker and no other services need it.

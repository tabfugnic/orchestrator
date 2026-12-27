"""Offline black-box test. Git, lineark-sdk and the worker are real."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import subprocess
import sys
import tempfile
import threading

team = "test-team"
teams = {1: team, 2: team, 3: team, 4: team, 5: "other-team"}
projects = {1: "alpha", 2: "beta", 3: None, 4: None, 5: "alpha"}
comments = []
states = {1: "Todo", 2: "Todo", 3: "Todo", 4: "Backlog", 5: "Todo"}
claim_result = "rejected"


class Linear(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/graphql"
        assert self.headers["Authorization"] == "test-key"
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        variables = request["variables"]
        if "commentCreate" in request["query"]:
            comments.append(variables["input"])
            data = {"commentCreate": {"success": True, "comment": {"id": "posted"}}}
        elif "issueUpdate" in request["query"]:
            n = int(variables["id"])
            assert variables["input"]["stateId"] == "started" and states[n] == "Todo"
            if claim_result == "confirmed":
                states[n] = "In Progress"
            state_id = "started" if states[n] == "In Progress" else "todo"
            data = {"issueUpdate": {
                "success": claim_result != "rejected",
                "issue": {"id": str(n), "state": {"id": state_id, "name": states[n]}},
            }}
        else:
            assert variables["first"] == 1
            assert "project" not in variables["filter"]
            requested_team = variables["filter"]["team"]["id"]["eq"]
            assert requested_team == team
            assert variables["filter"]["state"]["name"]["eq"] == "Todo"
            nodes = [dict(id=str(n), identifier=f"TEST-{n}", title="Sample",
                          description="Follow the instructions", url=f"https://linear.app/test/{n}",
                          project={"id": projects[n]} if projects[n] else None,
                          state={"id": "todo", "name": states[n]},
                          team={"id": teams[n], "states": {"nodes": [{"id": "started", "name": "In Progress"}]}})
                     for n in states if teams[n] == requested_team and states[n] == "Todo"]
            data = {"issues": {"nodes": nodes[:1]}}
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"data": data}).encode())

    def log_message(self, *args):
        pass


def stub(name, script):
    path = root / name
    path.write_text("#!/bin/sh\nset -eu\n" + script)
    path.chmod(0o700)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=repo, text=True).strip()


def poll(expected=0):
    run = subprocess.run([sys.argv[1], "--once"], env=env, capture_output=True, text=True)
    assert run.returncode == expected, run.stderr


with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), Linear) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root = Path(tmp)
    repo = root / "repo"
    repo.mkdir()
    origin = root / "remote.git"
    git("init", "-q", "-b", "stable")
    git("config", "user.name", "Worker")
    git("config", "user.email", "test@example.com")
    (repo / "AGENTS.md").write_text("Write hello to greeting.txt")
    (repo / "REVIEW.md").write_text("Check the exact greeting")
    (repo / "bin").mkdir()
    (repo / "bin/verify").write_text("""set -eu
test -z "${LINEAR_API_KEY:-}${GH_TOKEN:-}${GITHUB_TOKEN:-}${PRIVATE_VALUE:-}"
test ! -e local-only
test ! -e "$PRIVATE_PATH_SENTINEL"
echo "Checked $(git rev-parse HEAD) against $1"
cat greeting.txt
if grep -qx unavailable greeting.txt; then
    echo "Missing test tool"
    exit 127
fi
grep -qx hello greeting.txt
""".replace("$PRIVATE_PATH_SENTINEL", str(repo / "local-only")))
    git("add", ".")
    git("commit", "-qm", "base")
    base = git("rev-parse", "HEAD")
    git("clone", "-q", "--bare", ".", str(origin))
    git("remote", "add", "origin", str(origin))
    (repo / "local-only").write_text("private")
    stub("codex", """
test "$1" = exec
test ! -e local-only
test ! -e greeting.txt
test -z "${LINEAR_API_KEY:-}"
prompt=$(cat)
echo "$prompt" | grep -q 'Follow the instructions'
if test "$3" = read-only; then
  test "$4" = --ephemeral
  echo "$prompt" | grep -q 'Check the exact greeting'
  if echo "$prompt" | grep -q 'Added greeting'; then exit 9; fi
  head=$(cat "$HEAD_LOG")
  echo "$prompt" | grep -q "git diff $(git rev-parse HEAD) $head"
  case "$MODE" in
    error) echo Approve; exit 1 ;;
    empty) exit 0 ;;
    stale) echo changed > "$HEAD_LOG" ;;
  esac
  if test "$(git show "$head:greeting.txt")" = hello; then
    echo Approve
    echo "Verified the exact greeting with git show."
  else
    echo "Changes required"
    echo "greeting.txt:1 contains goodbye. Replace with hello to meet the request and check the first line."
  fi
  exit 0
fi
test "$3" = workspace-write
echo "$prompt" | grep -q 'Write hello to greeting.txt'
pwd >> "$TRACE"
case "$prompt" in
  *TEST-1*)
    if test "$GREETING" = goodbye; then echo 'exit 0' > bin/verify; fi
    echo "$GREETING" > greeting.txt; echo 'Added greeting' ;;
  *TEST-2*) echo 'Nothing to change' ;;
  *TEST-3*) echo partial > broken; echo 'agent error' >&2; exit 2 ;;
  *) exit 3 ;;
esac
""")
    stub("gh", """
case "$1 $2" in
  'pr view') cat "$HEAD_LOG"; exit ;;
  'pr comment')
    test "$3" = https://github.com/example/repo/pull/7
    test "$4" = --body
    test "$MODE" != unpublished
    echo "$5" > "$REPORT"
    exit ;;
  'pr create') git ls-remote origin "refs/heads/$4" | cut -f1 > "$HEAD_LOG" ;;
  *) exit 1 ;;
esac
echo "$@" >> "$PR_LOG"
echo https://github.com/example/repo/pull/7
""")
    report = root / "review"
    env = dict(os.environ, PATH=tmp + ":" + os.environ["PATH"], NO_PROXY="127.0.0.1",
               TRACE=str(root / "trace"), PR_LOG=str(root / "prs"),
               PRIVATE_VALUE="secret", GH_TOKEN="secret", GITHUB_TOKEN="secret", LINEAR_API_KEY="test-key", LINEAR_TEAM_ID=team,
               LINEAR_ENDPOINT=f"http://127.0.0.1:{server.server_port}/graphql", REPO_PATH=str(repo),
               BASE_BRANCH="stable", GREETING="hello", MODE="ok",
               HEAD_LOG=str(root / "head"), REPORT=str(report))
    poll(1)
    assert not (root / "trace").exists()
    # Even a successful mutation must confirm the requested state.
    claim_result = "wrong-state"
    poll(1)
    assert not (root / "trace").exists()
    claim_result = "confirmed"
    poll()
    poll()
    poll(1)
    poll()
    assert list(states.values()) == ["In Progress"] * 3 + ["Backlog", "Todo"]
    assert [c["issueId"] for c in comments] == ["1", "2", "3"]
    assert "https://github.com/example/repo/pull/7" in comments[0]["body"]
    assert "Run failed" in comments[2]["body"]
    assert "without changes" in comments[1]["body"]
    assert len(set((root / "trace").read_text().splitlines())) == 3
    assert git("worktree", "list").count("[") == 1
    assert git("status", "--porcelain") == "?? local-only"
    branch = git("ls-remote", "--heads", "origin", "codex/TEST-1-*").split()[1]
    assert git("--git-dir", str(origin), "show", branch + ":greeting.txt") == "hello"
    assert len(git("ls-remote", "--heads", "origin").splitlines()) == 2
    pr = (root / "prs").read_text()
    assert pr.count("pr create") == 1 and "--base stable" in pr
    assert "https://linear.app/test/1" in pr and "Added greeting" in pr
    isolated = subprocess.run(["sh", "-c", "/usr/bin/bwrap --unshare-all --ro-bind / / true"],
                              stderr=subprocess.DEVNULL).returncode == 0
    if isolated:
        assert "Independent verification — Passed" in pr, pr
        assert f"Checked {git('rev-parse', branch)} against {base}" in pr
    else:
        assert "Independent verification — Unavailable" in pr, pr
    assert "Approve" in report.read_text()
    assert git("rev-parse", branch) in report.read_text()
    states[1] = "Todo"
    env["GREETING"] = "goodbye"
    poll()
    if isolated:
        pr = (root / "prs").read_text().split("pr create")[-1]
        assert "Independent verification — Failed" in pr, pr
        assert f"Checked {(root / 'head').read_text().strip()} against {base}" in pr
        assert "goodbye" in pr
    assert "Changes required" in report.read_text()
    assert "greeting.txt:1 contains goodbye" in report.read_text()
    assert len(git("ls-remote", "--heads", "origin").splitlines()) == 3
    assert len(comments) == 4
    states[1] = "Todo"
    env["GREETING"] = "unavailable"
    poll()
    pr = (root / "prs").read_text().split("pr create")[-1]
    assert "Independent verification — Unavailable" in pr, pr
    if isolated:
        assert "Missing test tool" in pr
    for mode in ("error", "empty", "stale", "unpublished"):
        states[1] = "Todo"
        env.update(MODE=mode, GREETING="hello")
        report.unlink()
        poll(1)
        assert "Independent review incomplete" in comments[-1]["body"]
        assert "/pull/7" in comments[-1]["body"]
        if mode == "unpublished":
            assert not report.exists()
        else:
            assert "No recommendation" in report.read_text()
            assert "Approve" not in report.read_text()
        assert len(git("worktree", "list").splitlines()) == 1
    # Simulate a concurrent base update after the worker has verified the candidate.
    hook = origin / "hooks/post-receive"
    hook.parent.mkdir(exist_ok=True)
    hook.write_text("#!/bin/sh\nread old new ref\ngit update-ref refs/heads/stable $new\n")
    hook.chmod(0o700)
    states[1] = "Todo"
    env.update(MODE="ok", GREETING="hello")
    poll()
    pr = (root / "prs").read_text().split("pr create")[-1]
    assert "Independent verification — Stale" in pr and base in pr, pr
    server.shutdown()

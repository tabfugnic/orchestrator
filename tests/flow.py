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
    git("add", ".")
    git("commit", "-qm", "base")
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
echo "$prompt" | grep -q 'Write hello to greeting.txt'
pwd >> "$TRACE"
case "$prompt" in
  *TEST-1*) echo hello > greeting.txt; echo 'Added greeting' ;;
  *TEST-2*) echo 'Nothing to change' ;;
  *TEST-3*) echo partial > broken; echo 'agent error' >&2; exit 2 ;;
  *) exit 3 ;;
esac
""")
    stub("gh", """
test "$1 $2" = 'pr create'
echo "$@" >> "$PR_LOG"
echo https://github.com/example/repo/pull/7
""")
    env = dict(os.environ, PATH=tmp + ":" + os.environ["PATH"], NO_PROXY="127.0.0.1",
               TRACE=str(root / "trace"), PR_LOG=str(root / "prs"),
               LINEAR_API_KEY="test-key", LINEAR_TEAM_ID=team,
               LINEAR_ENDPOINT=f"http://127.0.0.1:{server.server_port}/graphql", REPO_PATH=str(repo),
               BASE_BRANCH="stable")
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
    states[1] = "Todo"
    poll()
    assert len(git("ls-remote", "--heads", "origin").splitlines()) == 3
    assert len(comments) == 4
    server.shutdown()

"""Run explicitly on Linux with a user manager and a built release binary."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time


class IdleLinear(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert self.path == "/graphql"
        assert self.headers["Authorization"] == "test-key"
        assert body["variables"]["filter"]["state"]["name"]["eq"] == "Todo"
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"data":{"issues":{"nodes":[]}}}')
        self.server.polls += 1


def systemctl(*args):
    return subprocess.check_output(["systemctl", "--user", *args], text=True).strip()


def prop(name):
    return systemctl("show", unit.name, "--property", name, "--value")


def wait_for_polls(target):
    deadline = time.monotonic() + 25
    while server.polls < target:
        if time.monotonic() > deadline:
            raise TimeoutError(f"Only saw {server.polls} polls")
        time.sleep(0.2)


with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), IdleLinear) as server:
    server.polls = 0
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root = Path(tmp)
    binary = Path("target/release/orchestrator").resolve(strict=True)
    env = root / "worker.env"
    env.write_text(f"""LINEAR_API_KEY=test-key
LINEAR_PROJECT_ID=test-project
LINEAR_ENDPOINT=http://127.0.0.1:{server.server_port}/graphql
REPO_PATH={root}
POLL_SECONDS=1
""")
    unit = Path(os.environ["XDG_RUNTIME_DIR"]) / "systemd/user" / f"orchestrator-test-{root.name}.service"
    unit.parent.mkdir(parents=True, exist_ok=True)
    template = Path("systemd/orchestrator.service").read_text()
    with unit.open("x") as output:
        output.write(template.replace("%h/.local/bin/orchestrator", str(binary))
                     .replace("%h/.config/orchestrator/worker.env", str(env)))
    try:
        subprocess.run(["systemd-analyze", "--user", "verify", unit], check=True)
        systemctl("daemon-reload")
        systemctl("start", unit.name)
        wait_for_polls(2)
        pid = prop("MainPID")
        print(f"PID {pid} polling")
        start = time.monotonic()
        systemctl("kill", "--signal=SIGKILL", unit.name)
        wait_for_polls(server.polls + 2)
        assert time.monotonic() - start >= 10
        assert prop("NRestarts") == "1" and prop("MainPID") != pid
        print(f"PID {prop('MainPID')} polling after delayed restart")
        systemctl("stop", unit.name)
        count = server.polls
        time.sleep(12)
        assert prop("ActiveState") == "inactive" and prop("Result") == "success"
        assert server.polls == count
        print("Stopped cleanly and stayed inactive")
    finally:
        systemctl("stop", unit.name)
        unit.unlink()
        systemctl("daemon-reload")

"""Run manually after cargo build --release --locked on a systemd user host."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time


class IdleLinear(BaseHTTPRequestHandler):
    polls = 0

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        if self.path != "/graphql" or self.headers.get("Authorization") != "test-key":
            self.send_error(400)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"data":{"issues":{"nodes":[]}}}')
        IdleLinear.polls += 1

    def log_message(self, *args):
        pass


def ctl(*args):
    return subprocess.check_output(["systemctl", "--user", *args], text=True).strip()


def wait_for_polls(target):
    deadline = time.monotonic() + 25
    while IdleLinear.polls < target:
        if time.monotonic() >= deadline:
            raise RuntimeError(f"Only {IdleLinear.polls} polls, see journalctl --user -u {unit}")
        time.sleep(0.1)


root = Path(__file__).resolve().parents[1]
binary = (root / "target/release/orchestrator").resolve(strict=True)
template = (root / "systemd/orchestrator.service").read_text()
if "EnvironmentFile=%h/.config/orchestrator/worker.env\n" not in template:
    raise RuntimeError("Cannot isolate the test environment")
units = Path(os.environ["XDG_RUNTIME_DIR"]) / "systemd/user"
units.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory() as tmp, HTTPServer(("127.0.0.1", 0), IdleLinear) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    env = Path(tmp) / "worker.env"
    env.write_text(f"REPO_PATH={tmp}\nPOLL_SECONDS=1\nLINEAR_PROJECT_ID=test\n"
                   f"LINEAR_API_KEY=test-key\nLINEAR_ENDPOINT=http://127.0.0.1:{server.server_port}/graphql\n")
    service = units / f"orchestrator-{Path(tmp).name}.service"
    unit = service.name
    with service.open("x") as file:
        file.write(template.replace("%h/.local/bin/orchestrator", str(binary))
                   .replace("%h/.config/orchestrator/worker.env", str(env)))
    try:
        subprocess.run(["systemd-analyze", "--user", "verify", str(service)], check=True)
        ctl("daemon-reload")
        ctl("start", unit)
        wait_for_polls(2)
        pid = ctl("show", "-p", "MainPID", "--value", unit)
        print(f"PID {pid} polled twice")
        start = time.monotonic()
        ctl("kill", "--signal=SIGKILL", "--kill-whom=main", unit)
        wait_for_polls(IdleLinear.polls + 2)
        new_pid = ctl("show", "-p", "MainPID", "--value", unit)
        assert new_pid != pid and time.monotonic() - start >= 10
        assert ctl("show", "-p", "NRestarts", "--value", unit) == "1"
        print(f"PID {new_pid} resumed polling after delayed restart")
        ctl("stop", unit)
        count = IdleLinear.polls
        time.sleep(12)
        assert ctl("show", "-p", "ActiveState", "--value", unit) == "inactive"
        assert ctl("show", "-p", "Result", "--value", unit) == "success"
        assert IdleLinear.polls == count
        print("Clean stop, no further polls after 12 seconds")
    finally:
        try:
            ctl("stop", unit)
        finally:
            service.unlink()
            ctl("daemon-reload")

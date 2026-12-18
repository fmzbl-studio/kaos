"""Exercise a visual Abraxas turn through a local model and a real X11 window."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from ui_desktop import isolated_env
from visual_freeze_native import eventually, stop_fixture_daemons


def audit(binary, display, root):
    requests = []
    steps = [{"do": "state"}, {"do": "api", "topic": "tab.open"},
             {"op": "tab.open", "kind": "source", "source": "|(+ 17 25)|"},
             {"do": "theme", "mode": "light"}, {"do": "state"},
             {"op": "run.permission", "run": 7, "decision": "allow-session"},
             {"op": "process.reap"}, {"do": "theme", "mode": "dark"}, {"do": "state"}]

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def reply(self, obj):
            data = json.dumps(obj).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.reply({"data": [{"id": "fixture", "context_length": 65536}]})

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            index = len(requests)
            requests.append(body)
            message = {"content": "I opened the calculation in light mode. Please review the cleanup prompt."}
            if index < len(steps):
                message = {"content": None, "tool_calls": [{
                    "id": f"step_{index}", "type": "function", "function": {
                        "name": "app", "arguments": json.dumps({"request": json.dumps(steps[index])})}}]}
            self.reply({"choices": [{"message": message, "finish_reason": "stop"}],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 10}})

    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(isolated_env(root), DISPLAY=display, KAOS_BIN=str(binary),
                   KAOS_PLEROMA=str(root / "pleroma"), KAOS_MODEL="openrouter:fixture",
                   OPENROUTER_API_KEY="fixture", OPENROUTER_BASE_URL=f"http://127.0.0.1:{server.server_port}")
        app = subprocess.Popen([binary, "visual"], env=env, cwd=root, start_new_session=True)
        env["KAOS_APP_WINDOW"] = str(app.pid)

        def cli(*args):
            return subprocess.check_output([binary, "app", *args], cwd=root, env=env,
                                           text=True, timeout=20)

        try:
            eventually(lambda: (root / "processes/app" / str(app.pid) / "state.json").exists(), 25)
            index = json.loads(cli("api", "index"))
            assert "tab.open" in index["operations"]["tabs"] and "arguments" not in index
            assert "multiverse.agents" in index["operations"]["multiverse"]
            assert "kind" in json.loads(cli("api", "tab.open"))
            cli("ask", "Open a Source tab with |(+ 17 25)| and switch this window to light mode.")
            eventually(lambda: len(requests) > len(steps), 50)
            eventually(lambda: not json.loads(cli("state"))["abraxas"]["active"], 20)
            assert all(any(t["function"]["name"] == "app" for t in r.get("tools", []))
                       for r in requests[:len(steps)])
            replies = [m["content"] for m in requests[len(steps)]["messages"] if m["role"] == "tool"]
            assert len(replies) == len(steps), replies
            # The normal completion policy may request one review of the draft.
            extra = requests[len(steps) + 1:]
            assert not extra or (len(extra) == 1 and "SELF-REVIEW" in str(extra[0]["messages"][-1]))
            inbox = root / "processes/app" / str(app.pid) / "inbox.jsonl"
            verbs = [json.loads(line)["do"] for line in inbox.read_text().splitlines()]
            assert verbs.count("call") == 2 and verbs.count("theme") == 2, verbs
            initial = replies[0] if isinstance(replies[0], str) else replies[0][0]["text"]
            snapshot = json.loads(initial)
            assert "processes" not in snapshot and "training" not in snapshot["places"]
            assert all("state" not in tab for tab in snapshot["tabs"])
            assert "source" in str(replies[1]) and "theme: light" in str(replies[3]), replies
            assert "permission decision" in str(replies[5]), replies[5]
            assert "awaiting_confirmation" in str(replies[6]), replies[6]
            assert "visible modal" in str(replies[7]), replies[7]
            assert "confirmation_pending" in str(replies[8]), replies[8]
            state = json.loads(cli("state"))
            assert state["confirmation_pending"], state
            assert state["theme"] == "light" and "light" in str(replies[-1]), replies
            assert any(t["active"] and t["kind"] == "source" for t in state["tabs"]), state["tabs"]
            print("Abraxas inspected the window, discovered tab.open, opened Source and verified light mode.")
        finally:
            server.shutdown()
            if app.poll() is None:
                os.killpg(app.pid, signal.SIGTERM)
                app.wait(timeout=10)
            stop_fixture_daemons(root)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as home:
        x = subprocess.Popen([sys.argv[2], "-displayfd", "1", "-screen", "0", "1280x900x24",
                              "-nolisten", "tcp"], stdout=subprocess.PIPE, text=True)
        try:
            audit(Path(sys.argv[1]).resolve(), ":" + x.stdout.readline().strip(), Path(home))
        finally:
            x.terminate()
            x.wait(timeout=5)

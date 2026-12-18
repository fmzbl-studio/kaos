"""Exercise the real chat tool loop against a local OpenRouter fixture."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading


def audit(binary, cap):
    outer, inner = [], []
    programs = ["|(+ 19 23)|", '"first inner request"', '"second inner request"']

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def respond(self, data):
            payload = json.dumps(data).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def do_GET(self):
            self.respond({"data": [{"id": "fixture", "context_length": 32768}]})

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if body.get("tools"):
                index = len(outer)
                outer.append(body)
                message = {"content": "Audit complete."}
                if index < len(programs):
                    message = {"content": None, "tool_calls": [{
                        "id": f"eval_{index}", "type": "function", "function": {
                            "name": "rebis_eval",
                            "arguments": json.dumps({"source": programs[index]})}}]}
            else:
                inner.append(body)
                message = {"content": "cedar-739"}
            self.respond({"choices": [{"message": message, "finish_reason": "stop"}],
                          "usage": {"prompt_tokens": 10, "completion_tokens": 10}})

    with tempfile.TemporaryDirectory() as root, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        env = dict(PATH=os.environ["PATH"], HOME=root, XDG_CONFIG_HOME=root,
                   KAOS_SESSION_DIR=root + "/sessions", KAOS_MODEL="openrouter:fixture",
                   OPENROUTER_API_KEY="fixture", KAOS_REBIS_MAX_CALLS=str(cap),
                   OPENROUTER_BASE_URL=f"http://127.0.0.1:{server.server_port}")
        try:
            result = subprocess.run([binary, "chat", "Run the requested Rebis calculations."],
                                    cwd=root, env=env, capture_output=True, text=True, timeout=45)
        finally:
            server.shutdown()
            thread.join()
    assert result.returncode == 0 and "Audit complete." in result.stdout, result
    assert len(outer) == 4 and len(inner) == cap, (len(outer), len(inner))
    names = {t["function"]["name"] for t in outer[0]["tools"]}
    assert "rebis_eval" in names and "app" not in names, names
    replies = [json.dumps(m["content"]) for m in outer[-1]["messages"] if m["role"] == "tool"]
    assert len(replies) == 3 and "42" in replies[0] and "0 model call" in replies[0], replies
    if cap:
        assert "first inner request" in json.dumps(inner[0])
        assert "cedar-739" in replies[1] and "1 model call" in replies[1], replies
    for reply in replies[1 + cap:]:
        assert "budget" in reply.lower() or "limit" in reply.lower(), replies
    print(f"cap {cap}: arithmetic, nested calls, and refusal verified")


if __name__ == "__main__":
    for cap in (0, 1):
        audit(Path(sys.argv[1]).resolve(), cap)

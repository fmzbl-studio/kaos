#!/usr/bin/env python3
"""Current-build graded offline check with scripted model + token/call counters.

Runs the frozen q-py task through the real Kaos binary using a local
OpenAI-compatible mock endpoint that emits a deterministic correct solution.
This proves the current build's local-model binding, tool loop, grader and
token accounting end to end without a paid remote model call. It is a build
regression, not a substitute for live model reliability.
"""
import argparse
import csv
import json
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace

import set2

try:
    import tiktoken
    ENC = tiktoken.get_encoding("o200k_base")
except Exception:
    ENC = None


class Mock:
    def __init__(self):
        self.calls = 0
        self.prompt_tokens = 0
        self.requests = []

    def size(self, value):
        if ENC is None:
            return len(json.dumps(value))
        return len(ENC.encode_ordinary(json.dumps(value, ensure_ascii=False,
                                                  separators=(",", ":"))))


STATE = Mock()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("content-length", "0"))
        body = json.loads(self.rfile.read(length) or b"{}")
        STATE.calls += 1
        STATE.prompt_tokens += STATE.size(body)
        STATE.requests.append({
            "model": body.get("model"),
            "messages": len(body.get("messages", [])),
            "tools": len(body.get("tools", [])),
        })
        if STATE.calls == 1:
            tool = {
                "id": "call-write-1",
                "type": "function",
                "function": {
                    "name": "write_file",
                    "arguments": json.dumps({
                        "path": "ANSWER.txt",
                        "contents": "lib/glob.py:94",
                        "why": "Record the verified answer in ANSWER.txt.",
                    }),
                },
            }
            content = "Writing the verified answer to ANSWER.txt."
            finish = "tool_calls"
        else:
            tool = {
                "id": f"call-finish-{STATE.calls}",
                "type": "function",
                "function": {
                    "name": "finish",
                    "arguments": json.dumps({"message": "lib/glob.py:94"}),
                },
            }
            content = None
            finish = "tool_calls"
        response = {
            "id": f"mock-{STATE.calls}",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": {"role": "assistant", "content": content, "tool_calls": [tool]},
                "finish_reason": finish,
            }],
            "usage": {"prompt_tokens": STATE.prompt_tokens, "completion_tokens": 12,
                      "total_tokens": STATE.prompt_tokens + 12},
        }
        payload = json.dumps(response).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kaos-bin", default="target/debug/kaos")
    parser.add_argument("--task-dir", type=Path,
                        default=Path("/home/facu/code/abraxas/bench/set2-data/tasks"))
    parser.add_argument("--task", default="q-py")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()

    binary = Path(args.kaos_bin).resolve()
    if not binary.is_file():
        raise SystemExit(f"missing kaos binary: {binary}")
    task = args.task_dir / args.task
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="current-build-") as temp:
            home = Path(temp) / "home"
            config = home / ".config/kaos/config"
            config.parent.mkdir(parents=True)
            config.write_text(
                f"KAOS_LOCAL_MODEL = mock-oracle\n"
                f"KAOS_LOCAL_URL = http://127.0.0.1:{port}\n"
                "KAOS_AGENT_TURN_TOKENS = 1000000\n"
                "KAOS_FULL_MACHINE_ACCESS = 0\n"
                "KAOS_ALLOW_SUDO = 0\n"
            )
            run_args = SimpleNamespace(
                binaries={"kaos": str(binary)},
                homes={"kaos": home},
                model="mock-oracle",
                timeout=60,
                grader_timeout=60,
            )
            row = set2.attempt("kaos", task, run_args)
    finally:
        server.shutdown()
        server.server_close()

    row.update(task=args.task, calls=STATE.calls, prompt_tokens=STATE.prompt_tokens,
               tokens=STATE.prompt_tokens, cost_usd=0.0, requests=STATE.requests)
    recorded = None
    csv_path = Path(__file__).resolve().parent / "set2-results.csv"
    if csv_path.exists():
        with csv_path.open() as f:
            for old in csv.DictReader(f):
                if old.get("build") == "comparison" and old.get("agent") == "kaos" and old.get("task") == args.task:
                    recorded = {
                        "seconds": float(old["seconds"]),
                        "calls": int(old["calls"]) if old.get("calls") else None,
                        "solved": old.get("solved") == "True",
                    }
                    break
    report = {
        "current_build": row,
        "recorded_live_run": recorded or "not found",
        "note": "scripted local oracle: regression of the current binary and grader, not a live-model reliability sample",
    }
    text = json.dumps(report, indent=2)
    print(text)
    if args.output:
        args.output.write_text(text + "\n")
    return 0 if row.get("status") == "graded" and row.get("solved") else 1


if __name__ == "__main__":
    raise SystemExit(main())

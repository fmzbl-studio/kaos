#!/usr/bin/env python3
"""Offline regression: visible narration and empty-reply recovery in chat hosts.

Run with: python3 tests/chat_progress_native.py target/debug/kaos
The OpenRouter-compatible endpoint is local; no credentials or paid calls are used.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def audit(binary):
    with tempfile.TemporaryDirectory(prefix="kaos-chat-progress-") as temporary:
        root = Path(temporary)
        requests = {}
        paragraph = "I found the missing receipt. I’m saving it and will check the result next."
        answer = "Saved the receipt in receipt.txt."

        class Provider(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def respond(self, reply):
                data = json.dumps(reply).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                self.respond({"data": [{"id": "fixture", "context_length": 32768}]})

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                case = self.path.split("/")[1]
                tape = requests.setdefault(case, [])
                tape.append(body)
                if case == "abraxas_cached":
                    message = {"content": None} if len(tape) == 1 else {
                        "content": [{"type": "text", "text": "The requested summary is ready."}]}
                elif len(tape) == 1:
                    message = {"content": paragraph, "tool_calls": [{
                        "id": "save_receipt", "type": "function", "function": {
                            "name": "write_file", "arguments": json.dumps({
                                "path": "receipt.txt", "contents": "saved exactly once"})}}]}
                elif len(tape) == 2:
                    message = {"content": None, "reasoning": "private fixture reasoning"}
                else:
                    message = {"content": [{"type": "text", "text": answer}]}
                self.respond({"choices": [{"message": message, "finish_reason": "stop"}],
                              "usage": {"prompt_tokens": 10, "completion_tokens": 10}})

        server = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        base = {key: value for key, value in os.environ.items()
                if not key.startswith(("KAOS_", "OPENAI_", "OPENROUTER_", "ANTHROPIC_"))}
        try:
            for case in ("chat", "god", "abraxas", "abraxas_cached"):
                cwd = root / case
                cwd.mkdir()
                env = dict(base, XDG_CONFIG_HOME=str(cwd / "config"),
                           KAOS_SESSION_DIR=str(cwd / "sessions"),
                           KAOS_PROCESSES_DIR=str(cwd / "processes"),
                           KAOS_MODEL="openrouter:fixture", OPENROUTER_API_KEY="local-fixture",
                           OPENROUTER_BASE_URL=f"http://127.0.0.1:{server.server_port}/{case}",
                           KAOS_CHAT_OUTPUT="1", KAOS_CHAT_TRACE="0", KAOS_FOLD="1",
                           KAOS_CHAOS_DEPTH="panel", KAOS_CHAOS_ATTEMPTS="1",
                           KAOS_VISUAL_MEMORY="off", KAOS_COLLECTION_FETCH="0",
                           KAOS_AUTO="0", KAOS_PLEROMA="home")
                prompt = "Inspect the project and save a receipt of the check in receipt.txt."
                command, payload = [str(binary), "chat", prompt], None
                if case == "god":
                    env["KAOS_GOD_AGENT"] = "1"
                if case.startswith("abraxas"):
                    if case == "abraxas_cached":
                        prompt = "Write a brief summary of the supplied context."
                    setup = subprocess.run([str(binary), "universe", "gods", "--root", "home"],
                                           cwd=cwd, env=dict(env, KAOS_MODEL="sim"),
                                           capture_output=True, text=True, timeout=30)
                    assert setup.returncode == 0, setup.stderr
                    result = cwd / "turn.result"
                    payload = json.dumps(dict(
                        request=prompt, registry=str(cwd / "sessions/god/.universe"),
                        universe="origin", model="openrouter:fixture", cwd=str(cwd),
                        executable=str(binary), session_dir=str(cwd / "sessions"),
                        inbox=str(cwd / "inbox"), result=str(result), visual=True))
                    command = [str(binary), "abraxas", "--worker"]
                completed = subprocess.run(command, cwd=cwd, env=env, input=payload,
                                           capture_output=True, text=True, timeout=45)
                assert completed.returncode == 0, (case, completed.stdout, completed.stderr)
                tape = requests.get(case, [])
                if case == "abraxas_cached":
                    assert len(tape) == 2, (case, len(tape), completed.stdout, completed.stderr)
                    landed = json.loads(result.read_text())
                    assert "error" not in landed, landed
                    assert landed["speech"] == "The requested summary is ready.", landed
                    assert tape[1]["messages"][:len(tape[0]["messages"])] == tape[0]["messages"], (
                        "empty retry must retain the entire cached context")
                    assert len(tape[1]["messages"]) == len(tape[0]["messages"]) + 1, (
                        "empty retry should append exactly its recovery instruction")
                    print("abraxas cached planner: null content retried, content blocks delivered")
                    continue
                assert 3 <= len(tape) <= 4, (case, len(tape), completed.stdout, completed.stderr)
                assert "completed actions must not be repeated" in json.dumps(tape[2])
                assert "save_receipt" in json.dumps(tape[2]), "recovery lost the tool history"
                assert (cwd / "receipt.txt").read_text() == "saved exactly once"
                if case == "abraxas":
                    events = [json.loads(line) for line in completed.stdout.splitlines() if line.startswith("{")]
                    progress = [event["step"] for event in events if event.get("step", "").startswith("say ")]
                    landed = json.loads(result.read_text())
                    assert "error" not in landed, landed
                    assert landed["speech"] == answer, landed
                else:
                    progress = [line for line in completed.stdout.split("\n") if "FOLD_SAY\x1fsay" in line]
                    assert completed.stdout.rstrip().endswith(answer), completed.stdout
                assert any(paragraph in line for line in progress), (case, progress, completed.stdout)
                assert all("private fixture reasoning" not in line and "tool_calls" not in line
                           for line in progress), progress
                print(f"{case}: visible paragraph, retained tool history, empty reply recovered")
        finally:
            server.shutdown()
            server.server_close()
            thread.join(timeout=5)


if __name__ == "__main__":
    audit(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/kaos").resolve())

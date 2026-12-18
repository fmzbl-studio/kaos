#!/usr/bin/env python3
"""The multiverse data server — one small lens over the real Kaos store.

Kaos never launches the browser you use, and this server never writes to the
store it reads: every endpoint is a read over the live files that the God
session, the universe and the run desk already keep, so what the UI shows is
what is on disk at the moment it asks. Static files come from this directory;
`/api/*` answers are generated fresh from:

  ~/.kaos/sessions/god/<session>/context   the God session (graph, tabs, gods)
  ~/.kaos/sessions/god/.universe           the universe (laws, chronicle)
  ~/.kaos/runs                             the Rebis run desk
  ~/code/kaos                              the repo's own .rebis programs

Launch:  python3 refresher.py            (serves http://127.0.0.1:8787)
         python3 refresher.py --port 8901 --open
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import time
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HOME = Path.home()
SESSION = HOME / ".kaos/sessions/god/6e29a6b0b45b24e8-1a0b2a51391"
CONTEXT = SESSION / "context"
UNIVERSE = HOME / ".kaos/sessions/god/.universe"
ORIGIN = UNIVERSE / "origin"
RUNS = HOME / ".kaos/runs"
REPO = Path(__file__).resolve().parent.parent.parent
UI = Path(__file__).resolve().parent


def read_json(path: Path):
    try:
        return json.loads(path.read_text(encoding="utf-8", errors="replace"))
    except FileNotFoundError:
        return {"_missing": str(path)}
    except Exception as exc:  # unreadable is data too: show it, never hide it
        return {"_error": f"{exc}"}


def parse_runs() -> list[dict]:
    """The run desk keeps one `run-N.txt` per Rebis run: a small header of
    `key: value` lines, a blank line, then the command. Headers only — the
    body belongs to the run, not the listing."""
    out = []
    for path in RUNS.glob("run-*.txt"):
        try:
            num = int(path.stem[4:])
        except ValueError:
            continue
        header: dict = {}
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            if not line.strip():
                break
            key, _, value = line.partition(":")
            header[key.strip()] = value.strip()
        if not header:
            continue
        header["n"] = num
        header["mtime_ms"] = int(path.stat().st_mtime * 1000)
        out.append(header)
    out.sort(key=lambda r: r["n"], reverse=True)
    return out


def parse_programs() -> list[dict]:
    """Rebis programs: the repo's own files, plus the orchestration source the
    God session is running, if it has one."""
    out = []

    def add(path: Path, name: str):
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
            size = path.stat().st_size
        except OSError:
            return
        first = ""
        for line in text.splitlines():
            stripped = line.strip()
            if stripped and not stripped.startswith("//"):
                first = stripped
                break
        out.append({"name": name, "bytes": size, "first": first[:180],
                    "lines": text.count("\n") + 1})

    for path in sorted(REPO.glob("*.rebis")):
        add(path, path.name)
    add(CONTEXT / "orchestration/source.rebis", "orchestration/source.rebis")
    return out


def parse_summary() -> dict:
    runs = parse_runs()
    states: dict[str, int] = {}
    for run in runs:
        states[run.get("state", "?")] = states.get(run.get("state", "?"), 0) + 1
    laws = read_json(ORIGIN / "laws.json")
    members = read_json(ORIGIN / "members.json")
    return {
        "runs": len(runs),
        "states": states,
        "latest_run": runs[0]["n"] if runs else None,
        "laws": len(laws.get("laws", [])) if isinstance(laws, dict) else 0,
        "gods": len(members.get("gods", [])) if isinstance(members, dict) else 0,
        "multiverse": read_json(UNIVERSE / "catalog.json"),
    }


def turn_counts() -> dict[int, int]:
    """How many turn files each agent has folded in this session."""
    out: dict[int, int] = {}
    agents = CONTEXT / "agents"
    if not agents.is_dir():
        return out
    for adir in agents.iterdir():
        if adir.is_dir() and adir.name.isdigit():
            turns = adir / "turns"
            out[int(adir.name)] = len([p for p in turns.iterdir()
                                       if p.is_file()]) if turns.is_dir() else 0
    return out


def api_graph():
    """The being graph in the shape the UI draws: beings with turn counts and
    degree, links between them (`manager` kind for management edges), plus the
    raw management table for reference."""
    raw = read_json(CONTEXT / "network/graph.json")
    counts = turn_counts()
    nodes = raw.get("nodes", []) if isinstance(raw, dict) else []
    mgmt = raw.get("management", []) if isinstance(raw, dict) else []

    beings = []
    for n in nodes:
        beings.append({
            "id": str(n.get("id")),
            "name": n.get("name") or n.get("id"),
            "role": n.get("role") or ("God" if n.get("manager") is None
                                      else "worker"),
            "model": n.get("model") or "—",
            "status": n.get("status") or "—",
            "turns": counts.get(n.get("id"), 0),
            "task": n.get("task") or "",
        })
    ids = {b["id"] for b in beings}
    degree: dict[str, int] = {b["id"]: 0 for b in beings}
    links = []
    for m in mgmt:
        a, b = str(m.get("manager")), str(m.get("agent"))
        if a in ids and b in ids:
            links.append({"source": a, "target": b, "kind": "manager"})
            degree[a] += 1
            degree[b] += 1
    for b in beings:
        b["degree"] = degree[b["id"]]
    return {
        "beings": beings,
        "links": links,
        "management": mgmt,
        "manager": raw.get("manager") if isinstance(raw, dict) else None,
    }


def api_workspace():
    return read_json(CONTEXT / "workspace.json")


def api_settings():
    return read_json(CONTEXT / "settings.json")


def api_gods():
    return read_json(CONTEXT / "gods/index.json")


def api_cosmos():
    return read_json(UNIVERSE / "cosmos.json")


def api_laws():
    return read_json(ORIGIN / "laws.json")


def api_members():
    return read_json(ORIGIN / "members.json")


def api_memory():
    return {"memory": (CONTEXT / "universe/memory.md").read_text(
        encoding="utf-8", errors="replace")}


def api_summary():
    s = parse_summary()
    states = s.get("states", {})
    text = [f"{s['runs']} rebis runs"]
    if states:
        text.append(" · ".join(f"{k} {v}" for k, v in sorted(states.items())))
    text.append(f"{s['gods']} gods · {s['laws']} laws")
    s["text"] = " — ".join(text)
    s["paths"] = (f"store {ORIGIN}  ·  universe {UNIVERSE}"
                  f"  ·  session {CONTEXT.name}  ·  runs {RUNS}")
    return s


def api_runs():
    return {"runs": parse_runs()[:60]}


def api_programs():
    return {"programs": parse_programs()}


def parse_chronicle(limit: int = 200) -> list[dict]:
    """The chronicle TSVs: ts, universe, '-', subject, verb, object, weight, note."""
    entries: list[dict] = []
    for path in sorted((ORIGIN / "chronicle").glob("*.tsv")):
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            if not line.strip():
                continue
            f = line.split("\t")
            if len(f) < 8:
                continue
            entries.append({
                "at": int(f[0]) if f[0].isdigit() else None,
                "universe": f[1],
                "subject": f[3],
                "verb": f[4],
                "object": f[5],
                "weight": f[6],
                "note": f[7],
            })
    entries.sort(key=lambda e: e["at"] or 0)
    return entries[-limit:]


def api_chronicle():
    return {"entries": parse_chronicle()}


def api_turns() -> dict:
    """Per-being rite records: every agents/<id>/turns/ entry in the session."""
    names: dict[str, str] = {}
    try:
        for n in (read_json(CONTEXT / "network/graph.json")
                  .get("nodes", []) or []):
            names[str(n.get("id"))] = n.get("name") or str(n.get("id"))
    except Exception:
        pass
    beings = []
    for adir in sorted((CONTEXT / "agents").glob("*")):
        if not adir.is_dir():
            continue
        turns = []
        for t in sorted((adir / "turns").glob("*")):
            if t.is_file():
                turns.append({"name": t.name, "bytes": t.stat().st_size})
        beings.append({
            "id": adir.name,
            "name": names.get(adir.name, adir.name),
            "records": turns,
        })
    return {"beings": beings}


ENDPOINTS = {
    "graph.json": api_graph,
    "workspace.json": api_workspace,
    "settings.json": api_settings,
    "gods.json": api_gods,
    "cosmos.json": api_cosmos,
    "laws.json": api_laws,
    "members.json": api_members,
    "memory.json": api_memory,
    "summary.json": api_summary,
    "runs.json": api_runs,
    "programs.json": api_programs,
    "chronicle.json": api_chronicle,
    "turns.json": api_turns,
}

TYPES = {
    ".html": "text/html; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".ico": "image/x-icon",
}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self) -> None:  # noqa: N802 — stdlib naming
        path = self.path.split("?", 1)[0].split("#", 1)[0]
        if path.startswith("/api/"):
            self.api(path[len("/api/"):])
            return
        self.static(path)

    # -- answers ---------------------------------------------------------

    def send_body(self, body: bytes, ctype: str) -> None:
        etag = '"' + hashlib.sha1(body).hexdigest()[:16] + '"'
        if self.headers.get("If-None-Match") == etag:
            self.send_response(304)
            self.send_header("ETag", etag)
            self.send_header("Cache-Control", "no-cache")
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("ETag", etag)
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()
        self.wfile.write(body)

    def api(self, name: str) -> None:
        fn = ENDPOINTS.get(name)
        if fn is None:
            body = json.dumps({"_error": f"no such endpoint {name}"}).encode()
            self.send_response(404)
            self.send_header("Content-Type", TYPES[".json"])
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        try:
            body = json.dumps(fn(), default=str).encode()
        except Exception as exc:
            body = json.dumps({"_error": str(exc)}).encode()
        self.send_body(body, TYPES[".json"])

    def static(self, path: str) -> None:
        name = path.lstrip("/") or "index.html"
        target = (UI / name).resolve()
        if not str(target).startswith(str(UI.resolve())):
            self.send_error(403)
            return
        if not target.is_file():
            self.send_error(404, "no such file")
            return
        body = target.read_bytes()
        self.send_body(body, TYPES.get(target.suffix, "application/octet-stream"))

    def log_message(self, fmt: str, *args) -> None:  # quiet by default
        if VERBOSE:
            super().log_message(fmt, *args)


VERBOSE = False


def main() -> None:
    global VERBOSE
    parser = argparse.ArgumentParser(description="serve the kaos multiverse UI")
    parser.add_argument("--port", type=int, default=8787)
    parser.add_argument("--open", action="store_true", help="open a browser tab")
    parser.add_argument("-v", "--verbose", action="store_true")
    args = parser.parse_args()
    VERBOSE = args.verbose

    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    url = f"http://127.0.0.1:{args.port}/"
    print(f"☽ kaos multiverse — {url}")
    print("  beings · gods · rituals · rebis · runs — live from the Kaos store")
    print("  Ctrl-C folds the lens back up.")
    if args.open:
        webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nclosed.")


if __name__ == "__main__":
    main()

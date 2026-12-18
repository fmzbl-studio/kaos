#!/usr/bin/env python3
"""Offline token/call/latency comparison: current Kaos replays vs recorded runs.

Usage:
  token_compare.py REPLAY.log LONG.log [agent-runtime-15d00e5.csv] [set2-results.csv]
No network or model calls. Missing OpenCode token/call cells are printed as
"not recorded", never estimated.
"""
import csv
import json
import statistics
import sys
from collections import defaultdict
from pathlib import Path

import tiktoken

from benchmark_contract import require_complete

enc = tiktoken.get_encoding("o200k_base")


def compact_tokens(value):
    text = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return len(enc.encode_ordinary(text))


def replay(log):
    frames = [
        json.loads(line.removeprefix("REPLAY "))
        for line in Path(log).read_text().splitlines()
        if line.startswith("REPLAY ")
    ]
    counts = [compact_tokens(frame) for frame in frames]
    return {
        "requests": len(counts),
        "total_tokens": sum(counts),
        "mean_tokens_per_request": round(statistics.mean(counts), 2),
        "tool_schema": compact_tokens(frames[0]["tools"]),
        "system_message": compact_tokens(frames[0]["messages"][0]),
    }


def long_replay(log):
    arms = defaultdict(list)
    for line in Path(log).read_text().splitlines():
        if line.startswith("LONG "):
            row = json.loads(line[5:])
            arms[row["arm"]].append(row)
    out = {}
    for arm, rows in arms.items():
        total = fresh = rewrites = 0
        previous = []
        for row in rows:
            req = row["request"]
            text = json.dumps(
                {"tools": req["tools"], "messages": req["messages"]},
                separators=(",", ":"),
                ensure_ascii=False,
            )
            tokens = enc.encode_ordinary(text)
            shared = next(
                (i for i, (a, b) in enumerate(zip(previous, tokens)) if a != b),
                min(len(previous), len(tokens)),
            )
            rewrites += shared + 8 < len(previous)
            fresh += len(tokens) - shared
            total += len(tokens)
            previous = tokens
        out[arm] = {
            "requests": len(rows),
            "total_tokens": total,
            "fresh_tokens": fresh,
            "prefix_rewrites": rewrites,
            "weighted_at_10_percent": round(fresh + (total - fresh) * 0.1),
        }
    return out


def csv_summary(path, build=None, allow_incomplete=False):
    rows = list(csv.DictReader(Path(path).open()))
    if build:
        rows = [r for r in rows if r.get("build") == build]
    require_complete(rows, allow_incomplete, source=Path(path).name)
    out = {}
    by_agent = defaultdict(list)
    for row in rows:
        by_agent[row["agent"]].append(row)
    for agent, mine in sorted(by_agent.items()):
        graded = [r for r in mine if r.get("status") == "graded"]
        seconds = [float(r["seconds"]) for r in graded]
        calls = [int(r["calls"]) for r in graded if r.get("calls")]
        out[agent] = {
            "attempts": len(graded),
            "solved": sum(r["solved"] == "True" for r in graded),
            "mean_seconds": round(statistics.mean(seconds), 2) if seconds else None,
            "calls_min_mean_max": (
                [min(calls), round(statistics.mean(calls), 2), max(calls)]
                if calls
                else "not recorded"
            ),
            "token_count": "not recorded",
        }
    return out


def main():
    args = sys.argv[1:]
    allow = "--allow-incomplete" in args
    args = [a for a in args if a != "--allow-incomplete"]
    replay_log = args[0] if len(args) > 0 else None
    long_log = args[1] if len(args) > 1 else None
    result = {
        "current_kaos_replay": replay(replay_log) if replay_log else None,
        "current_kaos_long_replay": long_replay(long_log) if long_log else None,
        "recorded_runs": {},
    }
    for path in args[2:] or [
        "bench/vs-opencode/agent-runtime-15d00e5.csv",
        "bench/vs-opencode/set2-results.csv",
    ]:
        name = Path(path).name
        result["recorded_runs"][name] = csv_summary(
            path, "comparison" if name == "set2-results.csv" else None, allow
        )
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()

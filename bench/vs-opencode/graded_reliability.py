#!/usr/bin/env python3
"""Offline graded reliability summary for Kaos vs OpenCode CSV results.

Each row is a graded attempt: solved True/False, seconds, optional calls.
Reports solved/graded with a Wilson 95% interval, repeat-stable task count,
failures, latency and call counts. No model calls are made.
"""
import csv
import math
import statistics
import sys
from collections import defaultdict
from pathlib import Path

from benchmark_contract import require_complete

ROOT = Path(__file__).resolve().parent


def wilson(solved, total):
    if not total:
        return None
    z = 1.959963984540054
    p = solved / total
    denominator = 1 + z * z / total
    center = (p + z * z / (2 * total)) / denominator
    margin = z * math.sqrt((p * (1 - p) + z * z / (4 * total)) / total) / denominator
    return max(0.0, center - margin), min(1.0, center + margin)


def report(path, build=None, allow_incomplete=False):
    rows = list(csv.DictReader(path.open()))
    if build is not None:
        rows = [row for row in rows if row.get("build") == build]
    require_complete(rows, allow_incomplete, source=path.name)
    print(f"== {path.name}" + (f" [{build}]" if build else "") + " ==")
    print(f"graded rows: {len(rows)}")
    agents = sorted({row["agent"] for row in rows})
    tasks = sorted({row["task"] for row in rows})
    repeats = sorted({row["repeat"] for row in rows})
    print(f"tasks: {len(tasks)}  repeats: {','.join(repeats)}")
    summary = {}
    for agent in agents:
        mine = [row for row in rows if row["agent"] == agent]
        graded = [row for row in mine if row.get("status") == "graded"]
        solved_rows = [row for row in graded if row["solved"] == "True"]
        n, s = len(graded), len(solved_rows)
        lo, hi = wilson(s, n)
        seconds = [float(row["seconds"]) for row in graded]
        calls = [int(row["calls"]) for row in graded if row.get("calls")]
        # A task is repeat-stable when every recorded repeat solved it.
        by_task = defaultdict(list)
        for row in graded:
            by_task[row["task"]].append(row["solved"] == "True")
        stable = sum(all(values) for values in by_task.values())
        failures = [
            f"{row['task']}#r{row['repeat']}"
            for row in graded
            if row["solved"] != "True"
        ]
        summary[agent] = (s, n, lo, hi, stable)
        calls_text = (
            f"{min(calls)}/{statistics.mean(calls):.2f}/{max(calls)} (min/mean/max, total {sum(calls)})"
            if calls
            else "not recorded"
        )
        print(
            f"{agent:8} solved {s}/{n} ({100*s/n:.1f}%, Wilson95 {100*lo:.1f}–{100*hi:.1f}%)  "
            f"repeat-stable {stable}/{len(by_task)} tasks  "
            f"mean_s {statistics.mean(seconds):.2f} total_s {sum(seconds):.2f}  "
            f"calls {calls_text}"
        )
        if failures:
            print(f"         failures: {', '.join(failures)}")
    if "kaos" in summary and "opencode" in summary:
        k_s, k_n, *_ = summary["kaos"]
        o_s, o_n, *_ = summary["opencode"]
        print(f"kaos_vs_opencode solved delta: {k_s}/{k_n} vs {o_s}/{o_n} "
              f"(Kaos {k_s - o_s:+d} solved)")
    print()


args = sys.argv[1:]
allow = "--allow-incomplete" in args
args = [a for a in args if a != "--allow-incomplete"]
for spec in args or ["agent-runtime-15d00e5.csv", "set2-results.csv:comparison"]:
    if ":" in spec:
        name, build = spec.split(":", 1)
        report(ROOT / name, build, allow)
    else:
        report(ROOT / spec, None, allow)

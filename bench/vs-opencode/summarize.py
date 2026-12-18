"""Print the recorded Kaos vs OpenCode comparison from the CSV logs offline."""
import csv
import statistics
import sys
from collections import defaultdict
from pathlib import Path

from benchmark_contract import require_complete

ROOT = Path(__file__).resolve().parent


def load(name):
    with (ROOT / name).open() as f:
        return list(csv.DictReader(f))


def summarize(name, rows, allow_incomplete=False):
    require_complete(rows, allow_incomplete, source=name)
    print(f"== {name} ==")
    by_agent = defaultdict(list)
    pairs = defaultdict(dict)
    for row in rows:
        agent = row["agent"]
        seconds = float(row["seconds"])
        solved = row["solved"] == "True"
        calls = int(row["calls"]) if row.get("calls") else None
        by_agent[agent].append((solved, seconds, calls))
        pairs[(row["task"], row["repeat"])][agent] = (solved, seconds, calls)
    print(f"paired tasks: {len(pairs)}")
    for agent in sorted(by_agent):
        rs = by_agent[agent]
        solved = sum(x[0] for x in rs)
        secs = [x[1] for x in rs]
        calls = [x[2] for x in rs if x[2] is not None]
        calls_text = f"mean {statistics.mean(calls):.2f} total {sum(calls)}" if calls else "not recorded"
        print(f"{agent:8} solved {solved}/{len(rs)} ({100*solved/len(rs):.1f}%)  "
              f"mean_s {statistics.mean(secs):.2f}  total_s {sum(secs):.2f}  calls {calls_text}")
    if all(set(v) >= {"kaos", "opencode"} for v in pairs.values()):
        kaos_total = sum(v["kaos"][1] for v in pairs.values())
        open_total = sum(v["opencode"][1] for v in pairs.values())
        faster = sum(v["kaos"][1] < v["opencode"][1] for v in pairs.values())
        print(f"kaos_total_s {kaos_total:.2f}  opencode_total_s {open_total:.2f}  "
              f"speedup {open_total/kaos_total:.2f}x  kaos faster {faster}/{len(pairs)} pairs")
        kaos_calls = [v["kaos"][2] for v in pairs.values() if v["kaos"][2] is not None]
        open_calls = [v["opencode"][2] for v in pairs.values() if v["opencode"][2] is not None]
        if kaos_calls:
            print(f"kaos_calls min {min(kaos_calls)} mean {statistics.mean(kaos_calls):.2f} max {max(kaos_calls)}")
        if open_calls:
            print(f"opencode_calls min {min(open_calls)} mean {statistics.mean(open_calls):.2f} max {max(open_calls)}")
        else:
            print("opencode_calls: not recorded (token comparison unavailable from these logs)")


args = sys.argv[1:]
allow = "--allow-incomplete" in args
args = [a for a in args if a != "--allow-incomplete"]
for name in args or ["agent-runtime-15d00e5.csv"]:
    summarize(name, load(name), allow)

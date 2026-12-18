"""Compare paired long-agent replays, including an ideal prefix-cache estimate."""
import json
import sys
from pathlib import Path
from collections import defaultdict

import tiktoken


def measure(rows, encoding):
    assert [r["step"] for r in rows] == list(range(48))
    previous = []
    total = fresh = resets = 0
    for row in rows:
        request = row["request"]
        # Stable tool definitions precede the messages in the cached prefix.
        text = json.dumps({"tools": request["tools"], "messages": request["messages"]},
                          separators=(",", ":"), ensure_ascii=False)
        tokens = encoding.encode_ordinary(text)
        shared = next((i for i, (a, b) in enumerate(zip(previous, tokens)) if a != b),
                      min(len(previous), len(tokens)))
        resets += shared + 8 < len(previous)
        fresh += len(tokens) - shared
        total += len(tokens)
        previous = tokens
    return dict(tokens=total, fresh=fresh, prefix_rewrites=resets,
                weighted_at_10_percent=round(fresh + (total - fresh) * .1))


def main():
    arms = defaultdict(list)
    for line in Path(sys.argv[1]).read_text().splitlines():
        if line.startswith("LONG "):
            row = json.loads(line[5:])
            arms[row["arm"]].append(row)
    assert set(arms) == {"control", "fold"}
    for left, right in zip(arms["control"], arms["fold"]):
        a, b = left["request"], right["request"]
        assert a["tools"] == b["tools"]
        assert a["messages"][:2] == b["messages"][:2]
        assert a["messages"][-2:] == b["messages"][-2:]
    encoding = tiktoken.get_encoding("o200k_base")
    for arm, rows in arms.items():
        print(arm, measure(rows, encoding))


if __name__ == "__main__":
    main()

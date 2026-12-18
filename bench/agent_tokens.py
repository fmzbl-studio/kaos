"""Count compact JSON tokens from the offline conductor replay. Requires tiktoken."""

import argparse
import json
from pathlib import Path

import tiktoken


def requests(path):
    frames = [
        json.loads(line.removeprefix("REPLAY "))
        for line in path.read_text().splitlines()
        if line.startswith("REPLAY ")
    ]
    if len(frames) != 6:
        raise ValueError(f"{path} has {len(frames)} requests, expected six")
    for previous, current in zip(frames, frames[1:]):
        prefix = previous["messages"]
        if current["messages"][:len(prefix)] != prefix or current["tools"] != previous["tools"]:
            raise ValueError(f"{path} rewrote a cached prefix")
    return frames


def contract(item):
    """Remove descriptions only. Preserve all tool names and parameter constraints."""
    if isinstance(item, dict):
        return {k: contract(v) for k, v in item.items() if k != "description"}
    if isinstance(item, list):
        return [contract(x) for x in item]
    return item


def actions(frame):
    return [m for m in frame["messages"] if m["role"] in ("user", "assistant")]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", type=Path, nargs="+")
    parser.add_argument("--encoding", default="o200k_base")
    args = parser.parse_args()
    enc = tiktoken.get_encoding(args.encoding)

    def size(value):
        text = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        return len(enc.encode_ordinary(text))

    reference = None
    for path in args.logs:
        frames = requests(path)
        identity = contract(frames[0]["tools"]), list(map(actions, frames))
        if reference is not None and reference != identity:
            raise ValueError(f"{path} changed the tool contract, instructions or actions")
        reference = identity
        counts = list(map(size, frames))
        print(json.dumps({
            "log": str(path), "encoding": args.encoding, "requests": counts,
            "total": sum(counts), "tool_schema": size(frames[0]["tools"]),
            "system_message": size(frames[0]["messages"][0]),
        }))


if __name__ == "__main__":
    main()

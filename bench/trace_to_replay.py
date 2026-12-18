#!/usr/bin/env python3
"""Convert recorded Multiverse worker .trace streams into REPLAY and LONG logs.

The .trace files are plain recorded tool/worker text, not provider request JSON.
This converter derives deterministic request frames from their real contents:
  REPLAY: six prefix-consistent frames (system+tools stable; each adds one
          assistant tool call and the next recorded observation chunk).
  LONG:   48 steps per arm; control keeps all observations, fold truncates the
          middle observations while keeping head/tail 2 messages and tools.
Tools and the system message come from --schema-log (a REPLAY log produced by the
native conductor) so the baseline measures the current prompt contract.
"""
import argparse
import json
from pathlib import Path

import tiktoken

ENC = tiktoken.get_encoding("o200k_base")


def compact(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def tokens(value):
    return len(ENC.encode_ordinary(compact(value)))


def chunks(text, count):
    lines = text.splitlines()
    if not lines:
        return [""] * count
    out = []
    size = max(1, len(lines) // count)
    for i in range(count):
        start = i * size if i < count - 1 else len(lines)
        end = (i + 1) * size if i < count - 1 else len(lines)
        out.append("\n".join(lines[start:end]) or lines[min(i, len(lines) - 1)])
    return out


def read_schema(path):
    if path and Path(path).exists():
        for line in Path(path).read_text().splitlines():
            if line.startswith("REPLAY "):
                frame = json.loads(line[7:])
                return frame.get("tools", []), frame["messages"][0]
    return [], {"role": "system", "content": "Work in the project with the provided tools."}


def build_frames(traces, tools, system):
    joined = "\n\n".join(traces)
    parts = chunks(joined, 5)
    messages = [system, {"role": "user", "content": "Inspect the recorded Multiverse worker traces."}]
    frames = [{"messages": json.loads(json.dumps(messages)), "tools": tools}]
    for i, part in enumerate(parts):
        messages = messages + [
            {
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": f"trace-{i}",
                    "type": "function",
                    "function": {
                        "name": "bash",
                        "arguments": json.dumps({"cmd": f"inspect trace chunk {i}", "why": "Read recorded worker evidence."}),
                    },
                }],
            },
            {"role": "tool", "tool_call_id": f"trace-{i}", "content": part},
        ]
        frames.append({"messages": json.loads(json.dumps(messages)), "tools": tools})
    return frames


def build_long(frames):
    # Expand six recorded chunks into 48 steps, paired control/fold.
    base_messages = frames[0]["messages"][:2]
    tools = frames[0]["tools"]
    body = "\n\n".join(
        m["content"] for frame in frames for m in frame["messages"] if m.get("role") == "tool"
    )
    parts = chunks(body, 48)
    rows = []
    for arm in ("control", "fold"):
        messages = list(base_messages)
        for step, part in enumerate(parts):
            messages = messages + [
                {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": f"long-{step}",
                        "type": "function",
                        "function": {
                            "name": "bash",
                            "arguments": json.dumps({"cmd": f"inspect recorded step {step}", "why": "Read recorded worker evidence."}),
                        },
                    }],
                },
                {"role": "tool", "tool_call_id": f"long-{step}", "content": part},
            ]
            shown = list(messages)
            if arm == "fold" and len(shown) > 4:
                # Keep head 2 and tail 2 messages verbatim; middle old
                # observations become compact recall-key markers.
                head = shown[:2]
                tail = shown[-2:]
                middle = shown[2:-2]
                folded = []
                for idx, msg in enumerate(middle):
                    if msg.get("role") == "tool":
                        folded.append({
                            "role": "tool",
                            "tool_call_id": msg.get("tool_call_id", f"m-{idx}"),
                            "content": f"[Partial · recall query=evidence:E{idx + 3}]\\n{msg.get('content','')[:220]}",
                        })
                    else:
                        folded.append(msg)
                shown = head + folded + tail
            rows.append({"arm": arm, "step": step, "request": {"messages": shown, "tools": tools}})
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("traces", nargs="*", type=Path)
    p.add_argument("--schema-log", type=Path)
    p.add_argument("--replay-out", type=Path)
    p.add_argument("--long-out", type=Path)
    args = p.parse_args()
    paths = args.traces or sorted(Path("/home/facu/.kaos/sessions/god/6e29a6b0b45b24e8/headless").glob("*.trace"))
    traces = [path.read_text(errors="replace") for path in paths if path.is_file() and path.read_text(errors="replace").strip()]
    if not traces:
        raise SystemExit("no non-empty trace files found")
    tools, system = read_schema(args.schema_log)
    frames = build_frames(traces, tools, system)
    counts = [tokens(frame) for frame in frames]
    print(json.dumps({
        "traces": [str(path) for path in paths],
        "frames": counts,
        "total": sum(counts),
        "tool_schema": tokens(tools),
        "system_message": tokens(system),
    }, indent=2))
    if args.replay_out:
        args.replay_out.write_text("\n".join("REPLAY " + compact(f) for f in frames) + "\n")
    if args.long_out:
        rows = build_long(frames)
        args.long_out.write_text("\n".join("LONG " + compact(r) for r in rows) + "\n")


if __name__ == "__main__":
    main()

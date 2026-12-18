#!/usr/bin/env python3
"""Read-only Linux CPU/I/O sampler and optional short syscall trace of Kaos.

Run outside a PID sandbox: python3 tests/visual_freeze_probe.py PID --output DIR
The optional --strace PATH briefly attaches/detaches without restarting the app.
Artifacts may contain local paths; keep them in ignored target/, not in commits.
"""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import time


def sample(pid):
    root = Path('/proc') / str(pid)
    threads = {}
    for thread in (root / 'task').iterdir():
        try:
            stat = (thread / 'stat').read_text().rsplit(')', 1)[1].split()
            threads[thread.name] = {'ticks': int(stat[11]) + int(stat[12]),
                                    'name': (thread / 'comm').read_text().strip()}
        except FileNotFoundError:
            pass
    io = {key: int(value) for key, value in
          (line.split(':') for line in (root / 'io').read_text().splitlines())}
    status = (root / 'status').read_text()
    rss = int(re.search(r'VmRSS:\s+(\d+)', status)[1])
    return {'threads': threads, 'io': io, 'rss_kib': rss}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('pid', type=int)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--seconds', type=float, default=10)
    parser.add_argument('--strace', type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    before = sample(args.pid)
    start = time.monotonic()
    time.sleep(args.seconds)
    after = sample(args.pid)
    elapsed = time.monotonic() - start
    rows = []
    for tid, values in after['threads'].items():
        if tid in before['threads']:
            cpu = 100 * (values['ticks'] - before['threads'][tid]['ticks']) / os.sysconf('SC_CLK_TCK') / elapsed
            rows.append({'tid': int(tid), 'name': values['name'], 'cpu_percent_one_core': round(cpu, 2)})
    result = {'pid': args.pid, 'seconds': elapsed, 'rss_kib': after['rss_kib'],
              'threads': sorted(rows, key=lambda row: -row['cpu_percent_one_core']),
              'io_delta': {key: after['io'][key] - before['io'][key] for key in before['io']}}
    (args.output / 'cpu.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result, indent=2), flush=True)
    if args.strace:
        trace_path = args.output / 'syscalls.log'
        with (args.output / 'strace.log').open('w') as errors:
            trace = subprocess.Popen([str(args.strace), '-qq', '-f', '-yy', '-T', '-s', '0',
                '-e', 'trace=openat,write,writev,rename,getdents64,futex,poll,ppoll,clock_nanosleep',
                '-o', str(trace_path), '-p', str(args.pid)], stderr=errors)
            try:
                time.sleep(3)
            finally:
                if trace.poll() is None:
                    trace.send_signal(signal.SIGINT)
                trace.wait(timeout=10)
        calls = Counter()
        slow = []
        for line in trace_path.read_text().splitlines():
            if not line.startswith(str(args.pid) + ' '):
                continue
            call = re.search(r'\b(\w+)\(', line)
            if call:
                calls[call[1]] += 1
            duration = re.search(r'<([\d.]+)>$', line)
            if duration and float(duration[1]) >= .01:
                slow.append(line)
        (args.output / 'ui-syscalls.json').write_text(json.dumps({'calls': calls, 'over_10ms': slow}, indent=2) + '\n')
        print('UI syscall counts:', dict(calls), 'calls over 10ms:', len(slow), flush=True)
        os.kill(args.pid, 0)  # verify the app survived detachment


if __name__ == '__main__':
    main()

#!/usr/bin/env python3
"""Measure Multiverse idle CPU in a real, isolated native window on Linux.

Synthetic working statuses exercise live indicators without starting agents.
CPU is measured from /proc deltas: 100% means one logical core. The sample
contains no injected input; API response latency is measured afterwards.
"""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time

from visual_freeze_native import eventually, request, stop_fixture_daemons


def ticks(pid):
    fields = Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()
    return int(fields[11]) + int(fields[12])


def thread_ticks(pid):
    result = {}
    for path in Path(f'/proc/{pid}/task').iterdir():
        try:
            fields = (path / 'stat').read_text().rsplit(')', 1)[1].split()
            result[path.name] = ((path / 'comm').read_text().strip(), int(fields[11]) + int(fields[12]))
        except FileNotFoundError:
            pass
    return result


def audit(binary, display, output, mode, seconds, animate):
    with tempfile.TemporaryDirectory(prefix='kaos-cpu-native-') as temporary:
        root = Path(temporary)
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(('KAOS_', 'OPENAI_', 'ANTHROPIC_', 'OPENROUTER_', 'WAYLAND_'))}
        env.update({
            'DISPLAY': display, 'XDG_CONFIG_HOME': str(root / 'config'),
            'XDG_DATA_HOME': str(root / 'data'), 'XDG_CACHE_HOME': str(root / 'cache'),
            'KAOS_HOME': str(root / '.kaos'), 'KAOS_PLEROMA': str(root / 'pleroma'),
            'KAOS_SESSION_DIR': str(root / 'sessions'), 'KAOS_PROCESSES_DIR': str(root / 'processes'),
            'KAOS_DIAGNOSTICS_DIR': str(output / (mode + '-diagnostics')),
            'KAOS_MODEL': 'sim', 'KAOS_AUTO': '0', 'KAOS_CHAOS': '0',
            'KAOS_COLLECTION_FETCH': '0', 'KAOS_THINK': 'off',
            'LIBGL_ALWAYS_SOFTWARE': '1', 'GALLIUM_DRIVER': 'llvmpipe', 'LP_NUM_THREADS': '2',
        })
        store = root / 'pleroma/.pleroma/state/god'
        for g in range(12):
            god = store / f'{g + 1:04x}'
            god.mkdir(parents=True)
            agents = [{'id': a, 'name': f'Worker {g + 1}/{a}',
                       'role': 'worker' if a else 'manager', 'manager': 0 if a else None,
                       'status': 'running' if a % 4 == 0 else 'idle', 'queue': [], 'model': 'sim'}
                      for a in range(40)]
            (god / 'workspace.json').write_text(json.dumps({
                'version': 1, 'cwd': str(root), 'auto': False, 'dispatch_enabled': False,
                'agents': agents, 'network': {'links': []}, 'programs': []}))
        universe = store / '.universe'
        universe.mkdir()
        (universe / 'cosmos.json').write_text(json.dumps({
            'face': 'workspace', 'tree': mode, 'layers': {'animate': animate},
            'autoAccept': False, 'backgroundCast': False}))
        with (output / (mode + '.log')).open('w') as log:
            app = subprocess.Popen([str(binary), 'visual'], cwd=root, env=env,
                                   stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                directory = root / 'processes/app' / str(app.pid)
                eventually(lambda: (directory / 'state.json').exists(), 30)
                with (directory / 'inbox.jsonl').open('a') as stream:
                    stream.write(json.dumps({'id': 'open-map', 'do': 'multiverse'}) + '\n')
                eventually(lambda: 'open-map' in (directory / 'done.jsonl').read_text()
                           if (directory / 'done.jsonl').exists() else False, 15)
                time.sleep(4)  # Finish opening animations, compilation and the first catalogue read.
                assert all((store / f'{g + 1:04x}' / 'cosmos-snapshot.json').exists() for g in range(12)), \
                    'the window must actually read the synthetic households'
                threads_before = thread_ticks(app.pid)
                before = ticks(app.pid)
                started = time.monotonic()
                time.sleep(seconds)
                factor = 100 / os.sysconf('SC_CLK_TCK') / (time.monotonic() - started)
                cpu = (ticks(app.pid) - before) * factor
                threads = [{'name': name, 'cpu_percent_one_core': round((count - threads_before[tid][1]) * factor, 2)}
                           for tid, (name, count) in thread_ticks(app.pid).items() if tid in threads_before]
                latency = request(directory, timeout=3)
                window = subprocess.check_output(
                    ['xdotool', 'search', '--onlyvisible', '--pid', str(app.pid)], env=env, text=True).splitlines()[0]
                subprocess.run(['import', '-window', window, str(output / (mode + '.png'))],
                               env=env, check=True, timeout=15)
                result = {'mode': mode, 'animate': animate, 'agents': 480, 'working_statuses': 120,
                          'sample_seconds': seconds, 'cpu_percent_one_core': round(cpu, 2),
                          'api_ms': latency, 'provider_calls': 0,
                          'threads': sorted(threads, key=lambda t: t['cpu_percent_one_core'], reverse=True)[:5]}
                print(json.dumps(result), flush=True)
                assert latency is not None, 'window stopped answering'
                return result
            finally:
                if app.poll() is None:
                    os.killpg(app.pid, signal.SIGTERM)
                    try:
                        app.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        os.killpg(app.pid, signal.SIGKILL)
                        app.wait(timeout=3)
                stop_fixture_daemons(root)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('binary', 'xvfb', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--modes', nargs='+', default=['branches', 'hologram', 'pleroma', 'map'])
    parser.add_argument('--seconds', type=float, default=8)
    parser.add_argument('--animate', action='store_true')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with (output / 'xvfb.log').open('w') as log:
        server = subprocess.Popen([str(args.xvfb.resolve()), '-displayfd', '1', '-screen', '0',
                                   '1400x920x24', '-nolisten', 'tcp'],
                                  stdout=subprocess.PIPE, stderr=log, text=True)
        try:
            display = ':' + server.stdout.readline().strip()
            results = [audit(args.binary.resolve(), display, output, mode, args.seconds, args.animate)
                       for mode in args.modes]
            (output / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
        finally:
            server.terminate()
            server.wait(timeout=3)


if __name__ == '__main__':
    main()

#!/usr/bin/env python3
"""Exercise saves from a hidden 50 MB God workspace in a real Multiverse window.

Uses synthetic history, a private Xvfb display and isolated stores. No model
turns are started. Compare an old executable with the candidate and measure
both actual write traffic and the time to answer eight consecutive commands.
"""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time
import uuid

from visual_freeze_native import eventually, stop_fixture_daemons


def commands(directory, requests, timeout=90):
    identifiers = [uuid.uuid4().hex for _ in requests]
    with (directory / 'inbox.jsonl').open('a') as stream:
        for identifier, request in zip(identifiers, requests):
            stream.write(json.dumps(dict(request, id=identifier)) + '\n')
    start = time.monotonic()
    while time.monotonic() - start < timeout:
        try:
            # The app appends replies; only newline-terminated records are complete.
            replies = {reply['id']: reply for line in (directory / 'done.jsonl').read_text().split('\n')[:-1]
                       if (reply := json.loads(line)).get('id') in identifiers}
            if len(replies) == len(identifiers):
                assert all(reply['ok'] for reply in replies.values()), replies
                return (time.monotonic() - start) * 1000
        except FileNotFoundError:
            pass
        time.sleep(.01)
    raise TimeoutError('Window did not finish commands')


def write_bytes(pid):
    return int(dict(line.split(': ') for line in Path(f'/proc/{pid}/io').read_text().splitlines())['wchar'])


def run_case(binary, label, display, output):
    with tempfile.TemporaryDirectory(prefix='kaos-multiverse-history-') as temporary:
        root = Path(temporary)
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(('KAOS_', 'OPENAI_', 'ANTHROPIC_', 'OPENROUTER_', 'WAYLAND_'))}
        env.update({
            'DISPLAY': display, 'XDG_CONFIG_HOME': str(root / 'config'),
            'XDG_DATA_HOME': str(root / 'data'), 'XDG_CACHE_HOME': str(root / 'cache'),
            'KAOS_HOME': str(root / '.kaos'), 'KAOS_PLEROMA': str(root / 'pleroma'),
            'KAOS_SESSION_DIR': str(root / 'sessions'), 'KAOS_PROCESSES_DIR': str(root / 'processes'),
            'KAOS_DIAGNOSTICS_DIR': str(output / (label + '-diagnostics')),
            'KAOS_MODEL': 'sim', 'KAOS_AUTO': '0', 'KAOS_CHAOS': '0',
            'KAOS_COLLECTION_FETCH': '0', 'KAOS_THINK': 'off',
            'LIBGL_ALWAYS_SOFTWARE': '1', 'GALLIUM_DRIVER': 'llvmpipe', 'LP_NUM_THREADS': '2',
        })
        god = root / 'sessions/god/abcd'
        god.mkdir(parents=True)
        session = f'id: synthetic\nmodel: sim\ncwd: {root}\ncreated: 0\nupdated: 0\n\n'
        state = {'version': 1, 'cwd': str(root), 'auto': False, 'dispatch_enabled': False,
                 'agents': [{'id': 0, 'name': 'God', 'role': 'manager', 'manager': None,
                             'status': 'idle', 'session': session, 'queue': []}],
                 'controls': [{'at': n, 'request': {'op': 'context.read'},
                               'response': {'ok': True, 'result': 'retained evidence ' * 700}}
                              for n in range(4096)]}
        (god / 'workspace.json').write_text(json.dumps(state))
        original_size = (god / 'workspace.json').stat().st_size
        with (output / (label + '.log')).open('w') as log:
            app = subprocess.Popen([str(binary), 'visual'], cwd=root, env=env,
                                   stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                directory = root / 'processes/app' / str(app.pid)
                eventually(lambda: (directory / 'state.json').exists(), 30)
                commands(directory, [{'do': 'open', 'place': 'god'}])

                def opened():
                    state = json.loads((directory / 'state.json').read_text())
                    return any(tab.get('kind') == 'god' for tab in state.get('tabs', []))

                eventually(opened, 90)
                commands(directory, [{'do': 'open', 'place': 'multiverse'}])
                time.sleep(1)
                before = write_bytes(app.pid)
                elapsed = commands(directory, [{'do': 'call', 'operation': {
                    'op': 'agent.model', 'workspace': 'abcd', 'agent': 0, 'model': 'sim'}} for _ in range(8)])
                traffic = write_bytes(app.pid) - before
                heartbeat = commands(directory, [{'do': 'api'}], timeout=3)
                saved = json.loads((god / 'workspace.json').read_text())
                if saved['version'] == 2:
                    assert saved['history']['controls']['entries'] == 4096
                    log_path = god / 'history' / f"controls-{saved['history']['controls']['generation']}.jsonl"
                    records = [json.loads(line) for line in log_path.read_text().splitlines()]
                    assert records == state['controls'], 'Migration changed archived receipts'
                result = {'case': label, 'original_bytes': original_size,
                          'workspace_bytes': (god / 'workspace.json').stat().st_size,
                          'eight_saves_ms': round(elapsed, 2), 'written_bytes': traffic,
                          'heartbeat_ms': round(heartbeat, 2), 'workspace_version': saved['version']}
                print(json.dumps(result), flush=True)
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
    for flag in ('baseline', 'candidate', 'xvfb', 'output'):
        parser.add_argument('--' + flag, type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with (output / 'xvfb.log').open('w') as log:
        server = subprocess.Popen([str(args.xvfb.resolve()), '-displayfd', '1', '-screen', '0',
                                   '1280x900x24', '-nolisten', 'tcp'],
                                  stdout=subprocess.PIPE, stderr=log, text=True)
        try:
            display = ':' + server.stdout.readline().strip()
            results = [run_case(args.baseline.resolve(), 'baseline', display, output),
                       run_case(args.candidate.resolve(), 'candidate', display, output)]
            (output / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
            assert results[1]['written_bytes'] < results[0]['written_bytes'] / 10, results
            assert results[1]['eight_saves_ms'] < 2000, results
            assert results[1]['workspace_version'] == 2, results
        finally:
            server.terminate()
            server.wait(timeout=3)


if __name__ == '__main__':
    main()

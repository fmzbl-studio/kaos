#!/usr/bin/env python3
"""Prove that blocked colour-history I/O cannot freeze a real native window.

Uses a private Xvfb display and disposable Kaos state. The baseline is expected
to stop answering after input; the candidate must continue answering. A FIFO
in the isolated config deliberately blocks the cosmetic writer, then is read
to release it. No live Kaos process or user history is manipulated.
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


def eventually(probe, seconds=10):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = probe()
        if value:
            return value
        time.sleep(.02)
    raise TimeoutError('Native window did not become ready')


def request(directory, timeout=2):
    identifier = uuid.uuid4().hex
    with (directory / 'inbox.jsonl').open('a') as file:
        file.write(json.dumps({'do': 'api', 'id': identifier}) + '\n')
    start = time.monotonic()
    while time.monotonic() - start < timeout:
        try:
            replies = (directory / 'done.jsonl').read_text()
            if identifier in replies:
                return round((time.monotonic() - start) * 1000, 3)
        except FileNotFoundError:
            pass
        time.sleep(.01)
    return None


def stop_fixture_daemons(root):
    # Sequencers deliberately detach from the window's process group. Match
    # only this fixture's unique state root, and hold a pidfd against PID reuse.
    marker = b'KAOS_PLEROMA=' + os.fsencode(root / 'pleroma')
    for process in Path('/proc').iterdir():
        if not process.name.isdecimal():
            continue
        descriptor = None
        try:
            descriptor = os.pidfd_open(int(process.name))
            if marker in (process / 'environ').read_bytes().split(b'\0'):
                signal.pidfd_send_signal(descriptor, signal.SIGTERM)
        except (ProcessLookupError, FileNotFoundError, PermissionError):
            pass
        finally:
            if descriptor is not None:
                os.close(descriptor)


def run_case(binary, label, display, output, test_fallback=False):
    with tempfile.TemporaryDirectory(prefix='kaos-native-freeze-') as temporary:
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
        if test_fallback:
            # The automatic backend must prefer the working X display when
            # both environment variables exist, without contacting this socket.
            env['WAYLAND_DISPLAY'] = 'kaos-test-unavailable-wayland'
        for leaf in ('pleroma', 'sessions', 'processes', 'config/kaos'):
            (root / leaf).mkdir(parents=True)
        colour = root / 'config/kaos/visual-chroma'
        colour.write_text('0\n')
        reader = None
        with (output / (label + '.log')).open('w') as log:
            app = subprocess.Popen([str(binary), 'visual'], cwd=root, env=env,
                                   stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                directory = root / 'processes/app' / str(app.pid)
                eventually(lambda: (directory / 'state.json').exists() if app.poll() is None else False, 20)
                def window():
                    found = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(app.pid)],
                        env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
                    return found.stdout.splitlines()[0] if found.returncode == 0 and found.stdout else None
                window_id = eventually(window)
                initial = request(directory)
                assert initial is not None, 'App does not answer before the injected stall'
                # Xvfb has no window manager. Focus explicitly and use XTEST
                # events; XSendEvent (--window on key) may be ignored by winit.
                subprocess.run(['xdotool', 'windowfocus', '--sync', window_id], env=env, check=True)
                # This file belongs only to the disposable fixture.
                blocked_file = colour.with_suffix(f'.{app.pid}-0.tmp') if test_fallback else colour
                if blocked_file.exists():
                    blocked_file.unlink()
                os.mkfifo(blocked_file)
                subprocess.run(['xdotool', 'key', '--repeat', '60', '--delay', '8', 'a'],
                               env=env, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                def blocked_thread():
                    for thread in (Path('/proc') / str(app.pid) / 'task').iterdir():
                        try:
                            waiting = (thread / 'wchan').read_text().strip()
                            if waiting == 'wait_for_partner':
                                return {'tid': int(thread.name), 'name': (thread / 'comm').read_text().strip(), 'wait': waiting}
                        except FileNotFoundError:
                            pass
                    return None
                try:
                    blocked = eventually(blocked_thread, 4)
                except TimeoutError:
                    waits = {thread.name: (thread / 'wchan').read_text().strip()
                             for thread in (Path('/proc') / str(app.pid) / 'task').iterdir()}
                    (output / (label + '-waits.json')).write_text(json.dumps(waits, indent=2))
                    raise
                while_blocked = request(directory)
                # Opening the read end releases a writer blocked in open().
                reader = os.open(blocked_file, os.O_RDONLY | os.O_NONBLOCK)
                time.sleep(.1)
                try:
                    counter = os.read(reader, 8192).decode().strip()
                except BlockingIOError:
                    counter = ''
                after = request(directory)
                result = {'case': label, 'initial_api_ms': initial, 'blocked_writer_api_ms': while_blocked,
                          'after_release_api_ms': after, 'fifo_value': counter, 'both_backends_advertised': test_fallback}
                result['blocked_thread'] = blocked
                assert app.poll() is None, 'App exited during the test'
                if test_fallback:
                    assert blocked['tid'] != app.pid and blocked['name'].startswith('visual-colour'), blocked
                else:
                    assert blocked['tid'] == app.pid, 'Baseline must block the actual window thread'
                return result
            finally:
                if reader is not None:
                    os.close(reader)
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
    parser.add_argument('--baseline', type=Path, required=True)
    parser.add_argument('--candidate', type=Path, required=True)
    parser.add_argument('--xvfb', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with (output / 'xvfb.log').open('w') as log:
        server = subprocess.Popen([str(args.xvfb.resolve()), '-displayfd', '1', '-screen', '0', '1280x900x24', '-nolisten', 'tcp'],
                                  stdout=subprocess.PIPE, stderr=log, text=True)
        try:
            display = ':' + server.stdout.readline().strip()
            results = [run_case(args.baseline.resolve(), 'baseline', display, output),
                       run_case(args.candidate.resolve(), 'candidate', display, output, test_fallback=True)]
            (output / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
            print(json.dumps(results, indent=2), flush=True)
            assert results[0]['blocked_writer_api_ms'] is None, 'Baseline did not reproduce the freeze'
            assert results[1]['blocked_writer_api_ms'] is not None, 'Candidate blocked with the disk writer'
            assert results[1]['after_release_api_ms'] is not None, 'Candidate failed to recover'
        finally:
            server.terminate()
            server.wait(timeout=3)


if __name__ == '__main__':
    main()

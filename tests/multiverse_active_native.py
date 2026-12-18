#!/usr/bin/env python3
"""Check a real window while bots stream tool output and Abraxas answers.

Every process, workspace and model response belongs to this disposable fixture.
Bot processes emit output and use the real request/receipt channel. Abraxas
uses the real worker with a slow scripted model on localhost.
"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from multiverse_history_native import commands, write_bytes
from visual_freeze_native import eventually, stop_fixture_daemons


def request_close(display_name, window):
    """Send the same WM_DELETE_WINDOW request as a window manager's close button."""
    x11 = ctypes.CDLL('libX11.so.6')
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
    x11.XFlush.argtypes = [ctypes.c_void_p]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]

    class Message(ctypes.Structure):
        _fields_ = [('type', ctypes.c_int), ('serial', ctypes.c_ulong), ('send_event', ctypes.c_int),
                    ('display', ctypes.c_void_p), ('window', ctypes.c_ulong), ('message_type', ctypes.c_ulong),
                    ('format', ctypes.c_int), ('data', ctypes.c_long * 5)]

    class Event(ctypes.Union):
        _fields_ = [('message', Message), ('padding', ctypes.c_long * 24)]

    display = x11.XOpenDisplay(display_name.encode())
    assert display
    try:
        event = Event()
        event.message = Message(33, 0, 1, display, window,
                                x11.XInternAtom(display, b'WM_PROTOCOLS', 0), 32,
                                (ctypes.c_long * 5)(x11.XInternAtom(display, b'WM_DELETE_WINDOW', 0), 0, 0, 0, 0))
        assert x11.XSendEvent(display, window, 0, 0, ctypes.byref(event))
        x11.XFlush(display)
    finally:
        x11.XCloseDisplay(display)


def audit(binary, display, output, scale=False):
    with tempfile.TemporaryDirectory(prefix='kaos-active-native-') as temporary:
        root = Path(temporary)
        calls = []
        answering = threading.Event()

        class Model(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                if self.path == '/api/show':
                    response = {'model_info': {'qwen3.context_length': 32768}}
                else:
                    calls.append(body)
                    answering.set()
                    time.sleep(4)
                    response = {'message': {'role': 'assistant', 'content': 'The local audit is running.'},
                                'response': 'The local audit is running.', 'done': True}
                data = json.dumps(response).encode()
                self.send_response(200)
                self.send_header('Content-Type', 'application/json')
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        server = ThreadingHTTPServer(('127.0.0.1', 0), Model)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        wrapper = root / 'fixture-kaos'
        wrapper.write_text('''#!/usr/bin/env python3
import json, os, pathlib, re, sys, time
root = pathlib.Path(os.environ['KAOS_AUDIT_ROOT'])
with (root / 'invocations.jsonl').open('a') as f:
    f.write(json.dumps(sys.argv[1:]) + chr(10))
if sys.argv[1:2] != ['code']:
    os.execv(os.environ['KAOS_AUDIT_EXECUTABLE'], [os.environ['KAOS_AUDIT_EXECUTABLE']] + sys.argv[1:])
prompt = sys.stdin.read()
actor = re.search(r'\\(agent (\\d+)\\)', prompt)[1]
root = pathlib.Path(os.environ['KAOS_AUDIT_ROOT'])
(root / ('started-' + actor)).write_text('running')
directory = pathlib.Path(re.search(r'(?:CONTROL|PEER) REQUEST DIRECTORY: (.+)', prompt)[1])
for n in range(1000):
    print('step      bot ' + actor + ' evidence ' + str(n) + ': ' + 'x' * 4096, flush=True)
    if n % 3 == 0:
        name = 'request-%04d' % n
        temporary = directory / (name + '.tmp')
        temporary.write_text(json.dumps({'op':'context.list','path':'/agents/'}))
        temporary.rename(directory / (name + '.json'))
        receipt = directory.parent / 'receipts' / (name + '.json')
        until = time.monotonic() + 20
        while not receipt.exists() and time.monotonic() < until:
            time.sleep(.01)
        assert receipt.exists(), 'Control receipt stalled'
        assert json.loads(receipt.read_text())['ok']
        (root / ('receipts-' + actor)).write_text(str(n // 3 + 1))
    time.sleep(.08)
print('say      Finished the local audit.', flush=True)
''')
        wrapper.chmod(0o700)
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(('KAOS_', 'OPENAI_', 'ANTHROPIC_', 'OPENROUTER_', 'WAYLAND_'))}
        env.update({
            'DISPLAY': display, 'XDG_CONFIG_HOME': str(root / 'config'),
            'XDG_DATA_HOME': str(root / 'data'), 'XDG_CACHE_HOME': str(root / 'cache'),
            'KAOS_HOME': str(root / '.kaos'), 'KAOS_PLEROMA': str(root / 'pleroma'),
            'KAOS_SESSION_DIR': str(root / 'pleroma/.pleroma/state'), 'KAOS_PROCESSES_DIR': str(root / 'processes'),
            'KAOS_DIAGNOSTICS_DIR': str(output / 'diagnostics'),
            'KAOS_MODEL': f'ollama:active-fixture\\127.0.0.1:{server.server_port}',
            'KAOS_AUTO': '1', 'KAOS_CHAOS': '0', 'KAOS_COLLECTION_FETCH': '0', 'KAOS_THINK': 'off',
            'KAOS_BIN': str(wrapper), 'KAOS_AUDIT_ROOT': str(root), 'KAOS_AUDIT_EXECUTABLE': str(binary),
            'LIBGL_ALWAYS_SOFTWARE': '1', 'GALLIUM_DRIVER': 'llvmpipe', 'LP_NUM_THREADS': '2',
        })
        god = Path(env['KAOS_SESSION_DIR']) / 'god/abcd'
        god.mkdir(parents=True)
        agents = []
        for number in range(173 if scale else 5):
            agents.append({'id': number, 'name': f'Bot {number}', 'role': 'manager' if number == 0 else 'worker',
                           'manager': None if number == 0 else 0, 'status': 'idle', 'model': 'sim',
                           'session': f'id: bot-{number}\nmodel: sim\ncwd: {root}\ncreated: 0\nupdated: 0\n\n',
                           'queue': ['Run the local streaming fixture.'] if 1 <= number <= 4 else []})
        state = {'version': 1, 'cwd': str(root), 'auto': True, 'dispatch_enabled': True, 'agents': agents,
                 'controls': [{'at': n, 'request': {'op': 'context.read'},
                               'response': {'ok': True, 'result': 'retained evidence ' * 700}}
                              for n in range(4096)]}
        if scale:
            state['network'] = {'links': [], 'messages': [
                {'id': n, 'from': 0, 'to': 1 + n % 172, 'body': 'archived peer evidence ' * 200,
                 'at': n, 'reply_to': None, 'delivery': 'delivered', 'turn': 1}
                for n in range(1, 1201)]}
        (god / 'workspace.json').write_text(json.dumps(state))
        with (output / 'window.log').open('w') as log:
            app = subprocess.Popen([str(binary), 'visual'], cwd=root, env=env,
                                   stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
            (output / 'window.pid').write_text(str(app.pid))
            try:
                directory = root / 'processes/app' / str(app.pid)
                eventually(lambda: (directory / 'state.json').exists(), 30)
                commands(directory, [{'do': 'open', 'place': 'god'}])
                eventually(lambda: all((root / f'started-{n}').exists() for n in range(1, 5)), 30)
                commands(directory, [{'do': 'open', 'place': 'multiverse'},
                                     {'do': 'ask', 'message': 'Explain what is running; no commands or rites.'}])
                eventually(answering.is_set, 20)
                # Exercise the visible Multiverse while output and receipts
                # arrive, with the full historical household still open.
                def cpu_seconds(main=False):
                    path = f'/proc/{app.pid}/task/{app.pid}/stat' if main else f'/proc/{app.pid}/stat'
                    fields = Path(path).read_text().rsplit(')', 1)[1].split()
                    return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')
                started = time.monotonic()
                cpu_before = cpu_seconds()
                main_before = cpu_seconds(True)
                visible_latencies = []
                for _ in range(60 if scale else 10):
                    visible_latencies.append(commands(directory, [{'do': 'api'}], timeout=3))
                    time.sleep(.1)
                cpu_percent = 100 * (cpu_seconds() - cpu_before) / (time.monotonic() - started)
                main_percent = 100 * (cpu_seconds(True) - main_before) / (time.monotonic() - started)
                commands(directory, [{'do': 'call', 'operation': {
                    'op': 'multiverse.control', 'action': 'keep_working', 'on': True}}])
                window = int(subprocess.check_output(
                    ['xdotool', 'search', '--onlyvisible', '--pid', str(app.pid)], env=env, text=True).splitlines()[0])
                receipts_before_close = [int((root / f'receipts-{n}').read_text()) for n in range(1, 5)]
                request_close(display, window)
                eventually(lambda: json.loads((directory / 'state.json').read_text()).get('window_hidden'), 5)
                assert app.poll() is None, 'closing stopped the owning runtime'
                eventually(lambda: subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(app.pid)],
                                                  env=env, capture_output=True).returncode != 0, 5)
                before = write_bytes(app.pid)
                latencies = []
                for _ in range(25):
                    latencies.append(commands(directory, [{'do': 'api'}], timeout=3))
                    time.sleep(.08)
                traffic = write_bytes(app.pid) - before
                receipts = [int((root / f'receipts-{n}').read_text()) for n in range(1, 5)]
                assert all(after > before for before, after in zip(receipts_before_close, receipts)), (receipts_before_close, receipts)
                assert min(receipts) >= 3, receipts
                subprocess.run([str(binary), 'visual'], cwd=root, env=env, check=True, timeout=10,
                               stdout=log, stderr=subprocess.STDOUT)
                eventually(lambda: not json.loads((directory / 'state.json').read_text()).get('window_hidden'), 5)
                assert app.poll() is None
                # A completed turn can take just one model call. Prove the
                # reopened window can deliver a distinct follow-up.
                marker = 'reopen-check-731'
                commands(directory, [{'do': 'ask', 'message': f'Confirm {marker} in one sentence.'}])
                eventually(lambda: len(calls) >= 2 and any(marker in json.dumps(call) for call in calls[1:]), 20)
                eventually(lambda: not json.loads((directory / 'state.json').read_text())['abraxas']['active'], 20)
                result = {'household_agents': len(agents), 'visible_cpu_percent': round(cpu_percent, 2), 'ui_thread_cpu_percent': round(main_percent, 2), 'worst_visible_api_ms': round(max(visible_latencies), 2), 'closed_and_reopened_same_runtime': True, 'receipts_before_close': receipts_before_close, 'bots': 4, 'model_calls': len(calls), 'control_receipts_per_bot': receipts,
                          'api_samples': len(latencies), 'worst_api_ms': round(max(latencies), 2),
                          'written_bytes_during_sample': traffic}
                # Ask the same live window for every page, outside the timed sample.
                def call(op, **fields):
                    return json.loads(subprocess.check_output(
                        [str(binary), 'app', 'call', json.dumps(dict(op=op, **fields))],
                        env=dict(env, KAOS_APP_WINDOW=str(app.pid)), cwd=root, timeout=15, text=True))

                def roster_loaded():
                    page = call('multiverse.agents', god='abcd', limit=1)
                    if page.get('ready') and page.get('agents'):
                        return call('multiverse.state')['summary'].get('agents') == len(agents)
                    time.sleep(.15)
                    return False

                eventually(roster_loaded, 20)
                seen = []
                offset = 0
                while offset is not None:
                    page = call('multiverse.agents', god='abcd', offset=offset, limit=32)
                    assert page['ready'] and len(page['agents']) <= 32, page
                    for agent in page['agents']:
                        assert agent['spot'].endswith('/abcd/' + str(agent['agent'])), agent
                        usage = agent['usage']
                        assert usage['total'] == agent['tokens'] == usage['input'] + usage['output']
                        assert usage['input'] == usage['fresh'] + usage['cached']
                        assert usage['calls'] == agent['calls'] and usage['cache_written'] >= 0
                        seen.append(agent['agent'])
                    following = page['next_offset']
                    assert following is None or (following > offset and following <= len(agents))
                    offset = following
                assert sorted(seen) == list(range(len(agents))), seen
                result['roster_agents'] = len(seen)
                if scale:
                    saved = json.loads((god / 'workspace.json').read_text())
                    journal = saved['network']['messages']['journal']
                    path = god / 'history' / f"peers-{journal['generation']}.jsonl"
                    with path.open('rb') as stream:
                        rows = stream.read(journal['bytes']).splitlines()
                    assert len(rows) == journal['entries']
                    assert [json.loads(line) for line in rows] == state['network']['messages']
                    result['peer_archive_bytes'] = journal['bytes']
                    result['workspace_bytes'] = (god / 'workspace.json').stat().st_size
                    assert result['workspace_bytes'] < journal['bytes'] // 4, result
                (output / 'results.json').write_text(json.dumps(result, indent=2) + '\n')
                print(json.dumps(result, indent=2), flush=True)
                assert max(latencies + visible_latencies) < 1000, result
            except Exception:
                for name, path in [('app-state.json', directory / 'state.json'),
                                   ('fixture-invocations.jsonl', root / 'invocations.jsonl')]:
                    if path.exists():
                        (output / name).write_bytes(path.read_bytes())
                saved = json.loads((god / 'workspace.json').read_text())
                (output / 'agents.json').write_text(json.dumps(saved['agents'], indent=2))
                for path in (god / 'traces').glob('*.txt'):
                    (output / path.name).write_text(path.read_text()[-4000:])
                raise
            finally:
                if app.poll() is None:
                    os.killpg(app.pid, signal.SIGTERM)
                    try:
                        app.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        os.killpg(app.pid, signal.SIGKILL)
                        app.wait(timeout=3)
                stop_fixture_daemons(root)
                server.shutdown()
                server.server_close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('binary', 'xvfb', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--scale', action='store_true', help='173 agents, 1200 archived peer messages and 50 MB of receipts')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with (output / 'xvfb.log').open('w') as log:
        server = subprocess.Popen([str(args.xvfb.resolve()), '-displayfd', '1', '-screen', '0',
                                   '1280x900x24', '-nolisten', 'tcp'],
                                  stdout=subprocess.PIPE, stderr=log, text=True)
        try:
            audit(args.binary.resolve(), ':' + server.stdout.readline().strip(), output, args.scale)
        finally:
            server.terminate()
            server.wait(timeout=3)


if __name__ == '__main__':
    main()

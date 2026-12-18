#!/usr/bin/env python3
"""Exercise the real worker, planner, repair and accepted rite delivery offline.

All state is disposable. The only model endpoint is a local scripted HTTP
server; no user workspace, running agent, or provider account is touched.
"""
import argparse
import fcntl
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def audit(binary):
    with tempfile.TemporaryDirectory(prefix='kaos-abraxas-native-') as temporary:
        root = Path(temporary)
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(('KAOS_', 'OPENAI_', 'OPENROUTER_', 'ANTHROPIC_'))}
        env.update(KAOS_SESSION_DIR=str(root / 'sessions'),
                   KAOS_PROCESSES_DIR=str(root / 'processes'),
                   XDG_CONFIG_HOME=str(root / 'config'), KAOS_PLEROMA='home',
                   KAOS_MODEL='sim', KAOS_AUTO='0', KAOS_COLLECTION_FETCH='0')

        def cli(*args, text=None):
            result = subprocess.run([str(binary), *args], cwd=root, env=env,
                                    input=text, text=True, capture_output=True, timeout=25)
            assert result.returncode == 0, (args, result.stdout, result.stderr)
            return result

        cli('universe', 'gods', '--root', 'home')
        store = root / 'sessions/god'
        registry = store / '.universe'
        for identifier in ('a1b2', 'b2c3', 'c3d4'):
            god = store / identifier
            god.mkdir(parents=True)
            (god / 'meta.json').write_text(json.dumps({'name': f'Audit {identifier}'}))
            (god / 'workspace.json').write_text(json.dumps({
                'version': 1, 'cwd': str(root), 'dispatch_enabled': False,
                'agents': [{'id': 0, 'name': 'Manager', 'role': 'manager', 'manager': None,
                            'model': 'sim', 'status': 'paused', 'paused': True,
                            'held': True, 'task': '', 'queue': []}]}))

        answers, prompts = [], []

        class Model(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                if self.path == '/api/show':
                    reply = {'model_info': {'qwen3.context_length': 32768}}
                else:
                    prompts.append(body)
                    answer = answers.pop(0) if answers else 'Fixture response tape exhausted.'
                    reply = {'message': {'role': 'assistant', 'content': answer},
                             'response': answer, 'done': True}
                data = json.dumps(reply).encode()
                self.send_response(200)
                self.send_header('Content-Type', 'application/json')
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        server = ThreadingHTTPServer(('127.0.0.1', 0), Model)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            outcomes = []
            for identifier, locked in [('a1b2', False), ('b2c3', True)]:
                god = store / identifier
                before = (god / 'workspace.json').read_bytes()
                calls_before = len(prompts)
                source = (f'((command "{identifier}/0" "Verify the recovery fixture") '
                          f'(raise "{identifier}/0"))')
                # The first case proves that a refused draft is repaired and
                # that only the verified replacement reaches the result file.
                if not locked:
                    # One refusal is enough: repeating an identical rejected
                    # mystery is detected as a loop before another repair call.
                    answers.append('Proposal.\n```rebis\n(unknown-rite "refused")\n```')
                if locked:
                    answers.append(f'Proposed recovery, still awaiting acceptance.\n```rebis\n{source}\n```')
                else:
                    answers.append(f'Resume the requested work.\n```rebis\n{source}\n```')
                result_path = root / f'{identifier}.result'
                payload = dict(request='do the rite', registry=str(registry), universe='origin',
                               model=f'ollama:audit-fixture\\127.0.0.1:{server.server_port}',
                               cwd=str(root), executable=str(binary), session_dir=str(root / 'sessions'),
                               inbox=str(root / f'{identifier}.inbox'), result=str(result_path), visual=True)
                with (god / 'workspace.lock').open('a+') as lock:
                    if locked:
                        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    worker = cli('abraxas', '--worker', text=json.dumps(payload))
                    result = json.loads(result_path.read_text())
                    assert 'error' not in result, result
                    assert len(result['casting']['rites']) == 2, result
                    assert len(result['retries']) == (0 if locked else 1), result
                    assert (god / 'workspace.json').read_bytes() == before, 'planning applied a rite'
                    assert 'Reading the request and the state of Origin.' in worker.stdout
                    assert 'model    generating turn 1' in worker.stdout
                    assert len(prompts) - calls_before == (1 if locked else 2)
                    if not locked:
                        assert 'REFUSED BECAUSE' in json.dumps(prompts[calls_before + 1])
                    if locked:
                        assert result['speech'] == 'Proposed recovery, still awaiting acceptance.'
                    cli('universe', 'cast', '-', '--yes', '--headless', '--root', 'home',
                        '--mv', 'primordial', '--in', 'origin', text=result['source'])
                    state = json.loads((god / 'workspace.json').read_text())
                    if locked:
                        queued = [rite for path in (god / 'universe/inbox').glob('*.json')
                                  for rite in json.loads(path.read_text())['rites']]
                        assert len(queued) == 2, queued
                        assert (god / 'workspace.json').read_bytes() == before
                    else:
                        agent = state['agents'][0]
                        assert agent['queue'] == ['Verify the recovery fixture'], agent
                        assert not agent['paused'] and not agent['held'], agent
                        assert state['dispatch_enabled'], state
                outcomes.append({'workspace': 'open' if locked else 'closed',
                                 'rites': 2, 'result': 'queued for owner' if locked else 'applied'})
            # A natural-language resume request must repair a charge-only plan.
            # Its paused manager has never had a turn, but still blocks its child.
            god = store / 'c3d4'
            state = json.loads((god / 'workspace.json').read_text())
            state['agents'].append({'id': 1, 'name': 'Worker', 'role': 'worker',
                                    'manager': 0, 'model': 'sim', 'status': 'paused',
                                    'paused': True, 'held': True, 'queue': []})
            (god / 'workspace.json').write_text(json.dumps(state))
            before = (god / 'workspace.json').read_bytes()
            charge = '(command "c3d4/1" "Continue the accepted fixture work")'
            source = f'({charge} (raise "c3d4/0") (raise "c3d4/1"))'
            answers.append(f'Resuming.\n```rebis\n{charge}\n```')
            answers.append(f'Ready to resume after acceptance.\n```rebis\n{source}\n```')
            payload.update(request='resume the worker', result=str(root / 'resume.result'))
            calls_before = len(prompts)
            cli('abraxas', '--worker', text=json.dumps(payload))
            result = json.loads((root / 'resume.result').read_text())
            assert 'error' not in result, result
            assert len(result['retries']) == 1, result
            assert 'paused or held' in json.dumps(prompts[calls_before + 1])
            assert len(prompts) - calls_before == 2
            assert len(result['casting']['rites']) == 3
            assert (god / 'workspace.json').read_bytes() == before
            cli('universe', 'cast', '-', '--yes', '--headless', '--root', 'home',
                '--mv', 'primordial', '--in', 'origin', text=result['source'])
            state = json.loads((god / 'workspace.json').read_text())
            manager, worker = state['agents']
            assert state['dispatch_enabled']
            assert not manager['paused'] and not manager['held']
            assert manager['status'] == 'idle' and not manager['queue']
            assert not worker['paused'] and not worker['held']
            assert worker['queue'] == ['Continue the accepted fixture work']
            outcomes.append({'workspace': 'closed', 'rites': 3,
                             'result': 'resume plan repaired; idle manager and worker released'})
            # Ordinary worker errors must still produce a durable answer file.
            payload['universe'] = 'missing-fixture-universe'
            payload['result'] = str(root / 'failed.result')
            cli('abraxas', '--worker', text=json.dumps(payload))
            failure = json.loads((root / 'failed.result').read_text())
            assert failure.get('error') and 'before saving' not in failure['error'], failure
            assert not answers
            return {'cases': outcomes, 'scripted_model_calls': len(prompts),
                    'provider_calls': 0, 'worker_error_saved': True}
        finally:
            server.shutdown()
            server.server_close()
            thread.join(timeout=2)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    result = audit(args.binary.resolve())
    text = json.dumps(result, indent=2) + '\n'
    if args.output:
        args.output.write_text(text)
    print(text, end='')

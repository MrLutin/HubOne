#!/usr/bin/env python3
"""Exercise the real Rust HTTP gateway against a local app-server protocol fixture."""
import base64
import concurrent.futures
import json
import os
from pathlib import Path
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

binary = str(Path(sys.argv[1]).resolve())
fixture = Path(__file__).parent / 'fixtures' / 'fake_codex.py'
fixture = fixture.resolve()
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
with socket.socket() as sock:
    sock.bind(('127.0.0.1', 0))
    port = sock.getsockname()[1]
base = f'http://127.0.0.1:{port}'

def request(path, body=None, token=None):
    headers = {'Content-Type': 'application/json'}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    req = urllib.request.Request(base + path, headers=headers, data=json.dumps(body).encode() if body is not None else None)
    try:
        result = opener.open(req, timeout=30)
    except urllib.error.HTTPError as error:
        result = error
    data = result.read().decode()
    try:
        data = json.loads(data)
    except ValueError:
        pass
    return result.code, data

with tempfile.TemporaryDirectory(prefix='hubone-gateway-test-') as root:
    def start():
        env = {**os.environ, 'HUBONE_BIND': f'127.0.0.1:{port}', 'HUBONE_DATA_DIR': root,
               'HUBONE_TLS_ENABLED': 'false', 'HUBONE_MDNS_ENABLED': 'false',
               'HUBONE_ADMIN_PASSWORD': 'gateway-test-only', 'HUBONE_CODEX_ENABLED': 'true',
               'HUBONE_CODEX_BIN': str(fixture)}
        server = subprocess.Popen([binary, 'serve'], env=env, start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(100):
            try:
                if request('/api/health')[0] == 200:
                    return server
            except OSError:
                time.sleep(.05)
        raise AssertionError('server startup failed')
    def stop(server):
        os.killpg(server.pid, signal.SIGTERM)
        server.wait(timeout=5)
    server = start()
    try:
        assert request('/api/admin/codex')[0] == 401
        assert request('/api/admin/codex/device', {'consent': True})[0] == 401
        assert request('/api/admin/codex/api-key', {})[0] == 401
        assert request('/api/v1/models')[0] == 401
        assert request('/api/v1/chat/completions', {})[0] == 401
        assert request('/api/v1/images/generations', {})[0] == 401
        _, result = request('/api/admin/login', {'password': 'gateway-test-only'})
        admin = result['token']
        assert request('/api/v1/models', token=admin)[0] == 401
        _, status = request('/api/admin/codex', token=admin)
        assert status['available'] is True and status['connected'] is False
        assert request('/api/admin/codex/device', {'consent': False}, admin)[0] == 400
        _, result = request('/api/admin/codex/api-key', {}, admin)
        key = result['api_key']
        assert request('/api/v1/models', token=key)[0] == 503
        code, login = request('/api/admin/codex/device', {'consent': True}, admin)
        assert code == 200 and login['user_code'] == 'TEST-ONLY'
        for _ in range(30):
            _, status = request('/api/admin/codex', token=admin)
            if status['connected']: break
            time.sleep(.05)
        assert status['connected'] is True and status['login'] is None
        assert 'api_key' not in status and 'access_token' not in json.dumps(status)
        _, models = request('/api/v1/models', token=key)
        assert {m['id'] for m in models['data']} == {'test-chat', 'codex-image'}
        chat = {'model': 'test-chat', 'messages': [{'role': 'user', 'content': 'Bonjour'}]}
        code, result = request('/api/v1/chat/completions', chat, key)
        assert code == 200 and result['choices'][0]['message']['content'] == 'Bonjour Lutin.'
        code, result = request('/api/v1/chat/completions', {**chat, 'stream': True}, key)
        assert code == 200 and 'data: [DONE]' in result and 'Bonjour' in result
        assert 'fake-private-reasoning' not in result
        assert request('/api/v1/chat/completions', {**chat, 'tools': [{'type': 'function'}]}, key)[0] == 400
        code, result = request('/api/v1/chat/completions', {**chat, 'tools': [], 'tool_choice': 'none', 'response_format': {'type': 'text'}, 'logprobs': False, 'stop': []}, key)
        assert code == 200 and result['choices'][0]['message']['content'] == 'Bonjour Lutin.'
        code, result = request('/api/v1/chat/completions', {**chat, 'tools': [{'type': 'function'}]}, key)
        assert code == 400 and 'Legacy' in result['error']['message']
        code, result = request('/api/v1/chat/completions', {**chat, 'temperature': 0.7}, key)
        assert code == 400 and 'temperature' in result['error']['message']
        failed = {**chat, 'messages': [{'role': 'user', 'content': 'fail-test'}]}
        code, result = request('/api/v1/chat/completions', failed, key)
        assert code == 502 and 'fake-secret' not in json.dumps(result)
        approval = {**chat, 'messages': [{'role': 'user', 'content': 'approval-test'}]}
        assert request('/api/v1/chat/completions', approval, key)[0] == 502
        for prompt in ['test image', 'file-image']:
            code, result = request('/api/v1/images/generations', {'model': 'codex-image', 'prompt': prompt, 'response_format': 'b64_json'}, key)
            assert code == 200 and base64.b64decode(result['data'][0]['b64_json']).startswith(b'\x89PNG')
        assert request('/api/v1/images/generations', {'prompt': 'escape-image'}, key)[0] == 503
        assert request('/api/v1/images/generations', {'prompt': 'test', 'n': 2}, key)[0] == 400
        slow = {**chat, 'messages': [{'role': 'user', 'content': 'slow'}]}
        with concurrent.futures.ThreadPoolExecutor() as pool:
            pending = pool.submit(request, '/api/v1/chat/completions', slow, key)
            time.sleep(.3)
            assert request('/api/v1/chat/completions', chat, key)[0] == 429
            assert pending.result()[0] == 200
        stream_request = urllib.request.Request(base+'/api/v1/chat/completions', data=json.dumps({**slow, 'stream': True}).encode(), headers={'Content-Type':'application/json','Authorization':'Bearer '+key})
        response = opener.open(stream_request, timeout=10)
        response.readline()
        response.close()
        for _ in range(50):
            next_code, _ = request('/api/v1/chat/completions', chat, key)
            if next_code == 200: break
            time.sleep(.05)
        assert next_code == 200
        _, result = request('/api/admin/codex/api-key', {}, admin)
        replacement = result['api_key']
        assert request('/api/v1/models', token=key)[0] == 401
        assert request('/api/v1/models', token=replacement)[0] == 200
        assert stat.S_IMODE((Path(root) / 'codex/api-key').stat().st_mode) == 0o600
        assert list((Path(root) / 'codex/work').iterdir()) == []
        stop(server)
        server = start()
        assert request('/api/v1/models', token=replacement)[0] == 200
        _, result = request('/api/admin/login', {'password': 'gateway-test-only'})
        admin = result['token']
        assert request('/api/admin/codex/disconnect', {}, admin)[0] == 200
        assert request('/api/v1/models', token=replacement)[0] == 503
        print('PASS: admin/device consent, dedicated API key, chat/SSE, image retrieval, path isolation, quota concurrency, persistence, rotation and logout')
    finally:
        if server.poll() is None:
            stop(server)

#!/usr/bin/python3
"""Deterministic app-server protocol fixture; never contacts OpenAI."""
import base64
import json
import os
from pathlib import Path
import sys
import threading
import time

home = Path(os.environ['CODEX_HOME'])
assert 'HUBONE_ADMIN_PASSWORD' not in os.environ
assert 'OPENAI_API_KEY' not in os.environ
config = (home / 'config.toml').read_text()
assert 'features.code_mode_host=true' in config
assert 'project_doc_max_bytes=0' in config
assert 'features.shell_tool=false' in config
assert 'features.unified_exec=false' in config
assert 'features.apps=false' in config
assert 'features.plugins=false' in config
assert 'features.multi_agent=false' in config
assert 'tools.image_generation.storage="workspace"' in config
assert 'permissions.hubone-chat.filesystem.":root"="deny"' in config
assert 'permissions.hubone-images.filesystem.":root"="deny"' in config
state = home / 'fake-auth'
threads = {}
lock = threading.Lock()
denied = threading.Event()
png = base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=')

def emit(value):
    with lock:
        print(json.dumps(value), flush=True)

def reply(value, result):
    emit({'id': value['id'], 'result': result})

def run_turn(thread, turn, text):
    data = threads[thread]
    params = {'threadId': thread, 'turnId': turn}
    if 'slow' in text:
        time.sleep(1.5)
    if 'approval-test' in text:
        denied.clear()
        emit({'id': 200001, 'method': 'item/commandExecution/requestApproval', 'params': params})
        if not denied.wait(3):
            raise AssertionError('gateway did not deny tool approval')
        text = 'fail-test'
    if 'fail-test' in text:
        emit({'method': 'turn/completed', 'params': {**params, 'turn': {'id': turn, 'status': 'failed', 'error': {'message': 'fake-secret-never-forward'}}}})
        return
    emit({'method': 'item/reasoning/textDelta', 'params': {**params, 'delta': 'fake-private-reasoning-never-forward'}})
    if data['image']:
        image = {'type': 'imageGeneration', 'status': 'completed', 'result': base64.b64encode(png).decode()}
        if 'file-image' in text or 'escape-image' in text:
            path = Path(data['cwd']) / 'generated_images' / 'result.png'
            if 'escape-image' in text:
                path = home / 'outside-job.png'
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(png)
            image.pop('result')
            image['savedPath'] = str(path)
        emit({'method': 'item/completed', 'params': {**params, 'item': image}})
    else:
        emit({'method': 'item/agentMessage/delta', 'params': {**params, 'itemId': 'message', 'delta': 'Bonjour'}})
        emit({'method': 'item/agentMessage/delta', 'params': {**params, 'itemId': 'message', 'delta': ' Lutin.'}})
    emit({'method': 'turn/completed', 'params': {**params, 'turn': {'id': turn, 'status': 'completed'}}})

for line in sys.stdin:
    value = json.loads(line)
    method = value.get('method')
    params = value.get('params', {})
    if method is None and value.get('id') == 200001:
        assert 'error' in value and 'result' not in value
        denied.set()
        continue
    if method == 'initialize':
        reply(value, {'userAgent': 'fake-codex/0.180.0'})
    elif method == 'initialized':
        pass
    elif method == 'account/read':
        reply(value, {'account': {'type': 'chatgpt', 'email': 'test@example.invalid', 'planType': 'test'} if state.exists() else None})
    elif method == 'account/login/start':
        assert params['type'] == 'chatgptDeviceCode'
        reply(value, {'loginId': 'test-login', 'userCode': 'TEST-ONLY', 'verificationUrl': 'https://auth.openai.com/codex/device'})
        def approve():
            time.sleep(.3)
            state.write_text('connected')
        threading.Thread(target=approve, daemon=True).start()
        emit({'method': 'account/login/completed', 'params': {'loginId': 'test-login', 'success': True}})
    elif method == 'account/logout':
        state.unlink(missing_ok=True)
        reply(value, {})
    elif method == 'model/list':
        reply(value, {'data': [{'model': 'test-chat', 'id': 'test-chat', 'hidden': False}], 'nextCursor': None})
    elif method == 'thread/start':
        assert params['approvalPolicy'] == 'never'
        assert params['approvalsReviewer'] == 'user'
        assert params['ephemeral'] is True
        assert params['config']['default_permissions'] in ['hubone-chat', 'hubone-images']
        assert params['config']['project_doc_max_bytes'] == 0
        assert 'sandbox' not in params
        thread = 'thread-' + str(len(threads))
        threads[thread] = {'cwd': params['cwd'], 'image': params['config']['features.image_generation']}
        reply(value, {'thread': {'id': thread}})
    elif method == 'turn/start':
        thread = params['threadId']
        turn = thread + '-turn'
        text = params['input'][0]['text']
        reply(value, {'turn': {'id': turn}})
        threading.Thread(target=run_turn, args=(thread, turn, text), daemon=True).start()
    elif method in ['thread/archive', 'turn/interrupt']:
        reply(value, {})
    else:
        emit({'id': value.get('id'), 'error': {'code': -32601, 'message': 'unknown fixture method'}})

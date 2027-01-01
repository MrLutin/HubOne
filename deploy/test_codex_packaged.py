#!/usr/bin/env python3
"""Exercise real Linux thread creation without a GPT account or inference."""
import json
import queue
import subprocess
import sys
import threading

container = sys.argv[1]
command = ['docker', 'exec', '-i', '-w', '/var/lib/hubone/codex/work', container,
           'env', '-i', 'PATH=/usr/local/bin:/usr/bin:/bin',
           'HOME=/var/lib/hubone/codex/home', 'CODEX_HOME=/var/lib/hubone/codex/home',
           'RUST_LOG=off', 'codex', 'app-server', '--listen', 'stdio://',
           '--forced-login-method', 'chatgpt', '--strict-config']
process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL, text=True)
replies = queue.Queue()

def read():
    for line in process.stdout:
        replies.put(json.loads(line))
    replies.put(None)

threading.Thread(target=read, daemon=True).start()

def call(identifier, method, params):
    process.stdin.write(json.dumps({'id': identifier, 'method': method, 'params': params}) + '\n')
    process.stdin.flush()
    while True:
        value = replies.get(timeout=55)
        assert value is not None, 'app-server closed before replying'
        if value.get('id') == identifier:
            assert 'error' not in value, f'{method}: {value.get("error")}'
            return value['result']

try:
    call(1, 'initialize', {'clientInfo': {'name': 'hubone-smoke', 'version': 'test'}, 'capabilities': {}})
    process.stdin.write('{"method":"initialized"}\n')
    process.stdin.flush()
    for identifier, profile, images in [(2, 'hubone-chat', False), (3, 'hubone-images', True)]:
        result = call(identifier, 'thread/start', {
            'cwd': '/var/lib/hubone/codex/work', 'ephemeral': True,
            'approvalPolicy': 'never', 'approvalsReviewer': 'user',
            'config': {'project_doc_max_bytes': 0, 'default_permissions': profile,
                       'features.image_generation': images, 'tools.image_generation.storage': 'workspace'},
        })
        assert result['thread']['id']
    print('PASS: packaged Codex creates isolated chat/image threads under Docker restrictions')
finally:
    process.stdin.close()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.terminate()
        process.wait(timeout=5)

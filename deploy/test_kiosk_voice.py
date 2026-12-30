#!/usr/bin/env python3
"""Exercise the real server's kiosk approval, voice isolation and revocation."""
import base64
import concurrent.futures
import http.client
import http.server
import io
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import wave


def free_port():
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        return sock.getsockname()[1]


wav = io.BytesIO()
with wave.open(wav, 'wb') as output:
    output.setnchannels(1)
    output.setsampwidth(2)
    output.setframerate(16000)
    output.writeframes(bytes(3200))
audio = wav.getvalue()
calls = []
block_stt = threading.Event()
stt_entered = threading.Event()


class Services(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers['Content-Length']))
        calls.append(self.path)
        if self.path == '/stt':
            assert self.headers['Authorization'] == 'Bearer local-stt-test'
            assert b'filename="voice.wav"' in body and audio in body
            stt_entered.set()
            block_stt.wait(timeout=5)
            payload = json.dumps({'text': 'Combien font deux plus deux ?'}).encode()
        elif self.path == '/llm':
            request = json.loads(body)
            assert request['model'] == 'local-model'
            assert request['messages'][-1]['content'] == 'Combien font deux plus deux ?'
            payload = json.dumps({'choices': [{'message': {'content': 'Quatre.', 'reasoning_content': 'not returned'}}]}).encode()
        elif self.path == '/tts':
            assert json.loads(body)['text'] == 'Quatre.'
            payload = audio
        else:
            raise AssertionError(self.path)
        self.send_response(200)
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


services = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Services)
threading.Thread(target=services.serve_forever, daemon=True).start()
port = free_port()
base = f'http://127.0.0.1:{port}'
upstream = f'http://127.0.0.1:{services.server_port}'
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
binary = str(Path(sys.argv[1]).resolve())


def request(path, value=None, token=None, raw=None, mime='application/json'):
    headers = {'Content-Type': mime}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    data = raw if raw is not None else json.dumps(value).encode() if value is not None else None
    req = urllib.request.Request(base + path, data=data, headers=headers)
    try:
        response = opener.open(req, timeout=12)
    except urllib.error.HTTPError as error:
        response = error
    payload = response.read()
    try:
        payload = json.loads(payload)
    except ValueError:
        pass
    return response.code, payload


def oversized_headers(token=None):
    # The server must reject from headers, before an oversized body is sent.
    connection = http.client.HTTPConnection('127.0.0.1', port, timeout=5)
    try:
        connection.putrequest('POST', '/api/kiosk/voice')
        connection.putheader('Content-Type', 'audio/wav')
        connection.putheader('Content-Length', str(2 * 1024 * 1024 + 1))
        if token:
            connection.putheader('Authorization', 'Bearer ' + token)
        connection.endheaders()
        response = connection.getresponse()
        response.read()
        return response.status
    finally:
        connection.close()


with tempfile.TemporaryDirectory(prefix='hubone-kiosk-voice-') as directory:
    password = secrets.token_hex(32)
    environment = dict(os.environ, HUBONE_BIND=f'127.0.0.1:{port}',
                       HUBONE_TLS_ENABLED='false', HUBONE_MDNS_ENABLED='false',
                       HUBONE_DATA_DIR=directory, HUBONE_ADMIN_PASSWORD=password,
                       HUBONE_VOICE_ENABLED='true', HUBONE_VOICE_STT_URL=upstream + '/stt',
                       HUBONE_VOICE_STT_API_KEY='local-stt-test',
                       HUBONE_VOICE_LLM_URL=upstream + '/llm',
                       HUBONE_VOICE_LLM_MODEL='local-model', HUBONE_VOICE_TTS_URL=upstream + '/tts')
    process = None

    def start():
        server = subprocess.Popen([binary, 'serve'], env=environment,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        for _ in range(100):
            if server.poll() is not None:
                raise AssertionError(server.stderr.read().decode())
            try:
                if request('/api/health')[0] == 200:
                    return server
            except OSError:
                pass
            time.sleep(.05)
        server.terminate()
        raise AssertionError('Server startup timeout')

    def stop(server):
        server.terminate()
        server.wait(timeout=5)
        server.stderr.close()

    try:
        block_stt.set()
        process = start()
        assert request('/api/kiosk/voice', raw=audio, mime='audio/wav')[0] == 401
        assert oversized_headers() == 401
        assert not calls, 'Unauthenticated request reached services'
        code, device = request('/api/kiosk/enroll', {'name': 'Test tablet'})
        assert code == 200 and not device['approved']
        token = device['token']
        assert request('/api/kiosk/voice', raw=audio, mime='audio/wav', token=token)[0] == 403
        assert not calls, 'Pending device reached services'
        assert request('/api/admin/kiosks')[0] == 401
        assert request('/api/integrations/mrlutin-media/diagnostics')[0] == 401
        assert request(f"/api/admin/kiosks/{device['id']}/approve", {})[0] == 401
        _, session = request('/api/admin/login', {'password': password})
        admin = session['token']
        assert request(f"/api/admin/kiosks/{device['id']}/approve", {}, admin)[0] == 200
        _, visible = request('/api/admin/kiosks', token=admin)
        assert all('token' not in item for item in visible), 'Admin list exposed a device token'
        assert request('/api/kiosk/voice', raw=audio, mime='text/plain', token=token)[0] == 415
        assert oversized_headers(token) == 413
        assert not calls
        code, reply = request('/api/kiosk/voice', raw=audio, mime='audio/wav', token=token)
        assert code == 200, reply
        assert reply['answer'] == 'Quatre.'
        assert base64.b64decode(reply['audio_base64']) == audio
        assert 'reasoning' not in json.dumps(reply)
        assert calls == ['/stt', '/llm', '/tts']

        block_stt.clear()
        stt_entered.clear()
        with concurrent.futures.ThreadPoolExecutor() as executor:
            first = executor.submit(request, '/api/kiosk/voice', token=token, raw=audio, mime='audio/wav')
            assert stt_entered.wait(timeout=5)
            assert request('/api/kiosk/voice', raw=audio, mime='audio/wav', token=token)[0] == 429
            block_stt.set()
            assert first.result()[0] == 200

        state = Path(directory) / 'kiosks.json'
        assert state.stat().st_mode & 0o777 == 0o600
        stop(process)
        process = None
        process = start()
        assert request('/api/kiosk/device', token=token)[1]['approved'], 'Approval did not survive restart'
        _, session = request('/api/admin/login', {'password': password})
        admin = session['token']
        assert request(f"/api/admin/kiosks/{device['id']}/revoke", {}, admin)[0] == 200
        before = len(calls)
        assert request('/api/kiosk/voice', raw=audio, mime='audio/wav', token=token)[0] == 401
        assert len(calls) == before, 'Revoked device reached services'
        print('PASS: approval, auth before processing, limits, local voice response, concurrency, persistence, revocation')
    finally:
        block_stt.set()
        if process is not None:
            stop(process)
        services.shutdown()
        services.server_close()

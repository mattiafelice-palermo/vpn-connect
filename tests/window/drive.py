"""Drives the app's real window against a pretend server and a pretend openconnect.

  cargo build --features demo --bins --examples
  python tests/window/hidden.py tests/window/drive.py <target/debug> <work folder> <port> <scenario>...
  python tests/window/hidden.py tests/window/drive.py <target/debug> <work folder> <port> pictures <state>...

Needs openssl on the PATH. Scenarios can run side by side with different ports."""
import base64, ctypes, hashlib, http.server, json, os, shutil, ssl, struct, subprocess, sys, threading, time, zlib
from ctypes import wintypes as W
BIN, WORK, PORT = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), int(sys.argv[3])
u = ctypes.windll.user32; u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
T0 = time.time(); bad = 0

def run(*a): return subprocess.run(a, capture_output=True, check=True, creationflags=0x08000000).stdout
def certificate():
    c, k = f'{WORK}/c{PORT}.pem', f'{WORK}/k{PORT}.pem'
    run('openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30', '-subj', '/CN=127.0.0.1', '-addext', 'subjectAltName=IP:127.0.0.1', '-keyout', k, '-out', c)
    pem = run('openssl', 'x509', '-in', c, '-noout', '-pubkey').decode()
    der = base64.b64decode(''.join(l for l in pem.splitlines() if '---' not in l))
    return c, k, 'pin-sha256:' + base64.b64encode(hashlib.sha256(der).digest()).decode()

class Server(http.server.BaseHTTPRequestHandler):
    """Every visitor has a saved sign-in, so the page finishes by itself."""
    user = 'me'; visits = 0
    def log_message(self, *a): pass
    def do_POST(self): self.rfile.read(int(self.headers.get('Content-Length') or 0)); self.do_GET()
    def do_GET(self):
        kind, head = 'application/xml', {}
        if self.path.endswith('/prelogin.esp'):
            go = base64.b64encode(f'https://127.0.0.1:{PORT}/idp'.encode()).decode()
            code, b = 200, f'<prelogin-response><status>Success</status><saml-auth-method>REDIRECT</saml-auth-method><saml-request>{go}</saml-request></prelogin-response>'
        elif self.path.startswith('/idp'):
            Server.visits += 1
            tags = f'<saml-auth-status>1</saml-auth-status><prelogin-cookie>SECRETCOOKIE{"x" * 40}</prelogin-cookie><saml-username>{self.user}</saml-username>'
            code, b, kind, head = 302, '', 'text/html', {'Location': 'globalprotectcallback:' + base64.b64encode(f'<html><!-- {tags} --></html>'.encode()).decode()}
        else: code, b = 404, ''
        self.send_response(code)
        for k, v in {'Content-Type': kind, 'Content-Length': str(len(b)), **head}.items(): self.send_header(k, v)
        self.end_headers(); self.wfile.write(b.encode())

def find(pid):
    r = []
    @ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def f(h, _):
        p = W.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(p)); c = ctypes.create_unicode_buffer(40); u.GetClassNameW(h, c, 40)
        if p.value == pid and u.IsWindowVisible(h) and c.value.startswith('VpnConnectWindow'): r.append(h)
        return True
    u.EnumWindows(f, 0); return r[0] if r else None

class App:
    def __init__(s, name, user='me', state=None, **cfg):
        s.d = f'{WORK}/{name}'; shutil.rmtree(s.d, ignore_errors=True); os.makedirs(s.d); Server.user = user; Server.visits = 0; s.ps = []
        pipe = rf'\\.\pipe\vpn-connect-test-{PORT}-{name}'
        json.dump({'servers': [{'host': f'127.0.0.1:{PORT}', 'path': 'auto', 'pin': PIN}], 'selected': 0, 'keep': True, 'updates': False, 'close': 'tray', **cfg}, open(s.d + '/config.json', 'w'))
        env = {**os.environ, 'VPN_CONNECT_DATA': s.d, 'VPN_CONNECT_PIPE': pipe, 'VPN_CONNECT_DUMP': '1'}
        if state: env['VPN_CONNECT_DEMO'] = state; s.ps = []
        else:
            fake = s.d + '/fake'; os.makedirs(fake); shutil.copy(BIN + '/examples/fake_openconnect.exe', fake + '/openconnect.exe')
            s.ps.append(subprocess.Popen([BIN + '/vpn-connect-service.exe', '--console', pipe, fake], creationflags=0x08000000, stdout=subprocess.DEVNULL, env={**env, 'VPN_CONNECT_FAKE': '1'}))
        s.p = subprocess.Popen([BIN + '/vpn-connect.exe'], env=env); s.ps.append(s.p)
        for _ in range(100):
            time.sleep(.05); s.h = find(s.p.pid)
            if s.h: break
        s.k = u.GetDpiForWindow(s.h) / 96; time.sleep(.6)
    def __enter__(s): return s
    def __exit__(s, *a):
        for p in s.ps[::-1]: p.kill(); p.wait()
    def log(s):
        try: return open(s.d + '/log.txt', encoding='utf-8').read()
        except OSError: return ''
    def wait(s, t, n=1, sec=20):
        end = time.time() + sec
        while time.time() < end:
            if s.log().count(t) >= n: return True
            time.sleep(.05)
        return False
    def click(s, x, y):
        for m in (0x200, 0x201, 0x202): u.PostMessageW(s.h, m, 1 if m == 0x201 else 0, (int(y * s.k) << 16) | int(x * s.k))
    def primary(s): s.click(180, 548)
    def second(s): s.click(380, 548)
    def block(s, name): open(s.d + '/blocked.txt', 'w').write(name)
    def free(s): os.remove(s.d + '/blocked.txt')
    def picture(s, to):
        """What the window shows, asked from the window itself."""
        g = ctypes.windll.gdi32; r = W.RECT(); u.GetClientRect(s.h, ctypes.byref(r)); w, h = r.right, r.bottom
        for f in (u.GetDC, g.CreateCompatibleDC, g.CreateCompatibleBitmap, g.SelectObject): f.restype = ctypes.c_void_p
        dc = ctypes.c_void_p(u.GetDC(None)); m = ctypes.c_void_p(g.CreateCompatibleDC(dc)); b = ctypes.c_void_p(g.CreateCompatibleBitmap(dc, w, h)); g.SelectObject(m, b)
        u.PrintWindow(s.h, m, 3)
        buf = ctypes.create_string_buffer(w * h * 4); g.GetDIBits(m, b, 0, h, buf, struct.pack('<IiiHHIIiiII', 40, w, -h, 1, 32, 0, 0, 0, 0, 0, 0), 0)
        v = bytearray(buf.raw); v[0::4], v[2::4] = v[2::4], v[0::4]; v[3::4] = b'\xff' * (w * h)
        raw = b''.join(b'\0' + bytes(v[i * w * 4:(i + 1) * w * 4]) for i in range(h)); part = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
        open(to, 'wb').write(b'\x89PNG\r\n\x1a\n' + part(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) + part(b'IDAT', zlib.compress(raw)) + part(b'IEND', b''))
        g.DeleteObject(b); g.DeleteDC(m); u.ReleaseDC(None, dc)

def ok(a, what, good):
    global bad; bad += not good
    print(f"{'ok  ' if good else 'FAIL'} {what}", flush=True)
    if not good: print('     ' + '\n     '.join(a.log().splitlines()[-25:]), flush=True)
UP, WAIT, OFF = 'VIEW Connected', 'VIEW Waiting', 'VIEW Disconnected'
def up(a): a.primary(); ok(a, 'connects with the saved sign-in', a.wait(UP)); time.sleep(.5)
def off(a): a.primary(); ok(a, 'disconnects cleanly', a.wait('Logout successful') and a.wait(OFF))

def plain():
    with App('plain') as a: up(a); time.sleep(3); ok(a, 'nothing is said about blocking', 'blocked' not in a.log()); ok(a, 'the cookie is not in the log', 'SECRETCOOKIE' not in a.log()); off(a)
def blocked():
    """A kill switch starts while connected, and stops again."""
    with App('blocked') as a:
        up(a); a.block('OtherVPN'); ok(a, 'it is noticed', a.wait('Traffic is blocked. ', sec=12) and 'OtherVPN is on too' in a.log())
        ok(a, 'and announced, once', a.wait('TOAST VPN traffic is blocked') and a.log().count('TOAST VPN traffic') == 1); time.sleep(.8); a.picture(f'{WORK}/blocked-live.png')
        a.free(); ok(a, 'the end of it too', a.wait('lets traffic into the VPN again', sec=12)); time.sleep(.5); a.picture(f'{WORK}/free-live.png'); off(a)
        a.block(''); n = a.log().count('Traffic is blocked'); time.sleep(7); ok(a, 'nothing is looked at while disconnected', a.log().count('Traffic is blocked') == n)
def both():
    """Blocked, and then openconnect also loses the server."""
    with App('both', 'stuck') as a:
        up(a); a.block('OtherVPN'); ok(a, 'blocked', a.wait('Traffic is blocked. ', sec=12)); ok(a, 'then interrupted', a.wait(WAIT)); time.sleep(.8); a.picture(f'{WORK}/both-live.png')
        a.free(); ok(a, 'free again', a.wait('lets traffic into the VPN again', sec=12)); a.second(); ok(a, 'Reconnect makes a new connection', a.wait(UP, 2)); off(a)
def retry():
    """Lost for a moment: the script reports the way back."""
    with App('retry', 'retry') as a: up(a); ok(a, 'the drop is shown', a.wait(WAIT)); ok(a, 'restored without a new sign-in', a.wait(UP, 2) and Server.visits == 1); off(a)
def data():
    """Lost for a moment: only arriving data tells of the way back."""
    with App('data', 'data') as a: up(a); ok(a, 'the drop is shown', a.wait(WAIT)); ok(a, 'restored when data arrives', a.wait('Data is arriving again') and a.wait(UP, 2)); off(a)
def dropped():
    """The server ends the session: a new sign-in by itself."""
    with App('dropped', 'dropped') as a: up(a); ok(a, 'reconnects by itself', a.wait(UP, 2, 25) and Server.visits == 2)
def refused():
    with App('refused', 'refused') as a: a.primary(); ok(a, 'says so', a.wait('VIEW Failed("Sign-in refused"'))
ALL = [plain, blocked, both, retry, data, dropped, refused]

if __name__ == '__main__':
    os.makedirs(WORK, exist_ok=True); cert, key, PIN = certificate(); what = sys.argv[4:]
    if what[0] == 'pictures':
        for st in what[1:]:
            with App('p-' + st, state=st) as a: time.sleep(.6); a.picture(f'{WORK}/{st}.png')
        sys.exit()
    srv = http.server.ThreadingHTTPServer(('127.0.0.1', PORT), Server); x = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); x.load_cert_chain(cert, key)
    srv.socket = x.wrap_socket(srv.socket, server_side=True); threading.Thread(target=srv.serve_forever, daemon=True).start()
    for f in ALL if what == ['all'] else [globals()[w] for w in what]: print('--', f.__name__, flush=True); f()
    sys.exit(bad)

"""Drives the app in the test emulator against the pretend gateway.  drive.py <work folder> <scenario>..."""
import subprocess, sys, re, time, os, threading, html
W = sys.argv[1]; HOME = os.path.expanduser('~')
ADB = [HOME + r'\Android\Sdk\platform-tools\adb.exe', '-s', 'emulator-5580']  # never a real phone
JAVA = HOME + r'\Android\jdk-17.0.21.1+2\bin\java.exe'
TRACE = os.environ.get('TRACE'); T0 = time.time()
PKG = 'io.github.mattiafelicepalermo.vpnconnect'; PORT = 18765
HERE = os.path.dirname(os.path.abspath(__file__))

def sh(*a, t=30):
    return subprocess.run(ADB + ['shell', *a], capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=t).stdout.replace('\r', '')
def ui(system=False):
    """The app tells what it shows; web pages and Android's own windows are read by Android's tool, which needs a still screen."""
    end = time.time() + 30
    o = ''
    while '<node' not in o and time.time() < end:
        if not system:
            o = sh('dumpsys', 'activity', PKG + '/.MainActivity')
            if 'mResumed=true' in o and re.search(r'SCREEN\|\w+\|false', o):
                return [(t.replace('\\n', '\n'), c, int(x), int(y), '') for x, y, c, t in re.findall(r'VIEW\|(-?\d+)\|(-?\d+)\|(\w+)\|(.*)', o)]
            if 'mResumed=true' in o and not re.search(r'SCREEN\|SIGNIN', o) and end - time.time() > 28.8: time.sleep(.2); continue  # the sign-in is sliding away
        o = subprocess.run(ADB + ['exec-out', 'uiautomator dump /dev/tty'], capture_output=True, timeout=30).stdout.decode('utf-8', 'replace')
    n = []
    for m in re.finditer(r'<node [^>]*>', o):
        g = lambda k: html.unescape(re.search(rf'{k}="([^"]*)"', m[0])[1])
        x = list(map(int, re.findall(r'\d+', g('bounds'))))
        n.append((g('text') or g('content-desc'), g('class'), (x[0] + x[2]) // 2, (x[1] + x[3]) // 2, g('resource-id')))
    return n
def has(s, n=None):
    n = n or ui()
    return next((x for x in n if s in (x[0], x[4])), None) or next((x for x in n if s in x[0]), None)
def wait(s, t=25):
    if TRACE: print(f'  {time.time()-T0:5.1f} wait {s}', flush=True)
    end = time.time() + t
    while time.time() < end:
        n = ui(); x = has(s, n)
        if x: return x
        if s not in ('Not connected', 'Try again') and has('Not connected', n) and not has('Not connected', n)[0] == s: break
        time.sleep(.4)
    shot('timeout'); raise AssertionError(f'never saw "{s}"; screen: {[x[0] for x in ui() if x[0]]}')
def tap(s, t=25): x = wait(s, t); sh('input', 'tap', str(x[2]), str(x[3])); return x
def shot(name):
    p = os.path.join(W, name + '.png')
    open(p, 'wb').write(subprocess.run(ADB + ['exec-out', 'screencap', '-p'], capture_output=True, timeout=30).stdout)

class Gateway:
    def __init__(self, *opt):
        self.out = []
        self.p = subprocess.Popen([JAVA, os.path.join(HERE, 'FakeGateway.java'), os.path.join(W, 'gw', 'gw.p12'), str(PORT), *opt], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        threading.Thread(target=lambda: [self.out.append(l.strip()) for l in self.p.stdout], daemon=True).start()
        self.see('ready')
    def say(self, s):
        k = len(self.out); self.p.stdin.write(s + '\n'); self.p.stdin.flush(); self.see('did ' + s, 5, k); return k
    def see(self, s, t=20, after=0):
        if TRACE: print(f'  {time.time()-T0:5.1f} see {s}', flush=True)
        end = time.time() + t
        while time.time() < end:
            if any(s in l for l in self.out[after:]): return True
            time.sleep(.1)
        raise AssertionError(f'gateway never said "{s}": {self.out[-15:]}')
    def __enter__(self): return self
    def __exit__(self, *a): self.p.kill(); self.p.wait()

def start(clear=True):
    sh('input', 'keyevent', 'HOME'); sh('am', 'force-stop', PKG)
    if clear: sh('pm', 'clear', PKG); sh('pm', 'grant', PKG, 'android.permission.POST_NOTIFICATIONS'); sh('appops', 'set', PKG, 'ACTIVATE_VPN', 'allow')
    else: sh('am', 'force-stop', PKG)
    sh('logcat', '-c')
    sh('am', 'start', '-n', PKG + '/.MainActivity'); wait('Ready to connect'); time.sleep(.3)
def connect(address=f'10.0.2.2:{PORT}'):
    e = next((x for x in ui() if 'EditText' in x[1]), None)
    if e:
        sh('input', 'tap', str(e[2]), str(e[3])); sh('input', 'text', address); sh('input', 'keyevent', '66')
    else: tap('Connect')
def signin(): wait('Test Organisation', 40); time.sleep(.6); tap('go') if has('go') else tap('Sign in')
def ping(ip, n=3): return sh('ping', '-c', str(n), '-W', '2', ip, t=20)
def pings(ip, least=3):
    r = ping(ip); m = re.search(r'(\d) received', r)
    assert m and int(m[1]) >= least, r.strip().splitlines()[-2:] + sh('ip', 'addr', 'show', 'tun0').splitlines()[:1]
def logs(): return sh('logcat', '-d')
def leave():
    tap('Disconnect'); wait('Ready to connect'); time.sleep(.7)
def clean():
    l = re.sub(r'.*FATAL EXCEPTION: UiAutomation.*', '', logs())  # Android's own screen reader tool crashes now and then
    assert 'FATAL EXCEPTION' not in l and 'Fatal signal' not in l and 'fdsan' not in l, [x for x in l.splitlines() if 'FATAL' in x or 'Fatal' in x or 'fdsan' in x][:5]
def applog():
    if has('Show log'): tap('Show log')
    time.sleep(.5)
    return next((x[0] for x in ui() if 'openconnect' in x[0] and '\n' in x[0]), '')

def esp():
    with Gateway() as g:
        start(); time.sleep(.5); shot('1-start'); connect(); wait('Test Organisation', 40); time.sleep(1); shot('2-signin')
        signin(); wait('Connected for'); g.see('ESP probe answered'); time.sleep(1.5)
        pings('10.77.0.1')
        g.see('ping answered over ESP')
        n = ui(); assert has('ESP over UDP', n) and has('10.77.0.5', n), [x[0] for x in n]
        time.sleep(1); shot('3-connected')
        r = sh('ip', 'route', 'show', 'table', 'all') ; assert '10.77.0.0/16' in r and '172.20.4.0/22' in r, r
        assert 'default dev tun0' not in r, r
        d = sh('dumpsys', 'connectivity'); assert '10.77.0.1' in d and 'corp.example.org' in d
        l = applog(); shot('4-log'); PASS = re.search('[0-9a-f]{32}', l); assert not PASS, PASS
        sh('cmd', 'statusbar', 'expand-notifications'); time.sleep(1.2); shot('5-notification'); assert has('10.0.2.2', ui(True)), 'no notification'; sh('cmd', 'statusbar', 'collapse')
        time.sleep(.7); tap('Disconnect'); wait('Ready to connect'); g.see('logout'); time.sleep(1)
        assert 'tun0' not in sh('ip', 'addr'), 'tunnel left behind'
        clean()
def https():
    with Gateway('noesp', 'redirect') as g:
        start(); connect(); signin(); wait('Connected for'); wait('HTTPS (TLS)')
        pings('10.77.0.1'); g.see('ping answered over HTTPS')
        k = g.say('drop')
        g.see('HTTPS tunnel open', 40, k); time.sleep(1.5)
        pings('10.77.0.1', 1)
        wait('Connected for'); assert has('Disconnect')
        # The app may be closed; the tunnel stays, and the app finds it again
        sh('input', 'keyevent', '4'); time.sleep(1); pings('10.77.0.1')
        sh('am', 'start', '-W', '-n', PKG + '/.MainActivity'); wait('Connected for'); tap('Disconnect'); wait('Ready to connect'); clean()
def portal():
    with Gateway('portal') as g:
        start(); connect(); signin(); wait('Connected for'); g.see('POST /global-protect/getconfig.esp'); tap('Disconnect'); wait('Ready to connect'); clean()
def refused():
    with Gateway('reject') as g:
        start(); connect(); signin(); wait('Not connected'); shot('6-refused'); wait('did not accept the sign-in'); assert sum('login user' in l for l in g.out) <= 2, g.out; clean()
def cancel():
    with Gateway():
        start(); connect(); wait('Test Organisation', 40)
        # Android's tool also lists the covered button, so take the one in the sheet's header
        x = min((x for x in ui() if x[0] == 'Cancel'), key=lambda x: x[3]); sh('input', 'tap', str(x[2]), str(x[3])); wait('Ready to connect'); time.sleep(.6); tap('Connect'); wait('Test Organisation', 40)
        sh('input', 'keyevent', '4'); wait('Ready to connect'); clean()
def nobody():
    start(); connect('10.0.2.2:8799'); wait('Not connected', 40); wait('could not be reached'); clean()
def vpnask():
    with Gateway():
        start(); sh('appops', 'set', PKG, 'ACTIVATE_VPN', 'default'); connect(); time.sleep(2); shot('7-permission')
        x = has('Cancel') or has('CANCEL'); assert x, [y[0] for y in ui()]; tap(x[0]); wait('needs your permission')
        tap('Try again'); time.sleep(1.5); tap('OK'); wait('Test Organisation', 40); clean()

def tab(name): x = max((x for x in ui() if x[0] == name), key=lambda x: x[3]); sh('input', 'tap', str(x[2]), str(x[3])); time.sleep(.5)
def notes(): return sh('dumpsys', 'notification', '--noredact')
def note(s, t=40):
    end = time.time() + t
    while s not in notes():
        assert time.time() < end, f'no notification "{s}"'
        time.sleep(.5)
def opened(**o): start(); connect(); signin(); wait('Connected for')
def away(): sh('input', 'keyevent', 'HOME'); time.sleep(1)
def front(): sh('am', 'start', '-a', 'android.intent.action.MAIN', '-c', 'android.intent.category.LAUNCHER', '-f', '0x10000000', '-n', PKG + '/.MainActivity')
def silent():
    """The session has ended on the server: the saved sign-in brings it back, with the app closed."""
    with Gateway('noesp') as g:
        opened(); away(); k = g.say('expire')
        g.see('session is over', 60, k); g.see('saved sign-in of sam@example.org', 60, k); g.see('HTTPS tunnel open', 60, k); time.sleep(1.5)
        pings('10.77.0.1', 1); time.sleep(1); assert ':signin' not in sh('ps', '-A', '-o', 'NAME'), 'the sign-in process stayed'
        front(); wait('Connected for'); leave(); tap('Connect'); wait('Connected for', 40); leave(); clean()
def asks():
    """The saved sign-in is not enough: a notification, then the sign-in page, and the VPN continues."""
    with Gateway('noesp') as g:
        opened(); away(); g.say('forget'); k = g.say('expire')
        note('Sign in to stay connected', 90); shot('8-ask'); front(); signin(); wait('Connected for', 40); pings('10.77.0.1', 1)
        assert 'Sign in to stay connected' not in notes()
        leave(); tab('History'); assert sum(x[0] == 'Disconnected by you' for x in ui()) == 1, [x[0] for x in ui()]; clean()
def network():
    """Wi-Fi goes, mobile data takes over, then nothing for a while, then Wi-Fi again."""
    with Gateway() as g:
        opened(); time.sleep(1)
        try:
            k = len(g.out); sh('svc', 'wifi', 'disable'); g.see('hipreport', 40, k); time.sleep(3); wait('Connected for'); pings('10.77.0.1', 1)
            sh('svc', 'data', 'disable'); wait('Waiting for a network'); shot('9-offline')
            k = len(g.out); time.sleep(3); sh('svc', 'wifi', 'enable'); g.see('hipreport', 60, k); wait('Connected for', 40); time.sleep(2); pings('10.77.0.1', 1)
        finally: sh('svc', 'wifi', 'enable'); sh('svc', 'data', 'enable')
        assert not any('saved sign-in' in l for l in g.out), 'the session was lost'
        leave(); clean(); time.sleep(4)
def later():
    """The gateway is away for a while: countdown, "Try now", and back."""
    with Gateway('noesp') as g: opened()
    wait('Reconnecting', 60); wait('Next attempt in', 40); shot('10-countdown')
    with Gateway('noesp') as g:
        tap('Try now'); g.see('tunnel open', 15); wait('Connected for'); leave(); clean()
def lost():
    """A long interruption with the app closed is reported."""
    with Gateway('noesp') as g:
        opened(); away()
    note('VPN connection lost', 60); front(); wait('Reconnecting'); tap('Cancel') if has('Cancel') else tap('Disconnect'); wait('Ready to connect'); clean()
def doze():
    with Gateway() as g:
        opened(); away(); sh('input', 'keyevent', 'SLEEP'); sh('dumpsys', 'battery', 'unplug'); sh('dumpsys', 'deviceidle', 'enable'); sh('dumpsys', 'deviceidle', 'force-idle')
        try: assert 'IDLE' in sh('dumpsys', 'deviceidle', 'get', 'deep'); time.sleep(20); pings('10.77.0.1', 1)
        finally: sh('dumpsys', 'deviceidle', 'unforce'); sh('dumpsys', 'battery', 'reset'); sh('input', 'keyevent', 'WAKEUP'); sh('wm', 'dismiss-keyguard')
        time.sleep(1); front(); wait('Connected for'); leave(); clean()
def tile():
    """Quick Settings, with the app closed."""
    comp = PKG + '/.Tile'
    with Gateway('noesp') as g:
        opened(); leave(); away(); sh('cmd', 'statusbar', 'add-tile', comp)
        try:
            time.sleep(1.5); k = len(g.out); sh('cmd', 'statusbar', 'click-tile', comp); g.see('tunnel open', 60, k); time.sleep(1.5); pings('10.77.0.1', 1)
            sh('cmd', 'statusbar', 'expand-settings'); time.sleep(1.5); shot('11-tile'); sh('cmd', 'statusbar', 'collapse'); time.sleep(.5)
            k = len(g.out); sh('cmd', 'statusbar', 'click-tile', comp); g.see('logout', 20, k); time.sleep(1); assert 'tun0' not in sh('ip', 'addr')
        finally: sh('cmd', 'statusbar', 'remove-tile', comp)
        clean()
def accounts():
    """Two accounts on one server, each with its own sign-in."""
    with Gateway('noesp') as g:
        opened(); leave(); tab('Servers'); shot('12-servers'); tap('Add another account'); time.sleep(.5); tap('New account'); wait('Not signed in yet')
        tap('Connect'); wait('Test Organisation', 40); time.sleep(.6)
        e = next(x for x in ui() if 'EditText' in x[1]); sh('input', 'tap', str(e[2]), str(e[3])); time.sleep(.6); sh('input', 'keyevent', 'MOVE_END'); sh('input', 'keyevent', *['DEL'] * 18); sh('input', 'text', 'kim@example.org'); sh('input', 'keyevent', '66')
        wait('Connected for', 40); assert has('kim@example.org'); g.see('signed in as kim@example.org'); leave()
        for who in 'sam@example.org', 'kim@example.org':
            tab('Servers'); tap(who); k = len(g.out); tap('Connect'); wait('Connected for', 40); g.see('saved sign-in of ' + who, 5, k); leave()
        tab('Servers'); shot('13-accounts'); tap('Options for kim@example.org'); time.sleep(.7); tap('Forget the saved sign-in'); time.sleep(.7); shot('14-forget'); tap('Forget'); time.sleep(.7); wait('Not signed in yet')
        tap('kim@example.org'); k = len(g.out); tap('Connect'); wait('Test Organisation', 40); assert not any('saved sign-in' in l for l in g.out[k:]); sh('input', 'keyevent', '4'); wait('Ready to connect'); clean()
def servers():
    with Gateway('noesp') as g:
        opened(); tab('Servers'); assert not has('Remove 10.0.2.2'), 'a server in use can be removed'; tab('Connection'); leave()
        tab('Servers'); tap('Add a server'); time.sleep(.8); sh('input', 'text', 'vpn.example.com'); shot('15-add'); sh('input', 'keyevent', '66'); wait('Remove vpn.example.com'); tap('Remove vpn.example.com'); time.sleep(.7); tap('Remove'); time.sleep(.8)
        assert not has('vpn.example.com'); clean()
def pages():
    with Gateway('noesp') as g:
        opened(); time.sleep(2); leave(); tab('History'); wait('Disconnected by you'); shot('16-history')
        tap('Clear history'); time.sleep(.6); tap('Clear'); wait('Your past connections'); tab('Settings'); time.sleep(1); shot('17-settings')
        tap('Keep trying'); time.sleep(.6); shot('18-choice'); tap('For 30 minutes'); wait('For 30 minutes')
        tap('Reconnect automatically'); time.sleep(.5); assert not has('Keep trying')
        sh('input', 'swipe', '500', '1500', '500', '400', '200'); time.sleep(.6); shot('19-settings')
        start(False); tab('Settings'); assert not has('Keep trying'), 'settings were not kept'; clean()
ALL = 'esp https portal refused cancel nobody vpnask silent asks network later lost doze tile accounts servers pages'.split()

if __name__ == '__main__':
    bad = 0
    for s in sys.argv[2:] if sys.argv[2:] != ['all'] else ALL:
        t = time.time()
        try: globals()[s](); print(f'ok    {s} {time.time()-t:.0f}s', flush=True)
        except Exception as e: bad += 1; print(f'FAIL  {s} {time.time()-t:.0f}s: {type(e).__name__} {str(e)[:900]}', flush=True)
    sys.exit(bad)

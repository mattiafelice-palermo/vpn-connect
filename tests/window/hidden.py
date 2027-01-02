"""hidden.py script.py args...: runs a test on a desktop of its own that nobody sees. Everything it starts opens there, so
nothing appears on, or takes the keyboard from, the screen someone works on."""
import ctypes, msvcrt, subprocess, sys
from ctypes import wintypes as W
u = ctypes.windll.user32; k = ctypes.windll.kernel32
u.CreateDesktopW.restype = W.HANDLE; name = 'vpnconnect-tests'
if not u.CreateDesktopW(name, None, None, 0, 0x1ff, None): sys.exit('no desktop')
class SI(ctypes.Structure): _fields_ = [('cb', W.DWORD), ('r', W.LPWSTR), ('desk', W.LPWSTR), ('t', W.LPWSTR)] + [(x, W.DWORD) for x in 'x y w h cx cy fill flags'.split()] + [('show', W.WORD), ('n', W.WORD), ('p', ctypes.c_void_p), ('i', W.HANDLE), ('o', W.HANDLE), ('e', W.HANDLE)]
class PI(ctypes.Structure): _fields_ = [('p', W.HANDLE), ('t', W.HANDLE), ('pid', W.DWORD), ('tid', W.DWORD)]
hs = []
for f in (sys.stdin, sys.stdout, sys.stderr):
    h = msvcrt.get_osfhandle(f.fileno()); k.SetHandleInformation(W.HANDLE(h), 1, 1); hs.append(h)
s = SI(); s.cb = ctypes.sizeof(s); s.desk = 'WinSta0\\' + name; s.flags = 0x100; s.i, s.o, s.e = hs; p = PI()
cmd = ctypes.create_unicode_buffer(subprocess.list2cmdline([sys.executable, *sys.argv[1:]]))
if not k.CreateProcessW(None, cmd, None, None, True, 0x08000000, None, None, ctypes.byref(s), ctypes.byref(p)): sys.exit(f'start failed {ctypes.GetLastError()}')
k.WaitForSingleObject(p.p, 0xffffffff); c = W.DWORD(); k.GetExitCodeProcess(p.p, ctypes.byref(c)); sys.exit(c.value)

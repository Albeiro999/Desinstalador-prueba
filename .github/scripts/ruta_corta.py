"""¿Con qué ruta dice Windows que se abrió un proceso lanzado desde la carpeta temporal con nombre corto (RUNNER~1)?"""
import ctypes, os, shutil, subprocess, sys, time
from ctypes import wintypes as w
k = ctypes.WinDLL("kernel32", use_last_error=True)
k.OpenProcess.restype = w.HANDLE


def ruta(pid):
    h = k.OpenProcess(0x1000, False, pid)
    if not h:
        return None
    b = ctypes.create_unicode_buffer(32768); n = w.DWORD(32768)
    ok = k.QueryFullProcessImageNameW(w.HANDLE(h), 0, b, ctypes.byref(n))
    k.CloseHandle(w.HANDLE(h))
    return b.value if ok else None


def larga(p):
    b = ctypes.create_unicode_buffer(32768)
    return b.value if k.GetLongPathNameW(p, b, 32768) else p


tmp = os.environ["TEMP"]
print("TEMP     ", tmp)
print("larga    ", larga(tmp))
exe = tmp + r"\ayudante-prueba.exe"
shutil.copy(os.environ["SystemRoot"] + r"\System32\ping.exe", exe)
p = subprocess.Popen([exe, "-n", "4", "127.0.0.1"], stdout=subprocess.DEVNULL)
time.sleep(0.5)
print("lanzado con la corta:", ruta(p.pid))
q = subprocess.Popen([larga(exe), "-n", "4", "127.0.0.1"], stdout=subprocess.DEVNULL)
time.sleep(0.5)
print("lanzado con la larga:", ruta(q.pid))

# El de verdad: qué procesos salen del desinstalador de Notepad++ y cuánto duran.
import psutil
un = os.environ["ProgramFiles"] + r"\Notepad++\uninstall.exe"
antes = set(psutil.pids())
t0 = time.time()
u = subprocess.Popen([un, "/S"])
visto = {}
import winreg
def entrada():
    try:
        winreg.CloseKey(winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Notepad++", 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY))
        return True
    except OSError:
        return False
quitada = None
while time.time() - t0 < 25:
    for pid in set(psutil.pids()) - antes:
        r = ruta(pid)
        if r and pid not in visto:
            visto[pid] = [r, time.time() - t0, None]
    for pid, v in visto.items():
        if v[2] is None and not psutil.pid_exists(pid):
            v[2] = time.time() - t0
    if quitada is None and not entrada():
        quitada = time.time() - t0
    time.sleep(0.02)
for pid, (r, a, b) in sorted(visto.items(), key=lambda x: x[1][1]):
    print(f"{a:6.2f} s → {b if b is None else round(b, 2)} s  {pid} {r}")
print("entrada quitada a los", quitada)

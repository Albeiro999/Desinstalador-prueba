"""Raíz usada como la usaría una persona, en un Windows de verdad: busca, desinstala uno con la ventana de su
desinstalador, otro sin preguntas, dos a la vez, y devuelve lo guardado."""
import json, os, subprocess, sys, threading, time, winreg

import uiautomation as auto
import win32api, win32con, win32gui, win32process
from PIL import ImageGrab

EXE, OUT = sys.argv[1], sys.argv[2]
os.makedirs(OUT, exist_ok=True)
MAL = []
T0 = time.time()


def di(*a):
    print(f"[{time.time() - T0:5.0f} s]", *a, flush=True)


def comprueba(que, bien):
    di("OK   " if bien else "::error::", que)
    if not bien:
        MAL.append(que)


modes, i = set(), 0
while True:
    try:
        m = win32api.EnumDisplaySettings(None, i)
    except Exception:
        break
    modes.add((m.PelsWidth, m.PelsHeight))
    i += 1
best = max((m for m in modes if m[0] <= 1920 and m[1] <= 1200), default=None)
if best:
    m = win32api.EnumDisplaySettings(None, win32con.ENUM_CURRENT_SETTINGS)
    m.PelsWidth, m.PelsHeight = best
    m.Fields = win32con.DM_PELSWIDTH | win32con.DM_PELSHEIGHT
    win32api.ChangeDisplaySettings(m, 0)
W, H = win32api.GetSystemMetrics(0), win32api.GetSystemMetrics(1)
di("pantalla", W, H)


def clic(x, y):
    """Como un ratón de verdad: el movimiento entra en la cola antes que el botón. (SetCursorPos lo avisa después.)"""
    for dx in (9, 0):
        win32api.mouse_event(win32con.MOUSEEVENTF_MOVE | win32con.MOUSEEVENTF_ABSOLUTE, int((x + dx) * 65535 / (W - 1)), int(y * 65535 / (H - 1)), 0, 0)
        time.sleep(0.12)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.09)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    time.sleep(0.2)


def abrir(tema, idioma):
    d = os.environ["APPDATA"] + r"\Raiz"
    os.makedirs(d, exist_ok=True)
    json.dump({"theme": tema, "language": idioma, "check_updates": False}, open(d + r"\settings.json", "w"))
    p = subprocess.Popen([EXE])
    for _ in range(80):
        found = []
        win32gui.EnumWindows(lambda h, _: found.append(h) if win32gui.IsWindowVisible(h) and win32process.GetWindowThreadProcessId(h)[1] == p.pid and win32gui.GetWindowText(h) == "Raíz" else None, None)
        if found:
            break
        time.sleep(0.25)
    else:
        raise SystemExit("no se abre la ventana")
    win32gui.MoveWindow(found[0], 8, 8, min(1240, W - 16), min(840, H - 60), True)
    return p, found[0]


def foto(nombre):
    ImageGrab.grab((0, 0, W, H)).save(f"{OUT}/{nombre}.png")


def nodos():
    out = []
    for c, _ in auto.WalkControl(auto.ControlFromHandle(h), includeTop=True, maxDepth=20):
        try:
            out.append((c.Name or "", c.ControlTypeName, c.BoundingRectangle, c.IsEnabled))
        except Exception:
            pass
        if len(out) > 500:
            break
    return out


def busca(*que, tipo=None, exacto=False):
    for nombre, t, r, on in nodos():
        if (tipo is None or t == tipo) and r.width() > 0 and on and any(nombre == q if exacto else nombre.startswith(q) for q in que):
            return nombre, r
    return None


def espera(*que, seg=60, tipo=None, exacto=False):
    fin = time.time() + seg
    while time.time() < fin:
        x = busca(*que, tipo=tipo, exacto=exacto)
        if x:
            return x
        time.sleep(0.7)
    di("no aparece", que, "| se ve:", [n for n, *_ in nodos() if n][:40])
    foto("falta-" + "".join(c for c in que[0] if c.isalnum())[:20])
    return None


def pulsa(*que, seg=30, tipo=None, exacto=False):
    x = espera(*que, seg=seg, tipo=tipo, exacto=exacto)
    # Una persona espera a que la pantalla se quede quieta antes de pulsar.
    for _ in range(12):
        time.sleep(0.45)
        y = busca(*que, tipo=tipo, exacto=exacto)
        if x and y and (x[1].left, x[1].top, x[1].right, x[1].bottom) == (y[1].left, y[1].top, y[1].right, y[1].bottom):
            break
        x = y
    if not x:
        comprueba(f"está «{que[0]}»", False)
        return False
    r = x[1]
    clic((r.left + r.right) // 2, (r.top + r.bottom) // 2)
    di("pulsado", x[0][:70])
    return True


APARTE = {win32con.VK_DELETE, win32con.VK_HOME, win32con.VK_END, win32con.VK_UP, win32con.VK_DOWN, win32con.VK_LEFT, win32con.VK_RIGHT}


def tecla(vk, con=None):
    """Una tecla como la manda un teclado: con su código, y la marca de «extendida» solo en las que la llevan."""
    def manda(k, sube):
        marca = (win32con.KEYEVENTF_EXTENDEDKEY if k in APARTE else 0) | (win32con.KEYEVENTF_KEYUP if sube else 0)
        win32api.keybd_event(k, win32api.MapVirtualKey(k, 0), marca, 0)
        time.sleep(0.03)
    if con:
        manda(con, False)
    manda(vk, False)
    manda(vk, True)
    if con:
        manda(con, True)


def en_caja():
    """Lo que hay escrito en la caja de buscar, según el lector de pantalla."""
    for c, _ in auto.WalkControl(auto.ControlFromHandle(h), includeTop=True, maxDepth=20):
        if c.ControlTypeName == "EditControl":
            try:
                return c.GetValuePattern().Value
            except Exception:
                return None
    return None


def escribe(texto):
    pulsa("Buscar", tipo="EditControl")
    tecla(ord("A"), win32con.VK_CONTROL)
    tecla(win32con.VK_DELETE)
    auto.SendKeys(texto, interval=0.03, waitTime=0.8)
    di("en la caja:", repr(en_caja()))


def en_lista(patron):
    for raiz, vista in ((winreg.HKEY_LOCAL_MACHINE, winreg.KEY_WOW64_64KEY), (winreg.HKEY_LOCAL_MACHINE, winreg.KEY_WOW64_32KEY)):
        with winreg.OpenKey(raiz, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", 0, winreg.KEY_READ | vista) as k:
            for i in range(winreg.QueryInfoKey(k)[0]):
                try:
                    with winreg.OpenKey(k, winreg.EnumKey(k, i)) as s:
                        n = winreg.QueryValueEx(s, "DisplayName")[0]
                        if n.startswith(patron):
                            return n
                except OSError:
                    pass
    return None


def contesta(palabra, para):
    """Contesta que sí a las ventanas del desinstalador del programa, como haría quien está delante."""
    vistas = set()
    while not para.is_set():
        def una(v, _):
            if win32gui.IsWindowVisible(v) and win32gui.GetClassName(v) == "#32770" and palabra.lower() in win32gui.GetWindowText(v).lower():
                for boton in (6, 1):  # Sí, Aceptar
                    b = win32gui.GetDlgItem(v, boton) if boton else 0
                    if b and win32gui.IsWindowVisible(b):
                        if v not in vistas:
                            vistas.add(v)
                            di("ventana del desinstalador:", win32gui.GetWindowText(v))
                            foto(f"ventana-{palabra}-{len(vistas)}")
                        win32gui.PostMessage(v, win32con.WM_COMMAND, boton, b)
                        return
        try:
            win32gui.EnumWindows(una, None)
        except Exception:
            pass
        time.sleep(1.5)


PF = os.environ["ProgramFiles"]
LOCAL = os.environ["LOCALAPPDATA"]


class Falta(Exception):
    pass


def toca(*que, **k):
    if not pulsa(*que, **k):
        raise Falta(que[0])


def ficha(n):
    """Busca un programa y abre su desinstalación con el ratón."""
    escribe(n)
    toca(n, tipo="ListItemControl", seg=20)
    time.sleep(0.6)
    foto("0-ficha-" + "".join(c for c in n if c.isalnum()))
    toca("Desinstalar: " + n, tipo="ButtonControl", seg=20)
    if not espera("Sin preguntas", seg=90):
        raise Falta("la primera pantalla")


def restos(n, foto_n):
    x = espera("Quitar 1", "Quitar 2", "Quitar 3", "Quitar 4", "Quitar 5", "Quitar 6", "Quitar 7", "Quitar 8", "Quitar 9", "Terminar sin quitar nada", "Volver a intentarlo", seg=200, tipo="ButtonControl")
    foto(foto_n + "-restos")
    di("restos:", x and x[0], "|", [t for t, *_ in nodos() if t][6:60])
    if not x:
        raise Falta("los restos")
    comprueba(f"{n} ya no está en la lista de Windows", not en_lista(n))
    toca(x[0], exacto=True, tipo="ButtonControl")
    if not espera("Listo", seg=90, exacto=True, tipo="ButtonControl"):
        raise Falta("el final")
    time.sleep(2)
    foto(foto_n + "-hecho")
    di("final:", [t for t, *_ in nodos() if t][:40])
    comprueba(f"{n} no deja sus datos", not os.path.exists(LOCAL + "\\" + n))


def uno():
    di("=== Notepad++, sin preguntas")
    ficha("Notepad++")
    foto("u1-asistente")
    toca("Sin preguntas")
    time.sleep(0.5)
    foto("u2-sin-preguntas")
    toca("Desinstalar", exacto=True, tipo="ButtonControl")
    time.sleep(2)
    foto("u3-desinstalando")
    restos("Notepad++", "u4")
    comprueba("su carpeta tampoco está", not os.path.exists(PF + r"\Notepad++\notepad++.exe"))
    toca("Listo", exacto=True, tipo="ButtonControl")
    di("=== Devolver")
    toca("Historial")
    time.sleep(3)
    foto("u5-historial")
    toca("Devolver Notepad++", tipo="ButtonControl")
    time.sleep(6)
    foto("u6-devuelto")
    di("final:", [t for t, *_ in nodos() if t][:40])
    comprueba("los datos de Notepad++ han vuelto", os.path.exists(LOCAL + r"\Notepad++\cache\datos.bin"))


def ventana():
    di("=== WinSCP, con la ventana de su desinstalador")
    para = threading.Event()
    ficha("WinSCP")
    toca("Desinstalar", exacto=True, tipo="ButtonControl")
    time.sleep(6)
    foto("v1-su-ventana")
    di("se ve:", [t for t, *_ in nodos() if t][:40])
    threading.Thread(target=contesta, args=("WinSCP", para), daemon=True).start()
    try:
        restos("WinSCP", "v2")
    finally:
        para.set()
    toca("Listo", exacto=True, tipo="ButtonControl")
    time.sleep(3)
    foto("v3-lista")


def tanda():
    di("=== 7-Zip y PuTTY, de una vez")
    for n in ("7-Zip", "PuTTY"):
        escribe(n)
        toca("Marcar " + n, tipo="CheckBoxControl")
    time.sleep(0.5)
    foto("t1-marcados")
    toca("Desinstalar 2", tipo="ButtonControl")
    time.sleep(1.5)
    foto("t2-seguro")
    toca("Desinstalar", exacto=True, tipo="ButtonControl")
    time.sleep(4)
    foto("t3-tanda")
    para = threading.Event()
    for n in ("7-Zip", "PuTTY", "Windows Installer"):
        threading.Thread(target=contesta, args=(n, para), daemon=True).start()
    x = espera("Volver a la lista", seg=400, exacto=True)
    para.set()
    time.sleep(1)
    foto("t4-hecha")
    di("final:", [t for t, *_ in nodos() if t][:50])
    if not x:
        raise Falta("el final de la tanda")
    comprueba("7-Zip y PuTTY ya no están", not en_lista("7-Zip") and not en_lista("PuTTY"))
    toca("Volver a la lista", exacto=True)
    time.sleep(2)
    foto("t5-lista")


FLUJO = sys.argv[3]
for n in ("Notepad++", "WinSCP", "PuTTY", "7-Zip"):
    di("instalado:", en_lista(n))
    os.makedirs(LOCAL + "\\" + n + r"\cache", exist_ok=True)
    open(LOCAL + "\\" + n + r"\cache\datos.bin", "w").write("x" * 3_000_000)
p, h = abrir("light", "es")
time.sleep(8)
toca("Programas")
time.sleep(2)
try:
    {"uno": uno, "ventana": ventana, "tanda": tanda}[FLUJO]()
except Falta as e:
    comprueba(f"no se pudo seguir: {e}", False)
    foto("parado")
    di("se ve:", [t for t, *_ in nodos() if t][:80])
comprueba("Raíz sigue abierta", p.poll() is None)
p.kill()
di("RESUMEN:", len(MAL), "mal", MAL)
sys.exit(1 if MAL else 0)

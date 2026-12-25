"""Raíz abierta en un Windows de verdad: una foto de cada página y lo que oye un lector de pantalla (UI Automation)."""
import json, os, subprocess, sys, time

import uiautomation as auto
import win32api, win32con, win32gui, win32process
from PIL import ImageGrab

EXE, OUT = sys.argv[1], sys.argv[2]
os.makedirs(OUT, exist_ok=True)

modes, i = set(), 0
while True:
    try:
        m = win32api.EnumDisplaySettings(None, i)
    except Exception:
        break
    modes.add((m.PelsWidth, m.PelsHeight))
    i += 1
print("modos", sorted(modes), flush=True)
best = max((m for m in modes if m[0] <= 1920 and m[1] <= 1200), default=None)
if best:
    m = win32api.EnumDisplaySettings(None, win32con.ENUM_CURRENT_SETTINGS)
    m.PelsWidth, m.PelsHeight = best
    m.Fields = win32con.DM_PELSWIDTH | win32con.DM_PELSHEIGHT
    print("cambio de resolución", best, win32api.ChangeDisplaySettings(m, 0), flush=True)
W, H = win32api.GetSystemMetrics(0), win32api.GetSystemMetrics(1)
print("pantalla", W, H, flush=True)


def clic(x, y):
    """Como un ratón de verdad: el movimiento entra en la cola antes que el botón. (SetCursorPos lo avisa después.)"""
    for dx in (9, 0):
        win32api.mouse_event(win32con.MOUSEEVENTF_MOVE | win32con.MOUSEEVENTF_ABSOLUTE, int((x + dx) * 65535 / (W - 1)), int(y * 65535 / (H - 1)), 0, 0)
        time.sleep(0.12)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.09)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    time.sleep(0.2)


def abrir(args, tema, idioma, env=None):
    d = os.environ["APPDATA"] + r"\Raiz"
    os.makedirs(d, exist_ok=True)
    json.dump({"theme": tema, "language": idioma, "check_updates": False}, open(d + r"\settings.json", "w"))
    p = subprocess.Popen([EXE, *args], env={**os.environ, **(env or {})})
    for _ in range(80):
        found = []
        win32gui.EnumWindows(lambda h, _: found.append(h) if win32gui.IsWindowVisible(h) and win32process.GetWindowThreadProcessId(h)[1] == p.pid and win32gui.GetWindowText(h) == "Raíz" else None, None)
        if found:
            break
        time.sleep(0.25)
    else:
        raise SystemExit("no se abre la ventana")
    h = found[0]
    win32gui.MoveWindow(h, 8, 8, min(1240, W - 16), min(840, H - 60), True)
    try:
        win32gui.SetForegroundWindow(h)
    except Exception as e:
        print("sin primer plano:", e)
    return p, h


def foto(h, nombre):
    l, t, r, b = win32gui.GetWindowRect(h)
    ImageGrab.grab((max(0, l - 6), max(0, t - 6), min(W, r + 6), min(H, b + 6))).save(f"{OUT}/{nombre}.png")
    print("foto", nombre, flush=True)


def nodos(h):
    out = []
    for c, depth in auto.WalkControl(auto.ControlFromHandle(h), includeTop=True, maxDepth=20):
        out.append((depth, c))
        if len(out) > 400:
            break
    return out


def oye(h, cuantos=60):
    n = nodos(h)
    print(f"   ({len(n)} nodos)")
    for depth, c in n[:cuantos]:
        print("   " + "  " * depth + f"{c.ControlTypeName}: {c.Name!r}" + (f" [{c.HelpText}]" if c.HelpText else ""), flush=True)


def pulsar(h, empieza):
    for _, c in nodos(h):
        if c.Name and (c.Name == empieza or c.Name.startswith(empieza + ",") or c.Name.startswith(empieza + " ")):
            r = c.BoundingRectangle
            if r.width() > 0:
                clic((r.left + r.right) // 2, (r.top + r.bottom) // 2)
                return True
    print(f"::warning::no encuentro «{empieza}»", flush=True)
    return False


p, h = abrir([], "light", "es")
time.sleep(12)
print("=== primera vez"); oye(h, 5)
time.sleep(3)
print("=== segunda vez"); oye(h, 70)
for pagina in ["Inicio", "Programas", "Limpieza", "Arranque", "Historial", "Ajustes"]:
    print("===", pagina, flush=True)
    pulsar(h, pagina)
    time.sleep(3.5)
    foto(h, "real-" + pagina)
    oye(h, 40)
    if pagina == "Programas":
        for filtro in ["De la Store", "Componentes", "Todos"]:
            if pulsar(h, filtro):
                time.sleep(1.5)
                foto(h, "real-filtro-" + filtro.replace(" ", "-"))
p.kill()
for nombre, tema, idioma, vista in [("oscuro-inicio", "dark", "es", "home"), ("claro-asistente", "light", "es", "wizard"), ("oscuro-hecho", "dark", "en", "wizard-done")]:
    p, h = abrir(["--demo"], tema, idioma, {"RAIZ_SCREENSHOT_VIEW": vista})
    time.sleep(8)
    foto(h, nombre)
    print("===", nombre); oye(h, 5); time.sleep(1); oye(h, 60)
    p.kill()

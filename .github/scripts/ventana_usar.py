"""Raíz usada como la usaría una persona, en un Windows de verdad: busca, desinstala uno con la ventana de su
desinstalador, otro sin preguntas, dos a la vez, y devuelve lo guardado."""
import ctypes, json, os, shutil, subprocess, sys, threading, time, winreg
from ctypes import wintypes

import uiautomation as auto
import win32api, win32con, win32gui, win32process, win32security
from PIL import ImageGrab

EXE, OUT = sys.argv[1], sys.argv[2]
CLI = os.path.join(os.path.dirname(EXE), "raiz-cli.exe")
TEMA = os.environ.get("TEMA") or "light"
PUNTO = os.environ.get("PUNTO") or "no"  # si: se crea; apagado: protección apagada; no: este Windows no los tiene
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


def mueve(x, y):
    win32api.mouse_event(win32con.MOUSEEVENTF_MOVE | win32con.MOUSEEVENTF_ABSOLUTE, int(x * 65535 / (W - 1)), int(y * 65535 / (H - 1)), 0, 0)


def clic(x, y):
    """Como un ratón de verdad: el movimiento entra en la cola antes que el botón. (SetCursorPos lo avisa después.)"""
    for dx in (9, 0):
        mueve(x + dx, y)
        time.sleep(0.12)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.09)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    time.sleep(0.2)


def abrir(tema, idioma, *con):
    d = os.environ["APPDATA"] + r"\Raiz"
    os.makedirs(d, exist_ok=True)
    json.dump({"theme": tema, "language": idioma, "check_updates": False}, open(d + r"\settings.json", "w"))
    p = subprocess.Popen([EXE, *con])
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


def a_la_vista(*que, **k):
    """Mueve la lista de una tanda con la rueda hasta que se ve entero lo que se busca."""
    for _ in range(40):
        x, barra, arriba = busca(*que, **k), busca("Volver a la lista", exacto=True), busca("Abajo decides", "Los que faltan")
        if not x or not barra or x[0] == barra[0]:
            return
        baja = x[1].bottom > barra[1].top - 34
        sube = arriba and x[1].top < arriba[1].bottom + 14
        if not baja and not sube:
            return
        mueve((x[1].left + x[1].right) // 2, barra[1].top - 110)
        time.sleep(0.1)
        win32api.mouse_event(win32con.MOUSEEVENTF_WHEEL, 0, 0, -120 if baja else 120, 0)
        time.sleep(0.5)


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
    a_la_vista(*que, tipo=tipo, exacto=exacto)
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
    for _ in range(5):
        pulsa("Buscar", tipo="EditControl")
        tecla(ord("A"), win32con.VK_CONTROL)
        tecla(win32con.VK_DELETE)
        auto.SendKeys(texto, interval=0.03, waitTime=0.8)
        hay = en_caja()
        di("en la caja:", repr(hay))
        if hay == texto:
            return
        # Otra ventana de este Windows se ha puesto delante justo entonces y se ha llevado las teclas.
        time.sleep(2)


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
    otras = {}
    while not para.is_set():
        def una(v, _):
            titulo = win32gui.GetWindowText(v)
            # Las que pinta el propio programa: se les da al botón marcado, con Intro.
            if win32gui.IsWindowVisible(v) and win32gui.GetClassName(v) != "#32770" and palabra.lower() in titulo.lower() and v != h:
                otras[v] = otras.get(v, 0) + 1
                if otras[v] == 1:
                    di("otra ventana:", repr(titulo), win32gui.GetClassName(v), win32gui.GetWindowRect(v))
                    return
                if otras[v] == 2:
                    foto(f"otra-{palabra}-{len(otras)}")
                # La de WinSCP que pregunta qué ajustes borrar: sin marcar nada, solo se puede cerrar.
                if win32gui.GetClassName(v) == "TCleanupDialog":
                    win32gui.PostMessage(v, win32con.WM_CLOSE, 0, 0)
                    return
                if otras[v] < 6 and win32gui.IsWindowEnabled(v):
                    try:
                        win32gui.SetForegroundWindow(v)
                    except Exception:
                        pass
                    time.sleep(0.3)
                    if win32gui.GetForegroundWindow() == v:
                        tecla(win32con.VK_RETURN)
                return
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
    # A este Windows se le abren ventanas encima, y a veces se llevan el clic.
    for _ in range(4):
        toca(n, tipo="ListItemControl", seg=20)
        if espera("Desinstalar: " + n, tipo="ButtonControl", seg=6):
            break
    time.sleep(0.6)
    foto("0-ficha-" + "".join(c for c in n if c.isalnum()))
    for _ in range(3):
        toca("Desinstalar: " + n, tipo="ButtonControl", seg=20)
        if espera("Crear antes un punto", "Sin punto de restauración", seg=40):
            return
    raise Falta("la primera pantalla")


FRASE = {"apagado": "Sin punto de restauración: la protección del sistema está apagada en Windows.", "no": "Sin punto de restauración: este Windows no tiene puntos de restauración."}


def punto(seg=60):
    """El punto de restauración: o se crea de verdad, o se dice en una frase por qué no."""
    if PUNTO != "si":
        x = espera("Sin punto de restauración", seg=seg)
        foto("sin-punto")
        comprueba(f"dice en una frase que no hay punto de restauración: {x and x[0]!r}", bool(x) and x[0] == FRASE[PUNTO])


def proteccion():
    """Si Windows la tiene encendida (0 o 1) y los puntos que hay."""
    r = ps(r"[Console]::OutputEncoding=[Text.Encoding]::UTF8; (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore').RPSessionInterval; Get-ComputerRestorePoint | ForEach-Object Description").splitlines()
    return r[0], [x for x in r[1:] if x.strip()]


def punto_creado(n):
    if PUNTO == "apagado":
        ahora = proteccion()
        di("la protección, antes y ahora:", ANTES, ahora)
        comprueba("Raíz no ha pedido ningún punto de restauración", not any(d.startswith("Raíz") for d in ahora[1]))
        # Los desinstaladores .msi piden el suyo por su cuenta.
        comprueba("la protección del sistema sigue apagada, como la tenía el usuario", ahora == ANTES or len(ahora[1]) > len(ANTES[1]))
    if PUNTO == "si":
        hay = proteccion()[1]
        esta = any(d.startswith("Raíz: antes de desinstalar " + n) for d in hay)
        diario = open(os.environ["LOCALAPPDATA"] + r"\Raiz\raiz.log", encoding="utf-8").read()
        dice = [x for x in diario.splitlines() if "sin punto de restauración" in x and n in x]
        comprueba(f"el punto de restauración está, o Raíz dice que no: {hay} {dice}", esta != bool(dice))
        # Lo que cuenta Windows de cada uno.
        di(ps(r"""[Console]::OutputEncoding=[Text.Encoding]::UTF8
foreach ($f in @{LogName='Application'; ProviderName='System Restore'}, @{LogName='Application'; ProviderName='VSS'}, @{LogName='System'; ProviderName='volsnap'}) { Get-WinEvent -FilterHashtable $f -MaxEvents 8 -ErrorAction SilentlyContinue | ForEach-Object { '{0:HH:mm:ss} {1} {2} {3}' -f $_.TimeCreated, $_.ProviderName, $_.Id, ($_.Message -replace '\s+', ' ') } }
vssadmin list shadowstorage | Select-Object -Skip 3""")[:3500])


def tiene_app(n):
    out = subprocess.run(["powershell.exe", "-NoProfile", "-Command", f"(Get-AppxPackage *{n}*).Name"], capture_output=True).stdout.decode("utf-8", "replace").strip()
    return out or None


def restos(n, foto_n, sigue=en_lista):
    x = espera("Quitar 1", "Quitar 2", "Quitar 3", "Quitar 4", "Quitar 5", "Quitar 6", "Quitar 7", "Quitar 8", "Quitar 9", "Terminar sin quitar nada", "Volver a intentarlo", seg=200, tipo="ButtonControl")
    foto(foto_n + "-restos")
    di("restos:", x and x[0], "|", [t for t, *_ in nodos() if t][6:60])
    if not x:
        raise Falta("los restos")
    comprueba(f"{n} ya no está en la lista de Windows", not sigue(n))
    comprueba("a la primera", x[0] != "Volver a intentarlo")
    toca(x[0], exacto=True, tipo="ButtonControl")
    if not espera("Listo", seg=90, exacto=True, tipo="ButtonControl"):
        raise Falta("el final")
    time.sleep(2)
    foto(foto_n + "-hecho")
    di("final:", [t for t, *_ in nodos() if t][:40])
    comprueba(f"{n} no deja sus datos", not os.path.exists(LOCAL + "\\" + n))


def enciende():
    """El botón del aviso abre la ventana de Windows. Encendida, al volver a Raíz deja crear el punto."""
    global PUNTO
    toca("Encenderla…", tipo="ButtonControl")
    fin = time.time() + 40
    v = None
    while time.time() < fin and not (v := win32gui.FindWindow(None, "System Properties")):
        time.sleep(0.5)
    time.sleep(1.5)
    foto("u1-encender")
    comprueba("«Encenderla…» abre la ventana de la protección del sistema de Windows", bool(v))
    di("lo que explica Raíz:", [t for t, *_ in nodos() if "Activar protección" in t])
    di(ps('Enable-ComputerRestore -Drive "C:\\"'))
    if v:
        win32gui.PostMessage(v, win32con.WM_CLOSE, 0, 0)
    time.sleep(1.5)
    r = win32gui.GetWindowRect(h)
    clic((r[0] + r[2]) // 2, r[1] + 14)
    x = espera("Crear antes un punto de restauración", seg=20)
    foto("u1-encendida")
    comprueba("encendida, al volver a Raíz ya deja crear el punto", bool(x))
    PUNTO = "si"


def uno():
    di("=== Notepad++, sin preguntas")
    ficha("Notepad++")
    foto("u1-asistente")
    punto()
    if PUNTO == "apagado":
        enciende()
    # Una ventana que se abra encima justo entonces se lleva el clic.
    for _ in range(4):
        toca("Sin preguntas")
        if espera("1. Su propio desinstalador trabaja sin hacer preguntas", seg=4):
            break
    time.sleep(0.5)
    foto("u2-sin-preguntas")
    toca("Desinstalar", exacto=True, tipo="ButtonControl")
    time.sleep(2)
    foto("u3-desinstalando")
    restos("Notepad++", "u4")
    punto_creado("Notepad++")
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
    if PUNTO != "si":
        # La segunda vez ya se sabe: la primera pantalla lo dice (se mira en la foto).
        toca("Programas")
        ficha("PuTTY")
        foto("u7-segundo")
        toca("Cerrar esta pantalla", tipo="ButtonControl")
        time.sleep(1)
        toca("Ajustes")
        time.sleep(2)
        foto("u8-ajustes")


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


WA = r"C:\Program Files\WindowsApps"


def ps(orden):
    # Windows PowerShell no puede cargar los módulos de PowerShell 7, que es quien abre el robot.
    limpio = {k: v for k, v in os.environ.items() if k.upper() != "PSMODULEPATH"}
    r = subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", orden], capture_output=True, env=limpio)
    return (r.stdout + r.stderr).decode("utf-8", "replace").strip()


def carpetas(paquete):
    return [d for d in os.listdir(WA) if d.lower().startswith(paquete.lower() + "_")]


def de_todas(paquete):
    return ps(f"(Get-AppxPackage -AllUsers -Name {paquete}).PackageUserInformation -join '; '")


def con_notas(paquete):
    """Lo que guardaría Notas rápidas, en la carpeta de datos de otra app."""
    d = LOCAL + "\\Packages\\" + next(d for d in os.listdir(LOCAL + r"\Packages") if d.startswith(paquete + "_")) + r"\LocalState"
    os.makedirs(d, exist_ok=True)
    open(d + r"\plum.sqlite", "w").write("notas" * 2000)


def avisa(foto_n):
    """Windows borraría esas notas con la app: se dice, y se puede abrir la carpeta para copiarlas."""
    x = espera("Dentro hay cosas tuyas: documentos o notas.", seg=30)
    foto(foto_n)
    comprueba(f"avisa de que se irían tus notas: {x and x[0]!r}", bool(x))
    antes = ventanas("CabinetWClass")
    toca("Abrir carpeta", tipo="ButtonControl")
    fin = time.time() + 40
    while time.time() < fin and not (nuevas := [v for v in ventanas("CabinetWClass") if v not in antes]):
        time.sleep(0.7)
    time.sleep(2.5)
    foto(foto_n + "-carpeta")
    comprueba(f"«Abrir carpeta» abre el Explorador: {[win32gui.GetWindowText(v) for v in nuevas]}", bool(nuevas))
    for v in nuevas:
        win32gui.PostMessage(v, win32con.WM_CLOSE, 0, 0)
    time.sleep(1.5)


def una_app(nombre, paquete, foto_n, *final, notas=False):
    di("===", nombre, "| la tienen:", de_todas(paquete), "| carpetas:", carpetas(paquete))
    if notas:
        con_notas(paquete)
    ficha(nombre)
    foto(foto_n + "1-asistente")
    if notas:
        avisa(foto_n + "1-aviso")
    else:
        comprueba("sin nada del usuario, no avisa", not busca("Dentro hay cosas tuyas"))
    toca("Desinstalar", exacto=True, tipo="ButtonControl")
    x = espera("Quitar 1", "Quitar 2", "Quitar 3", "Quitar 4", "Quitar 5", "Quitar 6", "Quitar 7", "Quitar 8", "Quitar 9", "Terminar sin quitar nada", "Volver a intentarlo", "Listo", seg=260, tipo="ButtonControl")
    if not x:
        raise Falta("el final de " + nombre)
    if x[0] != "Listo":
        foto(foto_n + "2-restos")
        di("restos:", [t for t, *_ in nodos() if t][6:60])
        toca(x[0], exacto=True, tipo="ButtonControl")
        espera("Listo", seg=90, exacto=True, tipo="ButtonControl")
    time.sleep(2)
    foto(foto_n + "3-hecho")
    se = [t for t, *_ in nodos() if t]
    di("final:", se[6:40])
    comprueba(f"{nombre} ya no está en mi cuenta", not tiene_app(paquete))
    for f in final:
        comprueba(f"al acabar dice «{f}»", any(f in t for t in se))
    comprueba("no dice «0 B»", "0 B" not in se)
    if x[0] == "Listo":
        comprueba("sin restos, dice «Limpio de raíz»", any("Limpio de raíz" in t for t in se) or any("Otra cuenta" in t for t in se))
    toca("Listo", exacto=True, tipo="ButtonControl")
    time.sleep(3)


def icono_store(app, ruta):
    """Un acceso directo a una app de la Store, como los que hace Windows al arrastrarla del menú Inicio."""
    os.makedirs(os.path.dirname(ruta), exist_ok=True)
    di(ps(f"$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{ruta}'); $s.TargetPath = 'shell:AppsFolder\\{app}'; $s.Save()"), "icono:", os.path.exists(ruta))
    return ruta


ICONO = os.path.join(os.environ["USERPROFILE"], "Desktop", "Clipchamp.lnk")


def senala(foto_n, dy):
    """Con «Señala una ventana», hace clic en la Calculadora, a `dy` de su borde de arriba."""
    fin = time.time() + 60
    while not (v := next((x for x in ventanas("ApplicationFrameWindow") if win32gui.GetWindowText(x) == "Calculator"), None)):
        if time.time() > fin:
            di("ventanas:", [win32gui.GetWindowText(x) for x in ventanas()])
            raise Falta("la Calculadora")
        time.sleep(1)
    win32gui.SetWindowPos(v, win32con.HWND_TOPMOST, 1262, 60, 420, 640, 0)
    time.sleep(1.5)
    r = win32gui.GetWindowRect(v)
    # Hay diez segundos para elegirla.
    toca("Señala una ventana", tipo="ButtonControl")
    time.sleep(0.7)
    clic((r[0] + r[2]) // 2, r[1] + dy)
    bien = espera("Desinstalar: Calculator", tipo="ButtonControl", seg=20)
    foto(foto_n)
    comprueba(f"al señalar la Calculadora a {dy} de su borde, Raíz enseña: {[n for n, *_ in nodos() if n.startswith('Desinstalar: ')]}", bool(bien))


def tienda():
    # Se ha abierto como desde el botón derecho del icono de Clipchamp en el escritorio.
    se = [n for n, *_ in nodos() if n]
    if not busca("De la Store"):
        foto("s0-cargando")
        escribe("Clipchamp")
        se = [n for n, *_ in nodos() if n]
        if not busca("De la Store"):
            foto("s0-mirando")
            comprueba("mientras faltan las apps de la Store lo dice", any(n.startswith("Mirando las apps de la Store") for n in se) and "Nada con ese nombre" not in se)
    x = espera("Desinstalar: Microsoft Clipchamp", seg=400, tipo="ButtonControl")
    foto("s0-icono")
    comprueba("al abrirla con el icono de una app de la Store, enseña esa app", bool(x))
    subprocess.Popen(["explorer.exe", r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"])
    time.sleep(12)
    senala("s0-calculadora", 420)
    escribe("7-Zip")
    toca("7-Zip", tipo="ListItemControl", seg=20)
    senala("s0-calculadora-marco", 14)
    subprocess.run(["taskkill", "/F", "/IM", "CalculatorApp.exe"], capture_output=True)
    una_app("Microsoft Clipchamp", "Clipchamp.Clipchamp", "s", "Liberado ya")
    comprueba("tampoco queda su icono en el escritorio", not os.path.exists(ICONO))
    comprueba("los archivos de Clipchamp se han ido del disco", not carpetas("Clipchamp.Clipchamp"))
    comprueba("no la tiene nadie", not de_todas("Clipchamp.Clipchamp"))
    comprueba("su carpeta de datos tampoco está", not any("Clipchamp" in d for d in os.listdir(LOCAL + r"\Packages")))
    punto_creado("Microsoft Clipchamp")
    # La misma, desde la línea de órdenes.
    di("=== Con la línea de órdenes")
    con_notas("Microsoft.WindowsFeedbackHub")
    r = subprocess.run([CLI, "uninstall", "Feedback Hub", "--lang", "es"], input=b"n\r\n", capture_output=True)
    di("código", r.returncode, r.stdout.decode("utf-8", "replace")[-500:], r.stderr.decode("utf-8", "replace")[-300:])
    comprueba("raiz-cli avisa de las notas y, si le dices que no, no la quita", "Dentro hay cosas tuyas" in (r.stdout + r.stderr).decode("utf-8", "replace") and r.returncode != 0 and tiene_app("WindowsFeedbackHub"))
    r = subprocess.run([CLI, "uninstall", "Feedback Hub", "--yes", "--json", "--lang", "es"], capture_output=True)
    texto = r.stdout.decode("utf-8", "replace")
    di("código", r.returncode, texto[-700:], r.stderr.decode("utf-8", "replace")[-700:])
    j = json.loads(texto) if r.returncode == 0 else {}
    comprueba("raiz-cli cuenta lo que gana: " + str(j.get("uninstaller_bytes")), j.get("uninstaller_bytes", 0) > 50_000_000 and j.get("left_bytes", j.get("shared_bytes")) == 0)
    comprueba("los archivos del Centro de opiniones se han ido del disco", not carpetas("Microsoft.WindowsFeedbackHub"))
    # Otra persona del equipo la usa: a ella no se le quita.
    di("=== La usa otra cuenta")
    di(ps(r"""$c = ConvertTo-SecureString 'Raiz-Prueba-2026!' -AsPlainText -Force; New-LocalUser -Name otra -Password $c -AccountNeverExpires | Out-Null
$p = Get-AppxPackage -Name Microsoft.MicrosoftSolitaireCollection
Set-Content C:\Users\Public\orden.ps1 "Add-AppxPackage -Register '$($p.InstallLocation)\AppxManifest.xml' -DisableDevelopmentMode"
Start-Process powershell.exe -Credential (New-Object Management.Automation.PSCredential("$env:COMPUTERNAME\otra", $c)) -WorkingDirectory C:\Users\Public -ArgumentList '-NoProfile -ExecutionPolicy Bypass -File C:\Users\Public\orden.ps1' -Wait"""))
    pulsa("Volver a mirar", tipo="ButtonControl")
    time.sleep(4)
    una_app("Solitaire", "Microsoft.MicrosoftSolitaireCollection", "o", "Ya no está en tu cuenta. Otra", notas=True)
    comprueba("la otra cuenta la sigue teniendo", "[otra]: Installed" in de_todas("Microsoft.MicrosoftSolitaireCollection"))
    comprueba("sus archivos siguen", bool(carpetas("Microsoft.MicrosoftSolitaireCollection")))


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
    punto()
    para = threading.Event()
    for n in ("7-Zip", "PuTTY", "Windows Installer"):
        threading.Thread(target=contesta, args=(n, para), daemon=True).start()
    x = espera("Volver a la lista", seg=400, exacto=True)
    para.set()
    # Lo que no es seguro que sea suyo se dice, y se quita ahí mismo.
    time.sleep(3)
    cuantas = lambda: next((t for t, *_ in nodos() if t.startswith(("Se ha quedado", "Se han quedado"))), None)
    antes = cuantas()
    di("lo que se ha quedado:", antes)
    foto("t4-quedan")
    comprueba("la carpeta de datos de PuTTY se ha ido sola", not os.path.exists(LOCAL + r"\PuTTY"))
    comprueba("la que solo se parece se queda", os.path.exists(DUDOSA) and bool(antes))
    toca("Dudosas,")
    time.sleep(1)
    foto("t5-dudosas")
    di("dudosas:", [t for t, tipo, *_ in nodos() if tipo == "CheckBoxControl"])
    suya = next((t for t, *_ in nodos() if "PuTTY copia de prueba" in t), None)
    di("la mía:", suya)
    if suya:
        toca(suya, exacto=True, tipo="CheckBoxControl")
        time.sleep(0.6)
        foto("t5-marcada")
        toca("Quitar 1", tipo="ButtonControl", seg=10)
        fin = time.time() + 40
        while time.time() < fin and cuantas() == antes:
            time.sleep(0.7)
        time.sleep(1)
        foto("t6-quitada")
        di("ahora:", cuantas(), [t for t, *_ in nodos() if t][6:40])
        comprueba(f"al marcarla y quitarla se va, y las demás siguen: {antes!r} → {cuantas()!r}", not os.path.exists(DUDOSA) and cuantas() != antes)
    else:
        comprueba("la carpeta que solo se parece sale en la lista", False)
    time.sleep(1)
    foto("t4-hecha")
    di("final:", [t for t, *_ in nodos() if t][:50])
    if not x:
        raise Falta("el final de la tanda")
    comprueba("7-Zip y PuTTY ya no están", not en_lista("7-Zip") and not en_lista("PuTTY"))
    punto_creado("7-Zip")
    toca("Volver a la lista", exacto=True)
    time.sleep(2)
    foto("t5-lista")


def nivel(pid):
    """Cuánto puede un programa: 8192 es lo normal y 12288, administrador."""
    try:
        t = win32security.OpenProcessToken(win32api.OpenProcess(0x1000, False, pid), win32con.TOKEN_QUERY)
        sid = win32security.GetTokenInformation(t, win32security.TokenIntegrityLevel)[0]
        return sid.GetSubAuthority(sid.GetSubAuthorityCount() - 1)
    except Exception as e:
        return repr(e)


class Etiqueta(ctypes.Structure):
    _fields_ = [("sid", ctypes.c_void_p), ("attr", wintypes.DWORD)]


def sin_permisos(orden):
    """Abre un programa sin permiso de administrador, como los que abre cualquiera en su equipo."""
    adv = ctypes.WinDLL("advapi32", use_last_error=True)
    adv.DuplicateTokenEx.argtypes = [ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
    adv.SetTokenInformation.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]

    def bien(r):
        if not r:
            raise ctypes.WinError(ctypes.get_last_error())
    mio = win32security.OpenProcessToken(win32api.GetCurrentProcess(), win32con.MAXIMUM_ALLOWED)
    t, sid = ctypes.c_void_p(), ctypes.c_void_p()
    bien(adv.DuplicateTokenEx(int(mio), win32con.MAXIMUM_ALLOWED, None, 2, 1, ctypes.byref(t)))
    bien(adv.ConvertStringSidToSidW("S-1-16-8192", ctypes.byref(sid)))
    e = Etiqueta(sid, 0x20)
    bien(adv.SetTokenInformation(t, 25, ctypes.byref(e), ctypes.sizeof(e) + 12))
    return win32process.CreateProcessAsUser(t.value, None, orden, None, None, False, 0, None, None, win32process.STARTUPINFO())[2]


def ventanas(clase=None, pid=None):
    out = []
    def una(v, _):
        try:
            if win32gui.IsWindowVisible(v) and win32gui.GetWindowText(v) and clase in (None, win32gui.GetClassName(v)) and pid in (None, win32process.GetWindowThreadProcessId(v)[1]):
                out.append(v)
        except Exception:
            pass
    win32gui.EnumWindows(una, None)
    return out


def arrastra_de(cuales, n, foto_n, *debe, tipo=None):
    """Coge un acceso directo con el ratón en una ventana recién abierta y lo suelta en la de Raíz."""
    fin = time.time() + 30
    while not (nuevas := cuales()):
        if time.time() > fin:
            foto(foto_n + "-no-abre")
            raise Falta("la ventana desde la que se arrastra")
        time.sleep(0.5)
    v = nuevas[0]
    pid = win32process.GetWindowThreadProcessId(v)[1]
    di("se arrastra desde", win32gui.GetClassName(v), repr(win32gui.GetWindowText(v)), "nivel", nivel(pid), "| Raíz, nivel", nivel(p.pid))
    win32gui.ShowWindow(v, win32con.SW_RESTORE)
    win32gui.SetWindowPos(v, win32con.HWND_TOPMOST, 1262, 60, W - 1270, 640, 0)
    time.sleep(3)
    cosa = None
    for _ in range(20):
        for c, _ in auto.WalkControl(auto.ControlFromHandle(v), maxDepth=20):
            try:
                if c.ControlTypeName == "ListItemControl" and c.Name.startswith(n):
                    cosa = c.BoundingRectangle
            except Exception:
                pass
        if cosa:
            break
        time.sleep(0.7)
    if not cosa:
        foto(foto_n + "-no-esta")
        raise Falta("el acceso directo de " + n)
    x0, y0 = cosa.left + min(40, cosa.width() // 2), (cosa.top + cosa.bottom) // 2
    r = win32gui.GetWindowRect(h)
    x1, y1 = (r[0] + r[2]) // 2, (r[1] + r[3]) // 2
    mueve(x0 + 4, y0)
    time.sleep(0.3)
    mueve(x0, y0)
    time.sleep(0.3)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0)
    time.sleep(0.3)
    for i in range(1, 41):
        mueve(x0 + (x1 - x0) * i // 40, y0 + (y1 - y0) * i // 40)
        time.sleep(0.03)
    time.sleep(0.6)
    foto(foto_n + "-encima")
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP, 0, 0, 0, 0)
    x = espera(*debe, tipo=tipo, seg=15)
    foto(foto_n + "-soltado")
    comprueba(f"al soltar el acceso directo de {n}, Raíz dice: {x and x[0]!r}", bool(x))
    win32gui.PostMessage(v, win32con.WM_CLOSE, 0, 0)
    time.sleep(1)


CARPETA = os.path.join(os.environ["PUBLIC"], "arrastrar")


def un_juego():
    """Un juego de Steam de mentira, con su icono, para la lista."""
    os.makedirs(r"C:\Juegos\Juego Raro", exist_ok=True)
    os.makedirs(CARPETA, exist_ok=True)
    shutil.copy(r"C:\Windows\System32\notepad.exe", r"C:\Juegos\Juego Raro\juego.exe")
    shutil.copy(r"C:\Windows\System32\notepad.exe", r"C:\Juegos\steam.exe")
    with winreg.CreateKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 99999") as k:
        for n, v in (("DisplayName", "Juego Raro"), ("InstallLocation", r"C:\Juegos\Juego Raro"), ("UninstallString", r'"C:\Juegos\steam.exe" steam://uninstall/99999')):
            winreg.SetValueEx(k, n, 0, winreg.REG_SZ, v)
    open(CARPETA + r"\Juego Raro.url", "w", newline="").write("[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,0\r\n[InternetShortcut]\r\nIDList=\r\nIconIndex=0\r\nURL=steam://rungameid/99999\r\nIconFile=C:\\Juegos\\steam.exe\r\n")


def arrastrar():
    di("=== Arrastrar accesos directos a la ventana")
    carpeta = CARPETA
    for raiz in (os.environ["ProgramData"] + r"\Microsoft\Windows\Start Menu", os.environ["APPDATA"] + r"\Microsoft\Windows\Start Menu", os.environ["PUBLIC"] + r"\Desktop"):
        for d, _, fs in os.walk(raiz):
            for f in fs:
                if f in ("Notepad++.lnk", "WinSCP.lnk", "PuTTY.lnk"):
                    shutil.copy(os.path.join(d, f), carpeta)
    di("accesos directos:", os.listdir(carpeta))
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System") as k:
        for v in ("EnableLUA", "ConsentPromptBehaviorAdmin", "EnableUIPI"):
            try:
                di(v, winreg.QueryValueEx(k, v)[0])
            except OSError:
                di(v, "no está")
    barra = win32gui.FindWindow("Shell_TrayWnd", None)
    di("la barra de tareas (Explorador), nivel", nivel(win32process.GetWindowThreadProcessId(barra)[1]) if barra else "no hay")
    # ¿Separa este Windows a los programas normales de los de administrador, como el de cualquiera?
    ruta = os.path.join(carpeta, "separa.txt")
    sin_permisos(f'"{sys.executable}" -c "import ctypes; u=ctypes.WinDLL(\'user32\', use_last_error=True); r=u.PostMessageW({h}, 0x477, 0, 0); open(r\'{ruta}\', \'w\').write(str((r, ctypes.get_last_error())))"')
    time.sleep(6)
    di("un programa normal le manda un mensaje cualquiera a Raíz (0 y 5: Windows no le deja):", open(ruta).read() if os.path.exists(ruta) else "no contesta")
    toca("Inicio")
    antes = ventanas("CabinetWClass")
    subprocess.Popen(["explorer.exe", carpeta])
    arrastra_de(lambda: [v for v in ventanas("CabinetWClass") if v not in antes], "Notepad++", "a1-explorador", "Desinstalar: Notepad++", tipo="ButtonControl")
    fm = f'"{PF}\\7-Zip\\7zFM.exe" "{carpeta}"'
    toca("Inicio")
    time.sleep(1)
    pid = sin_permisos(fm)
    arrastra_de(lambda: ventanas(pid=pid), "WinSCP", "a2-7zip", "Desinstalar: WinSCP", tipo="ButtonControl")
    # El icono de un juego de Steam no es un acceso directo como los demás.
    toca("Inicio")
    time.sleep(1)
    pid = sin_permisos(fm)
    arrastra_de(lambda: ventanas(pid=pid), "Juego Raro", "a3-juego", "Desinstalar: Juego Raro", tipo="ButtonControl")
    if tiene_app("WindowsCalculator"):
        # El icono de una app de la Store no lleva ninguna ruta.
        icono_store("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", carpeta + r"\Calculadora.lnk")
        if not espera("De la Store", seg=300):
            raise Falta("las apps de la Store")
        toca("Inicio")
        time.sleep(1)
        pid = sin_permisos(fm)
        arrastra_de(lambda: ventanas(pid=pid), "Calculadora", "a4-store", "Desinstalar: Calculator", tipo="ButtonControl")
    # Con otro programa a medias: lo dice, y lo enseña al acabar.
    ficha("PuTTY")
    pid = sin_permisos(fm)
    arrastra_de(lambda: ventanas(pid=pid), "Notepad++", "a5-asistente", "Cerrar el aviso: Cuando acabes aquí, verás Notepad++")
    di("se ve:", [t for t, *_ in nodos() if t][:60])


def despeja():
    """Este Windows abre él solo una terminal encima de todo («hay que actualizar WSL»): se aparta."""
    def una(v, _):
        clase = win32gui.GetClassName(v)
        if win32gui.IsWindowVisible(v) and not win32gui.IsIconic(v) and (clase == "CASCADIA_HOSTING_WINDOW_CLASS" or clase == "ConsoleWindowClass" and "wsl" in win32gui.GetWindowText(v).lower()):
            di("apartada:", clase, repr(win32gui.GetWindowText(v)))
            win32gui.ShowWindow(v, win32con.SW_SHOWMINNOACTIVE)
    while True:
        try:
            win32gui.EnumWindows(una, None)
        except Exception:
            pass
        time.sleep(0.7)


def aparta():
    """Un Windows recién creado enseña encima de todo la pantalla de la privacidad: se cierra antes de empezar."""
    for n in ("WWAHost.exe", "UserOOBEBroker.exe", "CloudExperienceHostBroker.exe"):
        r = subprocess.run(["taskkill", "/F", "/IM", n], capture_output=True, text=True)
        if r.returncode == 0:
            di("cerrado:", n)
    time.sleep(3)
    # Detrás se queda abierto el menú Inicio.
    tecla(win32con.VK_ESCAPE)
    time.sleep(1)
    foto("00-escritorio")


FLUJO = sys.argv[3]
# Se llama casi como PuTTY: se enseña como dudosa, sin marcar.
DUDOSA = os.environ["APPDATA"] + r"\PuTTY copia de prueba"
ANTES = proteccion()
di("protección del sistema al empezar:", ANTES)
if PUNTO != "no":
    comprueba("la protección está como pide la prueba", ANTES[0] == {"si": "1", "apagado": "0"}[PUNTO])
threading.Thread(target=despeja, daemon=True).start()
aparta()
for n in ("Notepad++", "WinSCP", "PuTTY", "7-Zip"):
    di("instalado:", en_lista(n))
    os.makedirs(LOCAL + "\\" + n + r"\cache", exist_ok=True)
    open(LOCAL + "\\" + n + r"\cache\datos.bin", "w").write("x" * 3_000_000)
if FLUJO == "arrastrar":
    un_juego()
if FLUJO == "tanda":
    os.makedirs(DUDOSA, exist_ok=True)
    open(DUDOSA + r"\algo.bin", "w").write("x" * 1_000_000)
con = ["--target", icono_store("Clipchamp.Clipchamp_yxz26nhyzhsrt!App", ICONO)] if FLUJO == "tienda" else []
p, h = abrir(TEMA, "es", *con)
time.sleep(8)
toca("Programas")
time.sleep(2)
try:
    {"uno": uno, "ventana": ventana, "tanda": tanda, "tienda": tienda, "arrastrar": arrastrar}[FLUJO]()
except Falta as e:
    comprueba(f"no se pudo seguir: {e}", False)
    foto("parado")
    di("se ve:", [t for t, *_ in nodos() if t][:80])
comprueba("Raíz sigue abierta", p.poll() is None)
p.kill()
di("RESUMEN:", len(MAL), "mal", MAL)
sys.exit(1 if MAL else 0)

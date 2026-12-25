#!/usr/bin/env python3
"""Hace las imágenes de docs/img con la demo: cada página en español e inglés, en claro y en oscuro,
y la animación de cabecera.

    cargo build --release -p raiz-gui
    python3 tools/capturas/capturas.py [--bin target/release/raiz] [--solo home,demo] [--idioma es] [--tema dark]

Hace falta Linux con Xvfb, xdotool, ImageMagick, ffmpeg, gcc y Pillow.
"""
import argparse, glob, json, os, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

from PIL import Image, ImageDraw, ImageFilter, ImageFont

RAIZ = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ASSETS = os.path.join(RAIZ, "crates/raiz-gui/assets")
X2 = 2  # Todo se dibuja al doble, para pantallas nítidas.
TEMAS = {"light": ("#E0E7D8", "#1E281A"), "dark": ("#18120E", "#F3EADB")}  # Palette::panel y ::text
PAGINAS = {"home": 7, "programs": 6, "details": 6, "cleanup": 7, "startup": 6, "history": 8, "wizard": 9, "batch": 7}
VENTANA = (1120, 720)
DEMO_VENTANA = (1040, 660)
DEMO_SEGUNDOS = 11.5
DEMO_FPS = 20
LENTO = 5  # Cuántas veces más despacio va el reloj mientras se graba.


class Pantalla:
    """Un Xvfb con Raíz abierta en una vista concreta de la demo."""

    def __init__(self, binario, vista, idioma, tema, ancho, alto, programa="Firefox", lento=1, preload=None):
        self.dir = tempfile.mkdtemp(prefix="raiz-captura-")
        self.ancho, self.alto = ancho * X2, alto * X2
        os.makedirs(self.dir + "/raiz")
        with open(self.dir + "/raiz/settings.json", "w") as f:
            json.dump({"theme": tema, "language": idioma, "text_size": "normal", "motion": "on", "check_updates": False}, f)
        r, w = os.pipe()
        self.x = subprocess.Popen(["Xvfb", "-displayfd", str(w), "-screen", "0", f"{self.ancho + 40}x{self.alto + 40}x24", "-nolisten", "tcp"], pass_fds=[w], stderr=subprocess.DEVNULL)
        os.close(w)
        with os.fdopen(r) as f:
            pantalla = f.readline().strip()
        self.env = {**os.environ, "DISPLAY": ":" + pantalla, "XDG_CONFIG_HOME": self.dir, "WINIT_X11_SCALE_FACTOR": str(X2), "LIBGL_ALWAYS_SOFTWARE": "1", "RAIZ_SCREENSHOT_VIEW": vista, "RAIZ_SCREENSHOT_PROGRAM": programa}
        self.env.pop("WAYLAND_DISPLAY", None)
        extra = {"LENTO": str(lento), "LD_PRELOAD": preload} if preload else {}
        self.p = subprocess.Popen([binario, "--demo"], env={**self.env, **extra}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.inicio = time.time()
        for _ in range(200):
            v = self.xdo("search", "--onlyvisible", "--name", "Ra").split()
            if v:
                break
            time.sleep(0.05)
        else:
            raise SystemExit("la ventana no se abre")
        self.xdo("windowsize", v[0], str(self.ancho), str(self.alto), "windowmove", v[0], "0", "0", "windowfocus", v[0])
        self.fuera()

    def xdo(self, *a):
        return subprocess.run(["xdotool", *a], env=self.env, capture_output=True, text=True).stdout

    def fuera(self):
        self.xdo("mousemove", str(self.ancho + 30), str(self.alto + 30))

    def clic(self, x, y):
        self.xdo("mousemove", str(x * X2), str(y * X2), "sleep", "0.1", "click", "1", "sleep", "0.05")
        self.fuera()

    def foto(self, salida):
        subprocess.run(["import", "-window", "root", "-crop", f"{self.ancho}x{self.alto}+0+0", "+repage", salida], env=self.env, check=True)

    def cerrar(self):
        self.p.kill()
        self.p.wait()
        self.x.terminate()
        self.x.wait()
        shutil.rmtree(self.dir, ignore_errors=True)


class Marco:
    """La ventana como se ve en Windows 11: barra de título, esquinas y sombra."""

    def __init__(self, ancho, alto, tema):
        fondo, tinta = TEMAS[tema]
        self.barra, radio, self.aire = 32 * X2, 9 * X2, 26 * X2
        self.w, self.h = ancho, alto + self.barra
        self.lienzo = (self.w + 2 * self.aire, self.h + 2 * self.aire)
        self.mascara = Image.new("L", (self.w * 2, self.h * 2), 0)
        ImageDraw.Draw(self.mascara).rounded_rectangle((0, 0, self.w * 2 - 1, self.h * 2 - 1), radio * 2, fill=255)
        self.mascara = self.mascara.resize((self.w, self.h), Image.LANCZOS)
        sombra = Image.new("L", self.lienzo, 0)
        ImageDraw.Draw(sombra).rounded_rectangle((self.aire + 6, self.aire + 14, self.aire + self.w - 6, self.aire + self.h + 8), radio, fill=120)
        self.base = Image.new("RGBA", self.lienzo, (0, 0, 0, 0))
        self.base.putalpha(sombra.filter(ImageFilter.GaussianBlur(9 * X2)))
        borde = Image.new("L", self.lienzo, 0)
        ImageDraw.Draw(borde).rounded_rectangle((self.aire - 1, self.aire - 1, self.aire + self.w, self.aire + self.h), radio + 1, fill=70)
        self.base = Image.composite(Image.new("RGBA", self.lienzo, (0, 0, 0, 90)), self.base, borde)
        self.titulo = Image.new("RGB", (self.w, self.barra), fondo)
        d = ImageDraw.Draw(self.titulo)
        icono = Image.open(ASSETS + "/raiz.png").convert("RGBA").resize((16 * X2, 16 * X2), Image.LANCZOS)
        self.titulo.paste(icono, (10 * X2, 8 * X2), icono)
        d.text((34 * X2, self.barra // 2), "Raíz", font=ImageFont.truetype(ASSETS + "/fonts/Figtree_400Regular.ttf", 12 * X2), fill=tinta, anchor="lm")
        y, m = self.barra // 2, 5 * X2
        x = self.w - 23 * X2
        d.line((x - m, y - m, x + m, y + m), fill=tinta, width=X2)
        d.line((x - m, y + m, x + m, y - m), fill=tinta, width=X2)
        x -= 46 * X2
        d.rounded_rectangle((x - m, y - m, x + m, y + m), 2 * X2, outline=tinta, width=X2)
        x -= 46 * X2
        d.line((x - m, y, x + m, y), fill=tinta, width=X2)

    def poner(self, imagen, ancho):
        ventana = Image.new("RGB", (self.w, self.h))
        ventana.paste(self.titulo, (0, 0))
        ventana.paste(imagen.convert("RGB"), (0, self.barra))
        lienzo = self.base.copy()
        lienzo.paste(ventana, (self.aire, self.aire), self.mascara)
        return lienzo.resize((ancho, round(lienzo.height * ancho / lienzo.width)), Image.LANCZOS)


def pagina(o, nombre, idioma, tema):
    s = Pantalla(o.bin, nombre, idioma, tema, *VENTANA)
    try:
        time.sleep(PAGINAS[nombre])
        png = s.dir + "/foto.png"
        s.foto(png)
        im = Marco(s.ancho, s.alto, tema).poner(Image.open(png), 1800)
    finally:
        s.cerrar()
    salida = f"{o.salida}/{idioma}/{nombre}-{tema}.webp"
    im.save(salida, quality=86, method=6)
    return salida


def demo(o, idioma, tema):
    """De «Preparar» a la planta arrancada, con el reloj lento."""
    s = Pantalla(o.bin, "wizard-prepare", idioma, tema, *DEMO_VENTANA, lento=LENTO, preload=o.lento)
    trabajo = tempfile.mkdtemp(prefix="raiz-demo-")
    try:
        time.sleep(1.2 * LENTO)
        t0 = time.time()
        graba = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "x11grab", "-framerate", str(DEMO_FPS / LENTO), "-draw_mouse", "0", "-video_size", f"{s.ancho}x{s.alto}", "-i", s.env["DISPLAY"], "-t", str(DEMO_SEGUNDOS * LENTO), "-c:v", "libx264", "-qp", "0", "-preset", "ultrafast", trabajo + "/v.mkv"], env=s.env)
        for cuando, x, y in o.plan:
            time.sleep(max(0, t0 + cuando * LENTO - time.time()))
            s.clic(x, y)
        graba.wait()
    finally:
        s.cerrar()
    subprocess.run(["ffmpeg", "-loglevel", "error", "-i", trabajo + "/v.mkv", trabajo + "/%04d.png"], check=True)
    marco = Marco(s.ancho, s.alto, tema)
    fotos = [marco.poner(Image.open(f), 1600) for f in sorted(glob.glob(trabajo + "/*.png"))]
    shutil.rmtree(trabajo, ignore_errors=True)
    # Lo que no cambia se queda en un solo fotograma más largo; el último dura más, para leerlo.
    cuadros, tiempos = [], []
    for f in fotos:
        if cuadros and cuadros[-1].tobytes() == f.tobytes():
            tiempos[-1] += 1000 // DEMO_FPS
        else:
            cuadros.append(f)
            tiempos.append(1000 // DEMO_FPS)
    tiempos[-1] += 2500
    salida = f"{o.salida}/{idioma}/demo-{tema}.webp"
    cuadros[0].save(salida, save_all=True, append_images=cuadros[1:], duration=tiempos, loop=0, quality=72, method=4, minimize_size=True)
    return salida


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--bin", default=RAIZ + "/target/release/raiz")
    a.add_argument("--salida", default=RAIZ + "/docs/img")
    a.add_argument("--solo", default="demo,home,programs,cleanup,startup,history")
    a.add_argument("--idioma", default="es,en")
    a.add_argument("--tema", default="light,dark")
    a.add_argument("--plan", default="1.6:521,623 8.2:521,623", help="clics de la animación: segundo:x,y")
    a.add_argument("--a-la-vez", type=int, default=2)
    o = a.parse_args()
    o.plan = [(float(t), *map(int, xy.split(","))) for t, xy in (p.split(":") for p in o.plan.split())]
    so = tempfile.mkdtemp(prefix="raiz-lento-")
    o.lento = so + "/lento.so"
    subprocess.run(["gcc", "-shared", "-fPIC", "-O2", "-o", o.lento, os.path.dirname(os.path.abspath(__file__)) + "/lento.c", "-ldl"], check=True)
    with ThreadPoolExecutor(o.a_la_vez) as hilos:
        tareas = []
        for idioma in o.idioma.split(","):
            os.makedirs(f"{o.salida}/{idioma}", exist_ok=True)
            for tema in o.tema.split(","):
                for n in o.solo.split(","):
                    tareas.append(hilos.submit(demo, o, idioma, tema) if n == "demo" else hilos.submit(pagina, o, n, idioma, tema))
        for t in tareas:
            f = t.result()
            print(f"{os.path.relpath(f, RAIZ)}  {os.path.getsize(f) // 1024} KB", flush=True)
    shutil.rmtree(so, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())

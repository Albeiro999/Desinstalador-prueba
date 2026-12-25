#!/usr/bin/env python3
"""Prepara las fuentes que lleva dentro raiz.exe.

Recorta cada fuente a los caracteres que la interfaz necesita y genera `icons.rs` con los
iconos de Phosphor que se usan. Solo hace falta volver a ejecutarlo para añadir iconos.

    pip install fonttools brotli
    npm pack @expo-google-fonts/bricolage-grotesque @expo-google-fonts/figtree \
             @expo-google-fonts/jetbrains-mono @phosphor-icons/web
    python3 tools/fuentes.py <carpeta con los paquetes extraídos>
"""

import re
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

RAIZ = Path(__file__).resolve().parent.parent
DESTINO = RAIZ / "crates/raiz-gui/assets/fonts"
ICONOS_RS = RAIZ / "crates/raiz-gui/src/icons.rs"

# Latín básico, suplemento y extendido A/B, vietnamita, puntuación, flechas y símbolos sueltos.
LATIN = "U+0020-007E,U+00A0-024F,U+0259,U+02BB-02DC,U+1E00-1EFF,U+2010-2027,U+2030-203A,U+2044,U+2070-209C,U+20AC,U+2116,U+2122,U+2190-2193,U+2212,U+2248,U+2260,U+2264,U+2265"

ICONOS = """
plant house list-bullets broom power clock-counter-clockwise gear-six magnifying-glass x check caret-down caret-up
caret-right caret-left arrow-square-out folder-open copy trash arrow-counter-clockwise warning warning-circle info
shield-check crosshair leaf files file folder key database link timer calendar-blank hard-drives cube package
storefront lightning skip-forward stop download-simple globe browser browsers sun moon translate keyboard command
dots-three funnel bell eye fingerprint footprints tree-structure ghost game-controller memory scroll users user lock
arrow-right arrow-left arrow-up arrow-down plus minus check-circle x-circle recycle shovel wrench prohibit puzzle-piece
app-window sparkle cursor-click arrows-clockwise terminal-window stack path monitor rocket-launch gear signpost bug
hand-heart question github-logo list sliders-horizontal seal-check heart image text-aa wind
""".split()


def recorta(origen: Path, destino: Path, unicodes: str) -> None:
    opciones = subset.Options()
    opciones.layout_features = ["kern", "liga", "calt", "ccmp", "locl", "mark", "mkmk", "tnum", "lnum"]
    opciones.name_IDs = ["*"]
    opciones.notdef_outline = True
    opciones.hinting = True
    opciones.glyph_names = False
    fuente = subset.load_font(str(origen), opciones)
    s = subset.Subsetter(opciones)
    s.populate(unicodes=subset.parse_unicodes(unicodes))
    s.subset(fuente)
    subset.save_font(fuente, str(destino), opciones)
    print(f"{destino.name}: {origen.stat().st_size // 1024} KB -> {destino.stat().st_size // 1024} KB")


def busca(base: Path, nombre: str) -> Path:
    hallados = sorted(base.rglob(nombre))
    if not hallados:
        sys.exit(f"No encuentro {nombre} en {base}")
    return hallados[0]


def codigos(css: Path) -> dict[str, int]:
    texto = css.read_text(encoding="utf-8")
    return {n: int(c, 16) for n, c in re.findall(r"\.ph(?:-fill)?\.ph-([a-z0-9-]+):before\s*{\s*content:\s*\"\\([0-9a-f]+)\"", texto)}


def main() -> None:
    base = Path(sys.argv[1])
    DESTINO.mkdir(parents=True, exist_ok=True)
    for nombre in [
        "BricolageGrotesque_600SemiBold.ttf",
        "Figtree_400Regular.ttf",
        "Figtree_600SemiBold.ttf",
        "JetBrainsMono_400Regular.ttf",
    ]:
        recorta(busca(base, nombre), DESTINO / nombre, LATIN)

    regular, relleno = busca(base, "Phosphor.ttf"), busca(base, "Phosphor-Fill.ttf")
    cod_r, cod_f = codigos(regular.parent / "style.css"), codigos(relleno.parent / "style.css")
    faltan = [i for i in ICONOS if i not in cod_r or i not in cod_f]
    if faltan:
        sys.exit(f"Iconos que no existen: {faltan}")
    recorta(regular, DESTINO / "Phosphor-Regular.ttf", ",".join(f"U+{cod_r[i]:04X}" for i in ICONOS))
    recorta(relleno, DESTINO / "Phosphor-Fill.ttf", ",".join(f"U+{cod_f[i]:04X}" for i in ICONOS))
    distintos = [i for i in ICONOS if cod_r[i] != cod_f[i]]
    if distintos:
        sys.exit(f"El código cambia entre contorno y relleno: {distintos}")

    lineas = [
        "//! Iconos (Phosphor, licencia MIT). Generado por `tools/fuentes.py`: no editar a mano.",
        "",
        "#![allow(dead_code)]",
        "",
    ]
    for i in sorted(set(ICONOS)):
        lineas.append(f"pub const {i.upper().replace('-', '_')}: &str = \"\\u{{{cod_r[i]:x}}}\";")
    ICONOS_RS.write_text("\n".join(lineas) + "\n", encoding="utf-8")
    print(f"icons.rs: {len(set(ICONOS))} iconos")

    for paquete, archivo in [
        ("bricolage-grotesque", "BricolageGrotesque"),
        ("figtree", "Figtree"),
        ("jetbrains-mono", "JetBrainsMono"),
        ("phosphor-icons-web", "Phosphor"),
    ]:
        print(paquete, [p.name for d in base.glob(f"*{paquete}*") for p in d.glob("*") if "LICEN" in p.name.upper()])


if __name__ == "__main__":
    main()

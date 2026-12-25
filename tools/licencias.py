#!/usr/bin/env python3
"""Genera LICENCIAS-DE-TERCEROS.txt con lo que va dentro de raiz.exe y raiz-cli.exe.

    python3 tools/licencias.py          escribe el archivo
    python3 tools/licencias.py --check  solo comprueba que está al día
"""

import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
SALIDA = RAIZ / "LICENCIAS-DE-TERCEROS.txt"
LETRAS = RAIZ / "crates/raiz-gui/assets/fonts"

PERMITIDAS = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "BSL-1.0", "CC0-1.0", "0BSD", "Unlicense", "MIT-0", "OFL-1.1", "CDLA-Permissive-2.0", "MPL-2.0"}
# La letra Ubuntu que egui lleva dentro: deja repartirla con el programa, pero solo se acepta en este paquete.
EXCEPCIONES = {"epaint_default_fonts": {"Ubuntu-font-1.0"}}
NOMBRES = re.compile(r"(licen[sc]e|copying|notice|unlicense)", re.IGNORECASE)

FUENTES = [
    ("Bricolage Grotesque", "OFL-1.1", "https://github.com/ateliertriay/bricolage", "BricolageGrotesque-OFL.txt"),
    ("Figtree", "OFL-1.1", "https://github.com/erikdkennedy/figtree", "Figtree-OFL.txt"),
    ("JetBrains Mono", "OFL-1.1", "https://github.com/JetBrains/JetBrainsMono", "JetBrainsMono-OFL.txt"),
    ("Phosphor Icons", "MIT", "https://phosphoricons.com", "Phosphor-MIT.txt"),
]

CABECERA = """LICENCIAS DE TERCEROS / THIRD-PARTY LICENSES

Raíz lleva dentro código, letras e iconos de otras personas. Aquí están sus licencias.
Raíz includes code, fonts and icons made by other people. These are their licenses.
"""


def permitida(expresion: str, validas: set[str]) -> bool:
    """Con OR basta una parte; con AND hacen falta todas."""
    piezas = re.findall(r"\(|\)|[^\s()]+", expresion.replace("/", " OR "))

    def alternativas() -> bool:
        vale = todas()
        while piezas and piezas[0] == "OR":
            piezas.pop(0)
            vale = todas() or vale
        return vale

    def todas() -> bool:
        vale = una()
        while piezas and piezas[0] == "AND":
            piezas.pop(0)
            vale = una() and vale
        return vale

    def una() -> bool:
        pieza = piezas.pop(0)
        if pieza == "(":
            vale = alternativas()
            piezas.pop(0)
            return vale
        if piezas and piezas[0] == "WITH":  # una excepción solo da más permisos
            del piezas[:2]
        return pieza in validas

    return bool(piezas) and alternativas()


def paquetes() -> list[dict]:
    """Los paquetes ajenos a los que se llega desde los dos programas por dependencias normales."""
    orden = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"]
    meta = json.loads(subprocess.run(orden, cwd=RAIZ, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout)
    todos = {p["id"]: p for p in meta["packages"]}
    nodos = {n["id"]: n for n in meta["resolve"]["nodes"]}
    vistos, pendientes = {}, list(meta["workspace_members"])
    while pendientes:
        i = pendientes.pop()
        # Las macros solo se usan al compilar: ni ellas ni lo que usan va en el .exe.
        if i in vistos or any("proc-macro" in t["kind"] for t in todos[i]["targets"]):
            continue
        vistos[i] = todos[i]
        pendientes += [d["pkg"] for d in nodos[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((p for p in vistos.values() if p["source"]), key=lambda p: (p["name"], p["version"]))


def lee(ruta: Path) -> str:
    texto = ruta.read_text(encoding="utf-8-sig", errors="replace")
    return "\n".join(linea.rstrip() for linea in texto.split("\n")).strip("\n")


def archivos(p: dict) -> list[Path]:
    base = Path(p["manifest_path"]).parent
    hallados = {f for f in base.rglob("*") if f.is_file() and NOMBRES.match(f.name)}
    if p["license_file"]:
        hallados.add(base / p["license_file"])
    if p["name"] == "epaint_default_fonts":
        hallados.update(base.glob("fonts/*.txt"))
    # Si se puede elegir, no usamos la GPL: su texto solo confundiría.
    return sorted((f for f in hallados if "GPL" not in f.name), key=lambda f: f.relative_to(base).as_posix())


def estandar(textos: list[str]) -> dict[str, str]:
    """El texto general de cada licencia, sacado de lo que traen otros paquetes."""
    marcas = {"Apache-2.0": ("Apache License", "END OF TERMS AND CONDITIONS"), "BSL-1.0": ("Boost Software License",), "MIT": ("Permission is hereby granted, free of charge",)}
    salida = {}
    for nombre, marca in marcas.items():
        validos = Counter(t for t in textos if all(m in t for m in marca) and len(t) < 15000)
        if nombre == "MIT":  # sin el nombre del autor de otro paquete
            validos = Counter(t[t.index(marca[0]):] for t in validos.elements())
        if validos:
            salida[nombre] = min(validos, key=lambda t: (-validos[t], t))
    return salida


def genera() -> str:
    lista = paquetes()
    malas = [f"  {p['name']} {p['version']}: {p['license']}" for p in lista if not permitida(p["license"] or "", PERMITIDAS | EXCEPCIONES.get(p["name"], set()))]
    malas += [f"  {n}: {lic}" for n, lic, _, _ in FUENTES if not permitida(lic, PERMITIDAS)]
    if malas:
        sys.exit("Licencias que no están en la lista de permitidas:\n" + "\n".join(malas))

    indice, grupos, sin_archivo, textos = [], {}, [], []

    def apunta(quien: str, texto: str) -> None:
        # Dos textos que solo difieren en espacios o saltos de línea son el mismo.
        grupos.setdefault(" ".join(texto.split()), (texto, []))[1].append(quien)

    for nombre, lic, enlace, archivo in FUENTES:
        indice.append(f"{nombre} - {lic} - {enlace}")
        apunta(nombre, lee(LETRAS / archivo))
    for p in lista:
        quien = f"{p['name']} {p['version']}"
        indice.append(f"{quien} - {p['license']} - {p['repository'] or p['homepage'] or 'https://crates.io/crates/' + p['name']}")
        propios = archivos(p)
        for f in propios:
            textos.append(lee(f))
            apunta(quien, textos[-1])
        if not propios:
            sin_archivo.append((quien, p["license"]))
    # La biblioteca estándar va dentro de los .exe pero cargo no la lista.
    rust = "Biblioteca estándar de Rust / Rust standard library"
    indice.append(f"{rust} - MIT OR Apache-2.0 - https://github.com/rust-lang/rust")
    sin_archivo.append((rust, "MIT OR Apache-2.0"))

    comunes = estandar(textos)
    for quien, lic in sin_archivo:
        ids = re.findall(r"[A-Za-z0-9.-]+", lic)
        # Si se puede elegir, con un texto basta; si hay AND, van todos.
        elegidos = [i for i in comunes if i in ids]
        for i in elegidos if "AND" in ids else elegidos[:1]:
            apunta(quien, comunes[i])

    raya = "=" * 78
    partes = [CABECERA, raya, "COMPONENTES / COMPONENTS", raya, *indice, "", raya, "TEXTOS / TEXTS", raya]
    for texto, quienes in grupos.values():
        partes += ["", "-" * 78, "Para / For: " + ", ".join(dict.fromkeys(quienes)), "-" * 78, "", texto]
    return "\n".join(partes) + "\n"


def main() -> None:
    texto = genera()
    if "--check" not in sys.argv[1:]:
        SALIDA.write_text(texto, encoding="utf-8", newline="\n")
    elif not SALIDA.exists() or SALIDA.read_text(encoding="utf-8") != texto:
        sys.exit(f"{SALIDA.name} no está al día. Ejecuta: python3 tools/licencias.py")


if __name__ == "__main__":
    main()

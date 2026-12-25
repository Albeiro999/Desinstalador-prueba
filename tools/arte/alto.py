"""Dibujo alto del instalador: el brote del icono con todas sus raíces. En claro y en oscuro."""
import math, random, sys
from dibujo import ribbon, bez, leaf

W, H, G = 534, 1022, 452          # tamaño y altura de la tierra
LIGHT = dict(sky=("#FAFBEC", "#CDE49C"), halo=("#FFFFFF", .9), soil=("#83583A", "#5B3B27", "#33211A"), line="#3B2618", grass=("#5E9E2C", "#78B53A"), layer="#F3D9A4", pebble="#A98160", root=("#EFD9AE", "#FFF6DF"))
DARK = dict(sky=("#15160F", "#2E3A1D"), halo=("#A9D05A", .30), soil=("#5C3D29", "#40291C", "#1F140E"), line="#1C120C", grass=("#4C8324", "#649C31"), layer="#E3C48C", pebble="#7D5C43", root=("#E2C894", "#FBEFD2"))

def ground(x):
    return G + 9 * math.sin(x / 95 + 0.6) - 16 * math.exp(-((x - W / 2) / 92) ** 2)

def roots(rng):
    """Raíz principal y ramas, cada vez más finas. Devuelve (puntos, grosor al empezar, al acabar)."""
    out = []
    def grow(start, angle, length, width, level, turn=1):
        pts, (x, y), a = [start], start, angle
        n = max(8, int(length / 9))
        for i in range(n):
            t = i / n
            # Tira hacia abajo, con un vaivén suave.
            a += (math.pi / 2 - a) * (.055 if level else .03) + rng.uniform(-.13, .13)
            x += math.cos(a) * length / n; y += math.sin(a) * length / n
            pts.append((x, y))
        out.append((pts, width, max(2.3, width * .20)))
        if level >= 3: return
        sides = [5, 3, 2][level]
        for i in range(sides):
            at = int(n * (.10 + .80 * (i + rng.uniform(.1, .7)) / sides)); side = turn if i % 2 else -turn
            left = 1 - at / n
            grow(pts[at], math.pi / 2 - side * rng.uniform(.75, 1.2), length * (.34 + .34 * left) * rng.uniform(.85, 1.1), width * (.36 + .26 * left), level + 1, side)
    grow((W / 2, G - 9), math.pi / 2, 505, 26, 0)
    for side in (-1, 1):
        grow((W / 2 + side * 3, G + 14), math.pi / 2 - side * .95, 385 if side < 0 else 360, 16, 1, side)
    return out

def svg(c, seed=11):
    rng = random.Random(seed); out = []; add = out.append
    stops = lambda cs: "".join(f'<stop offset="{i/(len(cs)-1)}" stop-color="{v}"/>' for i, v in enumerate(cs))
    add(f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><defs>')
    add(f'<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">{stops(c["sky"])}</linearGradient><linearGradient id="soil" x1="0" y1="0" x2="0" y2="1">{stops(c["soil"])}</linearGradient>')
    add(f'<linearGradient id="root" x1="0" y1="0" x2="0" y2="1">{stops(c["root"])}</linearGradient>')
    # El tallo se vuelve raíz poco a poco al entrar en la tierra.
    add(f'<linearGradient id="stem" gradientUnits="userSpaceOnUse" x1="0" y1="{G - 34}" x2="0" y2="{G + 1}"><stop offset="0" stop-color="#4B8424"/><stop offset="1" stop-color="{c["root"][0][1] if isinstance(c["root"][0], tuple) else c["root"][0]}"/></linearGradient>')
    add('<linearGradient id="l1" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#5E9E2C"/><stop offset="1" stop-color="#93CC4B"/></linearGradient><linearGradient id="d1" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#2F6A1B"/><stop offset="1" stop-color="#4F9029"/></linearGradient>')
    add('<linearGradient id="l2" x1="1" y1="1" x2="0" y2="0"><stop offset="0" stop-color="#5E9E2C"/><stop offset="1" stop-color="#8AC544"/></linearGradient><linearGradient id="d2" x1="1" y1="1" x2="0" y2="0"><stop offset="0" stop-color="#2F6A1B"/><stop offset="1" stop-color="#478726"/></linearGradient>')
    add(f'<radialGradient id="halo"><stop offset="0" stop-color="{c["halo"][0]}" stop-opacity="{c["halo"][1]}"/><stop offset="1" stop-color="{c["halo"][0]}" stop-opacity="0"/></radialGradient>')
    add('<radialGradient id="glow"><stop offset="0" stop-color="#F3D9A4" stop-opacity=".26"/><stop offset="1" stop-color="#F3D9A4" stop-opacity="0"/></radialGradient></defs>')
    add(f'<rect width="{W}" height="{G+40}" fill="url(#sky)"/><ellipse cx="{W/2}" cy="250" rx="300" ry="270" fill="url(#halo)"/>')
    line = [(x, ground(x)) for x in range(-6, W + 7, 6)]
    path = "M" + " L".join(f"{x},{y:.1f}" for x, y in line)
    # Hierba, detrás del borde de la tierra.
    for x in range(-4, W + 4, 5):
        if abs(x - W / 2) < 16: continue
        h = rng.uniform(5, 19); lean = rng.uniform(-7, 7); x += rng.uniform(-2, 2); y = ground(x) + 5
        add(f'<path d="{ribbon(bez((x, y), (x, y - h * .5), (x + lean * .4, y - h * .8), (x + lean, y - h), 6), 3.4, .6)}" fill="{rng.choice(c["grass"])}"/>')
    add(f'<path d="{path} L{W+6},{H} L-6,{H} Z" fill="url(#soil)"/><path d="{path}" fill="none" stroke="{c["line"]}" stroke-opacity=".6" stroke-width="5"/>')
    add(f'<ellipse cx="{W/2}" cy="{G+190}" rx="250" ry="250" fill="url(#glow)"/>')
    for y, amp in ((G + 170, 9), (G + 370, 12)):
        pts = [(x, y + amp * math.sin(x / 88 + y) + 4 * math.sin(x / 31 + y)) for x in range(-6, W + 7, 8)]
        add('<path d="M' + " L".join(f"{x},{v:.1f}" for x, v in pts) + f'" fill="none" stroke="{c["layer"]}" stroke-opacity=".20" stroke-width="3"/>')
    for _ in range(26):
        x, y, r = rng.uniform(8, W - 8), rng.uniform(G + 40, H - 14), rng.uniform(2.2, 8)
        add(f'<ellipse cx="{x:.0f}" cy="{y:.0f}" rx="{r:.1f}" ry="{r*.7:.1f}" transform="rotate({rng.uniform(-30,30):.0f} {x:.0f} {y:.0f})" fill="{c["pebble"]}" fill-opacity="{rng.uniform(.25,.6):.2f}"/>')
    for pts, w0, w1 in sorted(roots(rng), key=lambda r: r[1]):
        add(f'<path d="{ribbon(pts, w0, w1)}" fill="url(#root)"/>')
    # Brote: el del icono, más grande.
    k, cx, base = 1.95, W / 2, G - 6
    P = lambda x, y: (cx + (x - 128) * k, base + (y - 134) * k)
    add(f'<path d="{ribbon(bez(P(128, 138), P(128, 116), P(132, 92), P(127, 62), 40), 26, 15)}" fill="url(#stem)"/>')
    for n, (root, tip, bend, fat) in enumerate([(P(126, 64), P(219, -6), .10, .265), (P(129, 72), P(40, 22), -.10, .27)], 1):
        up, down, mid = leaf(root, tip, bend, fat)
        if n == 2: up, down = down, up
        add(f'<path d="{down}" fill="url(#d{n})"/><path d="{up}" fill="url(#l{n})"/><path d="M' + " L".join(f"{x:.1f},{y:.1f}" for x, y in mid[2:34]) + '" fill="none" stroke="#EAF5C6" stroke-opacity=".55" stroke-width="3.4" stroke-linecap="round"/>')
    add("</svg>")
    return "\n".join(out)

if __name__ == "__main__":
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else 11
    open(f"{sys.argv[1]}/claro.svg", "w").write(svg(LIGHT, seed)); open(f"{sys.argv[1]}/oscuro.svg", "w").write(svg(DARK, seed))

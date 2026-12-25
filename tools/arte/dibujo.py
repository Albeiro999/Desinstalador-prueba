"""Icono de Raíz: un brote con sus raíces a la vista. Tres niveles de detalle según el tamaño."""
import math

def ribbon(pts, w0, w1):
    """Contorno de un trazo que se afina."""
    n = len(pts); left, right = [], []
    for i, (x, y) in enumerate(pts):
        a = pts[max(i - 1, 0)]; b = pts[min(i + 1, n - 1)]
        dx, dy = b[0] - a[0], b[1] - a[1]; l = math.hypot(dx, dy) or 1
        w = (w0 + (w1 - w0) * (i / (n - 1)) ** 0.85) / 2
        left.append((x - dy / l * w, y + dx / l * w)); right.append((x + dy / l * w, y - dx / l * w))
    end = pts[-1]
    d = "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in left)
    d += f" A{w1/2:.2f},{w1/2:.2f} 0 0 0 {right[-1][0]:.2f},{right[-1][1]:.2f} L"
    return d + " L".join(f"{x:.2f},{y:.2f}" for x, y in reversed(right)) + " Z"

def bez(p0, p1, p2, p3, n=28):
    out = []
    for i in range(n + 1):
        t = i / n; u = 1 - t
        out.append(tuple(u**3 * p0[k] + 3*u*u*t * p1[k] + 3*u*t*t * p2[k] + t**3 * p3[k] for k in (0, 1)))
    return out

def leaf(root, tip, bend, fat):
    """Hoja en dos mitades: (mitad de arriba, mitad de abajo, nervio)."""
    (x0, y0), (x1, y1) = root, tip
    dx, dy = x1 - x0, y1 - y0; l = math.hypot(dx, dy); ux, uy = dx / l, dy / l; px, py = -uy, ux
    mid, a, b = [], [], []
    n = 40
    for i in range(n + 1):
        t = i / n
        cx = x0 + dx * t + px * bend * l * math.sin(math.pi * t); cy = y0 + dy * t + py * bend * l * math.sin(math.pi * t)
        h = fat * l * (math.sin(math.pi * t ** 0.72)) ** 0.92
        mid.append((cx, cy)); a.append((cx - px * h, cy - py * h)); b.append((cx + px * h, cy + py * h))
    path = lambda pts: "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in pts) + " Z"
    return path(a + mid[::-1]), path(b + mid[::-1]), mid

def svg(size):
    small, medium = size <= 24, 24 < size <= 48
    m = 0 if small else (5 if medium else 9)           # margen
    r = 52 if small else 56                             # esquinas
    g = 146 if small else 142                           # altura de la tierra
    k = 1.95 if size <= 16 else 1.7 if small else (1.25 if medium else 1.0)    # grosor
    out = []
    add = out.append
    add(f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 256 256">')
    add('''<defs>
<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#FBFCEB"/><stop offset="0.55" stop-color="#D3E8A4"/></linearGradient>
<linearGradient id="soil" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#83583A"/><stop offset="0.5" stop-color="#5B3B27"/><stop offset="1" stop-color="#38241A"/></linearGradient>
<linearGradient id="root" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#EFD9AE"/><stop offset="1" stop-color="#FFF6DF"/></linearGradient>
<linearGradient id="l1" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#5E9E2C"/><stop offset="1" stop-color="#93CC4B"/></linearGradient>
<linearGradient id="d1" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#2F6A1B"/><stop offset="1" stop-color="#4F9029"/></linearGradient>
<linearGradient id="l2" x1="1" y1="1" x2="0" y2="0"><stop offset="0" stop-color="#5E9E2C"/><stop offset="1" stop-color="#8AC544"/></linearGradient>
<linearGradient id="d2" x1="1" y1="1" x2="0" y2="0"><stop offset="0" stop-color="#2F6A1B"/><stop offset="1" stop-color="#478726"/></linearGradient>
<linearGradient id="rim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".85"/><stop offset="0.5" stop-color="#fff" stop-opacity=".18"/><stop offset="1" stop-color="#fff" stop-opacity=".06"/></linearGradient>
<radialGradient id="glow" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#F3D9A4" stop-opacity=".34"/><stop offset="1" stop-color="#F3D9A4" stop-opacity="0"/></radialGradient>''')
    add(f'<clipPath id="tile"><rect x="{m}" y="{m}" width="{256-2*m}" height="{256-2*m}" rx="{r}"/></clipPath></defs>')
    add('<g clip-path="url(#tile)">')
    add('<rect width="256" height="256" fill="url(#sky)"/>')
    ground = f"M0,{g+7} C62,{g+5} 88,{g-8} 128,{g-8} C168,{g-8} 194,{g+5} 256,{g+7}"
    add(f'<path d="{ground} V256 H0 Z" fill="url(#soil)"/>')
    if not small:
        add(f'<path d="{ground}" fill="none" stroke="#3B2618" stroke-opacity=".55" stroke-width="{5 if medium else 4}"/>')
        add(f'<ellipse cx="128" cy="{g+42}" rx="104" ry="72" fill="url(#glow)"/>')
    if size >= 64:
        for x, y, rx, ry, a in [(36, 186, 6.5, 4.5, 14), (222, 176, 5, 3.6, -20), (206, 232, 6, 4.2, 8), (52, 236, 4.4, 3.2, -12), (160, 226, 3.4, 2.6, 0), (92, 178, 3, 2.3, 10)]:
            add(f'<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}" transform="rotate({a} {x} {y})" fill="#A98160" fill-opacity=".55"/>')
    # ---- Raíces
    top = g - 8
    roots = [([(128, top), (128, top + 34), (131, top + 62), (125, 240)], 17, 5), ([(128, top + 10), (108, top + 30), (74, top + 42), (55, 224)], 13, 4), ([(128, top + 10), (150, top + 30), (180, top + 40), (203, 216)], 13, 4)]
    if size >= 64:
        roots += [([(90, top + 46), (72, top + 52), (52, top + 52), (34, 206)], 6.5, 2.2), ([(129, top + 60), (112, top + 76), (100, top + 84), (90, 244)], 6.5, 2.2), ([(130, top + 54), (146, top + 70), (158, top + 80), (163, 242)], 6.5, 2.2), ([(172, top + 44), (192, top + 48), (208, top + 46), (226, 196)], 6.5, 2.2)]
    for pts, w0, w1 in roots:
        add(f'<path d="{ribbon(bez(*pts), w0 * k, w1 * k)}" fill="url(#root)"/>')
    # ---- Tallo y hojas
    add(f'<path d="{ribbon(bez((128, top + 4), (128, top - 14), (130, top - 24), (128, 99)), 13 * k, 9 * k)}" fill="#4B8424"/>')
    big = 1.0 if not small else 1.06
    for n, (root, tip, bend, fat) in enumerate([((126, 100), (126 + 97 * big, 100 - 72 * big), 0.10, 0.265), ((130, 104), (130 - 90 * big, 104 - 52 * big), -0.10, 0.27)], 1):
        up, down, mid = leaf(root, tip, bend, fat)
        if n == 2:
            up, down = down, up
        add(f'<path d="{down}" fill="url(#d{n})"/><path d="{up}" fill="url(#l{n})"/>')
        if size >= 64:
            add('<path d="M' + " L".join(f"{x:.2f},{y:.2f}" for x, y in mid[2:34]) + '" fill="none" stroke="#EAF5C6" stroke-opacity=".55" stroke-width="2" stroke-linecap="round"/>')
    add('</g>')
    if not small:
        w = 5 if medium else 3
        add(f'<rect x="{m+w/2}" y="{m+w/2}" width="{256-2*m-w}" height="{256-2*m-w}" rx="{r-w/2}" fill="none" stroke="url(#rim)" stroke-width="{w}"/>')
    add('</svg>')
    return "\n".join(out)

if __name__ == "__main__":
    import sys
    for s in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512]:
        open(f"{sys.argv[1]}/{s}.svg", "w").write(svg(s))

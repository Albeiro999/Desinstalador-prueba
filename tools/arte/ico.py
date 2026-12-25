"""Junta los PNG en un .ico: 256 en PNG y los demás en mapa de bits, como espera Windows."""
import io, struct, sys
from PIL import Image
d, out = sys.argv[1], sys.argv[2]
entries = []
for s in [16, 20, 24, 32, 40, 48, 64, 128, 256]:
    im = Image.open(f"{d}/{s}.png").convert("RGBA")
    if s == 256:
        b = io.BytesIO(); im.save(b, "PNG", optimize=True); data = b.getvalue()
    else:
        px = im.tobytes("raw", "BGRA"); rows = [px[i:i + s * 4] for i in range(0, len(px), s * 4)][::-1]
        line = (s + 31) // 32 * 4
        a = im.getchannel("A").tobytes(); mask = b""
        for y in range(s - 1, -1, -1):
            row = bytearray(line)
            for x in range(s):
                if a[y * s + x] < 128: row[x // 8] |= 0x80 >> (x % 8)
            mask += bytes(row)
        data = struct.pack("<IiiHHIIiiII", 40, s, s * 2, 1, 32, 0, len(px) + len(mask), 0, 0, 0, 0) + b"".join(rows) + mask
    entries.append((s, data))
head = struct.pack("<HHH", 0, 1, len(entries)); at = 6 + 16 * len(entries); body = b""
for s, data in entries:
    head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), at + len(body)); body += data
open(out, "wb").write(head + body)

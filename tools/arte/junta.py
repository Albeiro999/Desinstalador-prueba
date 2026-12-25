import glob, os, sys
from PIL import Image
d = sys.argv[1]
def small(s):
    im = Image.open(f"{d}/{s}@.png").convert("RGBA")
    # Con el alfa ya aplicado, para que el borde no se ensucie.
    return im.convert("RGBa").resize((s, s), Image.BOX if s <= 48 else Image.LANCZOS).convert("RGBA")
for s in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512]:
    small(s).save(f"{d}/{s}.png")
W = 1240; sheet = Image.new("RGB", (W, 620), (243, 243, 243))
from PIL import ImageDraw
ImageDraw.Draw(sheet).rectangle((0, 310, W, 620), fill=(32, 32, 32))
for row, y in ((0, 20), (1, 330)):
    x = 20
    im = Image.open(f"{d}/256.png"); sheet.paste(im, (x, y), im); x += 280
    for s in [128, 96, 64, 48, 40, 32, 24, 20, 16]:
        im = Image.open(f"{d}/{s}.png"); sheet.paste(im, (x, y), im); x += s + 14
    x = 300
    for s in [32, 24, 16]:
        im = Image.open(f"{d}/{s}.png").resize((s * 5 if s > 16 else s * 8,) * 2, Image.NEAREST); sheet.paste(im, (x, y + 134), im); x += im.width + 20
sheet.save(f"{d}/hoja.png")

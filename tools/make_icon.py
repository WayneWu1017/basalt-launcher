"""Draws the launcher's icon: an orange hexagon with a play triangle cut out, on a dark rounded square.

Original artwork (it is deliberately not Basalt's own mark; this project is unofficial). The palette
follows Basalt's web page so the app sits comfortably next to it.

    python tools/make_icon.py        # needs Pillow; rewrites icons/icon.ico and icons/icon.png
"""
import math
from pathlib import Path
from PIL import Image, ImageDraw

SIZE = 1024
BG = (14, 17, 20, 255)            # #0E1114
STOPS = [(0.0, (255, 197, 102)), (0.55, (242, 102, 43)), (1.0, (201, 70, 28))]  # amber -> ember -> deep ember
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def gradient(size):
    """Diagonal gradient image (top-left light, bottom-right dark)."""
    img = Image.new("RGBA", (size, size))
    px = img.load()
    for y in range(size):
        for x in range(size):
            t = (x + y) / (2 * (size - 1))
            for (t0, c0), (t1, c1) in zip(STOPS, STOPS[1:]):
                if t <= t1:
                    k = (t - t0) / (t1 - t0)
                    px[x, y] = tuple(round(a + (b - a) * k) for a, b in zip(c0, c1)) + (255,)
                    break
    return img


def hexagon(cx, cy, r):
    return [(cx + r * math.cos(math.radians(-90 + 60 * i)), cy + r * math.sin(math.radians(-90 + 60 * i))) for i in range(6)]


def render():
    img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    ImageDraw.Draw(img).rounded_rectangle([0, 0, SIZE - 1, SIZE - 1], radius=232, fill=BG)

    # hexagon, filled with the gradient through a mask
    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).polygon(hexagon(SIZE / 2, SIZE / 2, 372), fill=255)
    img.paste(gradient(SIZE), (0, 0), mask)

    # play triangle, cut out in the background colour; shifted right a little so it looks centred
    cx, cy = SIZE / 2 + 22, SIZE / 2
    ImageDraw.Draw(img).polygon([(cx - 112, cy - 168), (cx - 112, cy + 168), (cx + 178, cy)], fill=BG)
    return img


def main():
    out = Path(__file__).resolve().parent.parent / "icons"
    out.mkdir(exist_ok=True)
    big = render()
    big.resize((512, 512), Image.LANCZOS).save(out / "icon.png")
    big.save(out / "icon.ico", format="ICO", sizes=[(s, s) for s in ICO_SIZES])
    print("wrote", out / "icon.ico", "and", out / "icon.png")


if __name__ == "__main__":
    main()

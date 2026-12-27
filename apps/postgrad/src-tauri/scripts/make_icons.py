#!/usr/bin/env python3
"""Draws postgrad's source artwork: the app icon and the menu-bar template icon.

    python3 scripts/make_icons.py <output dir>

writes `app-icon.png` (1024x1024) and `tray-template.png` (44x44, black on
transparent, for macOS template rendering). The platform icon set in `icons/`
is then produced from the app icon with:

    bunx @tauri-apps/cli icon <output dir>/app-icon.png -o icons
"""

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

SCALE = 4  # supersampling factor for smooth edges

# A small knowledge graph: one hub and four satellites, on a 0..1 canvas.
NODES = {
    "hub": (0.50, 0.52, 0.090),
    "top": (0.33, 0.27, 0.058),
    "right": (0.76, 0.34, 0.066),
    "low": (0.68, 0.76, 0.052),
    "left": (0.25, 0.68, 0.070),
}
EDGES = [("hub", "top"), ("hub", "right"), ("hub", "low"), ("hub", "left"), ("top", "right"), ("left", "low")]


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def app_icon(size=1024):
    s = size * SCALE
    # macOS icon grid: the rounded square occupies ~80% of the canvas.
    margin = round(s * 0.098)
    box = (margin, margin, s - margin, s - margin)
    radius = round((s - 2 * margin) * 0.225)

    gradient = Image.new("RGB", (s, s))
    top, bottom = (36, 40, 62), (13, 15, 24)
    draw = ImageDraw.Draw(gradient)
    for y in range(s):
        draw.line([(0, y), (s, y)], fill=lerp(top, bottom, y / (s - 1)))

    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle(box, radius=radius, fill=255)

    icon = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    icon.paste(gradient, (0, 0), mask)

    inner = s - 2 * margin

    def point(name):
        x, y, r = NODES[name]
        return margin + x * inner, margin + y * inner, r * inner

    glyph = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(glyph)
    for a, b in EDGES:
        ax, ay, _ = point(a)
        bx, by, _ = point(b)
        draw.line([(ax, ay), (bx, by)], fill=(150, 160, 205, 200), width=round(inner * 0.016))
    accent, pale = (255, 196, 92), (226, 230, 248)
    for name in NODES:
        x, y, r = point(name)
        fill = accent if name == "hub" else pale
        draw.ellipse((x - r, y - r, x + r, y + r), fill=fill + (255,))

    # Soft glow under the hub, clipped to the rounded square.
    glow = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    x, y, r = point("hub")
    ImageDraw.Draw(glow).ellipse((x - 2.4 * r, y - 2.4 * r, x + 2.4 * r, y + 2.4 * r), fill=accent + (70,))
    glow = glow.filter(ImageFilter.GaussianBlur(r * 0.9))
    glow.putalpha(Image.composite(glow.getchannel("A"), Image.new("L", (s, s), 0), mask))

    icon = Image.alpha_composite(icon, glow)
    icon = Image.alpha_composite(icon, glyph)
    return icon.resize((size, size), Image.LANCZOS)


def tray_icon(size=44):
    s = size * SCALE * 2
    image = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    pad = s * 0.04
    inner = s - 2 * pad

    def point(name):
        x, y, r = NODES[name]
        # Spread the glyph to fill the canvas and thicken it for small sizes.
        x = 0.5 + (x - 0.5) * 1.55
        y = 0.5 + (y - 0.52) * 1.55
        return pad + x * inner, pad + y * inner, r * inner * 1.75

    black = (0, 0, 0, 255)
    for a, b in EDGES:
        ax, ay, _ = point(a)
        bx, by, _ = point(b)
        draw.line([(ax, ay), (bx, by)], fill=black, width=round(inner * 0.05))
    for name in NODES:
        x, y, r = point(name)
        draw.ellipse((x - r, y - r, x + r, y + r), fill=black)
    return image.resize((size, size), Image.LANCZOS)


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    out.mkdir(parents=True, exist_ok=True)
    app_icon().save(out / "app-icon.png")
    tray_icon().save(out / "tray-template.png")
    print(f"wrote {out / 'app-icon.png'} and {out / 'tray-template.png'}")


if __name__ == "__main__":
    main()

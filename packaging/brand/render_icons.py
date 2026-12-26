#!/usr/bin/env python3
"""Render the application icon from icon.svg into the files the builds embed (they are committed, so a build needs
none of this): icon.icns (the macOS app bundle), icon.ico (the Windows executable), icon-256.png (the window icon on
Windows / Linux, and the icon beside the Linux binary), icon-ios-1024.png (iOS: a full square without transparency, the
system cuts its own rounded corners - the desktop icon's margin and corners would show as a white frame), and the emblem of the first-start setup screen
(crates/open-unleashed/assets/setup/emblem.png: mark-dark.svg, the emblem for dark backgrounds).

    python3 -m venv /tmp/icons && /tmp/icons/bin/pip install resvg-py pillow
    /tmp/icons/bin/python packaging/brand/render_icons.py
"""
import io
import os

import resvg_py
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
SPEED_LINES = ['<path d="M63 100L38 100L42 107L63 107Z"/>', '<path d="M52 115L38 115L42 122L52 122Z"/>', '<path d="M46 129L36 129L40 136L46 136Z"/>']
EMBLEM = 192  # px; the setup screen draws it at about 100 px


def render(svg, size):
    png = resvg_py.svg_to_bytes(svg_string=svg, width=size, height=size)
    return Image.open(io.BytesIO(bytes(png))).convert("RGBA")


def main():
    svg = open(os.path.join(HERE, "icon.svg")).read()
    big = render(svg, 1024)
    big.save(os.path.join(HERE, "icon.icns"), sizes=[(s, s) for s in (16, 32, 64, 128, 256, 512, 1024)])
    # each .ico size rendered from the vector, not scaled down from one bitmap
    ico = [render(svg, s) for s in (256, 128, 64, 48, 32, 24, 16)]
    ico[0].save(os.path.join(HERE, "icon.ico"), sizes=[im.size for im in ico], append_images=ico[1:])
    ico[0].save(os.path.join(HERE, "icon-256.png"), optimize=True)
    # iOS: the red tile fills the square (no corners of its own); the mark keeps its size, its margin to the system's
    # rounded corners about the desktop tile's
    rect = '<rect x="100" y="100" width="824" height="824" rx="185" fill="#e23b2b"/>'
    assert rect in svg
    k = 1.0
    ios = svg.replace(rect, '<rect width="1024" height="1024" fill="#e23b2b"/><g transform="translate(512 512) scale(%.6f) translate(-512 -512)">' % k)
    ios = ios.replace("</svg>", "</g></svg>")
    render(ios, 1024).convert("RGB").save(os.path.join(HERE, "icon-ios-1024.png"), optimize=True)
    mark = open(os.path.join(HERE, "mark-dark.svg")).read()
    emblem = os.path.join(HERE, "..", "..", "crates", "open-unleashed", "assets", "setup", "emblem.png")
    # the three speed lines left of the car are drawn by the setup screen itself (they move: `.emblem-live .sl` of branding.html)
    for line in SPEED_LINES:
        assert line in mark, line
        mark = mark.replace(line, "")
    render(mark, EMBLEM).save(emblem, optimize=True)


if __name__ == "__main__":
    main()

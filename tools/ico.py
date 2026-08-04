#!/usr/bin/env python3
"""Cut a Windows icon out of the one `icon.py` drew.

    python3 tools/ico.py

Not a resize of the whole canvas. Apple's grid asks for the mark to sit on
824 of 1024 pixels with air around it, and the system draws the rest; Windows
draws nothing around an icon, so the same file used unchanged would show a
small tile in a large empty square. The content square is cut out first and
the sizes are taken from that.

The result is committed, so a build does not depend on Pillow being present.
Rerun only when the mark changes.
"""

from pathlib import Path

from PIL import Image

# The same numbers `icon.py` draws with.
SIZE = 1024
CONTENT = 824

# What Windows asks for, from the taskbar to the largest tile in Explorer.
SIZES = [16, 24, 32, 48, 64, 128, 256]


def main() -> int:
    icons = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
    source = icons / "source.png"
    if not source.is_file():
        print(f"{source} is missing; run tools/icon.py first")
        return 1

    whole = Image.open(source).convert("RGBA")
    if whole.size != (SIZE, SIZE):
        print(f"expected {SIZE}x{SIZE}, found {whole.size[0]}x{whole.size[1]}")
        return 1

    inset = (SIZE - CONTENT) // 2
    mark = whole.crop((inset, inset, inset + CONTENT, inset + CONTENT))

    out = icons / "icon.ico"
    mark.save(out, format="ICO", sizes=[(n, n) for n in SIZES])
    print(f"wrote {out} ({', '.join(f'{n}x{n}' for n in SIZES)})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

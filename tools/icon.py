#!/usr/bin/env python3
"""Draw the application icon: a pilcrow in rubric red on a paper-coloured tile.

Writes a 1024x1024 PNG to src-tauri/icons/source.png, which the Tauri CLI then
expands into the icon set the bundler wants.

    python3 tools/icon.py Literata.ttf
    npm run tauri icon src-tauri/icons/source.png

Needs Pillow and a path to a font with a pilcrow in it; the variation axes are
set if the face has them. The generated icon set is committed, so a build does
not depend on a font download. Rerun only when the mark changes.
"""

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

SIZE = 1024
PAPER = (251, 249, 244, 255)  # --paper
RUBRIC = (204, 51, 17, 255)  # --rubric
RULE = (221, 215, 201, 255)  # --rule

# Apple's grid: the rounded square occupies 824 of 1024, centred.
CONTENT = 824
RADIUS = 185  # matches the macOS Big Sur corner curvature closely enough


def squircle(size: int, radius: int, fill) -> Image.Image:
    """A rounded square drawn at 4x and downsampled, so the corners are clean."""
    scale = 4
    tile = Image.new("RGBA", (size * scale, size * scale), (0, 0, 0, 0))
    ImageDraw.Draw(tile).rounded_rectangle(
        (0, 0, size * scale - 1, size * scale - 1),
        radius=radius * scale,
        fill=fill,
    )
    return tile.resize((size, size), Image.LANCZOS)


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    font_path = Path(sys.argv[1])

    icon = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    inset = (SIZE - CONTENT) // 2
    icon.alpha_composite(squircle(CONTENT, RADIUS, PAPER), (inset, inset))

    draw = ImageDraw.Draw(icon)

    # A hairline at the head of the cover, where a running head would sit.
    rule_y = inset + CONTENT // 5
    draw.line(
        (inset + CONTENT // 6, rule_y, inset + CONTENT - CONTENT // 6, rule_y),
        fill=RULE,
        width=5,
    )

    font = ImageFont.truetype(str(font_path), 470)
    try:
        font.set_variation_by_axes([12.0, 400.0])  # opsz 12, weight 400
    except (AttributeError, OSError):
        pass  # a static instance of the face is fine too

    mark = "¶"
    left, top, right, bottom = draw.textbbox((0, 0), mark, font=font)
    draw.text(
        ((SIZE - (right - left)) / 2 - left, (SIZE - (bottom - top)) / 2 - top + 40),
        mark,
        font=font,
        fill=RUBRIC,
    )

    out = Path(__file__).resolve().parent.parent / "src-tauri" / "icons" / "source.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    icon.save(out)
    print(f"wrote {out} ({SIZE}x{SIZE})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

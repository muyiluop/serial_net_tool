"""生成应用图标：assets/icon.ico（exe/任务栏）+ assets/icon.png（窗口图标）。

用法（仓库根目录）：
    python tools/make_icon.py

设计：青绿圆角方块 + 白色双向箭头，对应"串口/网络双向收发"。
每个尺寸都单独渲染再超采样缩小，保证 16px 下依然清晰。
"""

from __future__ import annotations

import math
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ICON_PNG = ROOT / "assets" / "icon.png"
ICON_ICO = ROOT / "assets" / "icon.ico"

# 与 theme.rs 深色主题一致：主色 #2dd4bf，向下过渡到更深的青
TOP = (0x3E, 0xE0, 0xCB)
BOTTOM = (0x0C, 0x8F, 0x84)
GLYPH = (0xFF, 0xFF, 0xFF)
ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]


def _gradient(size: int) -> Image.Image:
    """竖向渐变（不含圆角）。"""
    img = Image.new("RGB", (1, size))
    for y in range(size):
        t = y / max(1, size - 1)
        # 轻微 gamma，让上半部分更亮一点
        t = t ** 0.85
        img.putpixel(
            (0, y),
            tuple(round(TOP[i] + (BOTTOM[i] - TOP[i]) * t) for i in range(3)),
        )
    return img.resize((size, size), Image.Resampling.NEAREST)


def _rounded_mask(size: int, radius: float) -> Image.Image:
    mask = Image.new("L", (size, size), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle((0, 0, size - 1, size - 1), radius=radius, fill=255)
    return mask


def _round_line(
    draw: ImageDraw.ImageDraw,
    points: list[tuple[float, float]],
    width: float,
    fill: tuple[int, int, int, int],
) -> None:
    draw.line(points, fill=fill, width=round(width), joint="curve")
    r = width / 2
    for x, y in (points[0], points[-1]):
        draw.ellipse((x - r, y - r, x + r, y + r), fill=fill)


def render(size: int, ss: int = 4) -> Image.Image:
    """渲染单个尺寸（内部按 ss 倍超采样）。"""
    n = size * ss
    base = _gradient(n).convert("RGBA")
    base.putalpha(_rounded_mask(n, n * 0.225))

    layer = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    draw = ImageDraw.Draw(layer)

    if size <= 20:
        # 16px 放不下两条箭头（会糊在一起）：退化成一个双头箭头
        stroke = n * 0.145
        head = n * 0.175
        left, right = n * 0.175, n * 0.825
        y = n * 0.5
        _round_line(draw, [(left, y), (right, y)], stroke, GLYPH)
        _round_line(draw, [(right - head, y - head), (right, y), (right - head, y + head)], stroke, GLYPH)
        _round_line(draw, [(left + head, y - head), (left, y), (left + head, y + head)], stroke, GLYPH)
    else:
        stroke = n * (0.10 if size <= 32 else 0.086)
        head = n * (0.11 if size <= 32 else 0.098)
        left, right = n * 0.26, n * 0.74
        y_top, y_bottom = n * 0.352, n * 0.648

        # 上箭头：向右
        _round_line(draw, [(left, y_top), (right, y_top)], stroke, GLYPH)
        _round_line(draw, [(right - head, y_top - head), (right, y_top), (right - head, y_top + head)], stroke, GLYPH)
        # 下箭头：向左
        _round_line(draw, [(right, y_bottom), (left, y_bottom)], stroke, GLYPH)
        _round_line(draw, [(left + head, y_bottom - head), (left, y_bottom), (left + head, y_bottom + head)], stroke, GLYPH)

    out = Image.alpha_composite(base, layer)
    if ss != 1:
        out = out.resize((size, size), Image.Resampling.LANCZOS)
    return out


def main() -> None:
    ICON_PNG.parent.mkdir(parents=True, exist_ok=True)
    frames = [render(s) for s in ICO_SIZES]
    big = frames[-1]
    big.save(ICON_PNG, format="PNG")
    # 每个尺寸都用自己渲染的帧（Pillow 默认会从 256 直接缩，小图标会糊）
    big.save(
        ICON_ICO,
        format="ICO",
        sizes=[(s, s) for s in ICO_SIZES],
        append_images=frames[:-1],
    )
    print(f"写入 {ICON_PNG.relative_to(ROOT)}（256×256）")
    print(f"写入 {ICON_ICO.relative_to(ROOT)}（{'/'.join(map(str, ICO_SIZES))}）")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
# Copyright 2026, RenkuOS Contributors.
# SPDX-License-Identifier: MIT
#
# Generates original MIT-licensed Haiku HVIF vector icons (.rdef) for:
# - RenkuSpotLight (/boot/system/apps/RenkuSpotLight)
# - Spotlight Preferences (/boot/system/preferences/Spotlight)

import math
import os


def write_coord(val: float) -> bytes:
    val = max(-128.0, min(192.0, val))
    if abs(val - round(val)) < 1e-4 and -32.0 <= val <= 95.0:
        return bytes([int(round(val)) + 32])
    raw = int(round((val + 128.0) * 102.0)) | 0x8000
    return bytes([(raw >> 8) & 0xFF, raw & 0xFF])


def circle_points(cx: float, cy: float, r: float, segments: int = 24):
    return [
        (cx + r * math.cos(2 * math.pi * i / segments),
         cy + r * math.sin(2 * math.pi * i / segments))
        for i in range(segments)
    ]


def rounded_rect_points(x0: float, y0: float, x1: float, y1: float, r: float, segs: int = 6):
    pts = []
    corners = [
        (x1 - r, y0 + r, -math.pi / 2, 0.0),
        (x1 - r, y1 - r, 0.0, math.pi / 2),
        (x0 + r, y1 - r, math.pi / 2, math.pi),
        (x0 + r, y0 + r, math.pi, 3 * math.pi / 2),
    ]
    for cx, cy, a0, a1 in corners:
        for i in range(segs + 1):
            a = a0 + (a1 - a0) * (i / segs)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def build_hvif(styles, paths, shapes) -> bytes:
    out = bytearray(b"ncif")
    # Styles section: STYLE_TYPE_SOLID_COLOR_NO_ALPHA = 3
    out.append(len(styles))
    for r, g, b in styles:
        out.extend([3, r, g, b])
    # Paths section: PATH_FLAG_CLOSED | PATH_FLAG_NO_CURVES = 0x0A
    out.append(len(paths))
    for pts in paths:
        out.append(0x0A)
        out.append(len(pts))
        for x, y in pts:
            out.extend(write_coord(x))
            out.extend(write_coord(y))
    # Shapes section: SHAPE_TYPE_PATH_SOURCE = 10
    out.append(len(shapes))
    for style_idx, path_idx in shapes:
        out.extend([10, style_idx, 1, path_idx, 0])
    return bytes(out)


def spotlight_hvif(is_prefs: bool = False) -> bytes:
    # Styles:
    # 0: Dark steel outline (#1F4266)
    # 1: RenkuOS steel blue plate (#336698)
    # 2: Soft steel highlight (#487EB2)
    # 3: Golden yellow handle (#FFCB00)
    # 4: Dark ochre handle edge (#9E7B12)
    # 5: Crisp white lens bezel (#FFFFFF)
    # 6: Sky-blue lens glass (#D6ECFF)
    # 7: Bright lens glint (#FFFFFF)
    styles = [
        (0x1F, 0x42, 0x66),
        (0x33, 0x66, 0x98),
        (0x48, 0x7E, 0xB2),
        (0xFF, 0xCB, 0x00),
        (0x9E, 0x7B, 0x12),
        (0xFF, 0xFF, 0xFF),
        (0xD6, 0xEC, 0xFF),
        (0xE8, 0x9B, 0x10),
    ]

    # Rounded square backdrop (64x64 canvas)
    outer_plate = rounded_rect_points(4, 4, 60, 60, 12, segs=5)
    inner_plate = rounded_rect_points(6.5, 6.5, 57.5, 57.5, 10, segs=5)
    top_sheen = rounded_rect_points(8, 8, 56, 30, 8, segs=4)

    # Diagonal magnifying glass handle (bottom-right)
    handle_border = [(36, 40), (41, 35), (54, 48), (49, 53)]
    handle_fill = [(37.5, 40), (41, 36.5), (52.5, 48), (49, 51.5)]

    # Magnifying glass lens (upper-left centered at 28, 27)
    lens_shadow = circle_points(28.5, 28.5, 16.5, 24)
    lens_ring = circle_points(27.5, 27.0, 16.0, 24)
    lens_glass = circle_points(27.5, 27.0, 11.8, 24)
    lens_glint = circle_points(23.5, 22.5, 3.6, 12)

    paths = [
        outer_plate,    # 0
        inner_plate,    # 1
        top_sheen,      # 2
        handle_border,  # 3
        handle_fill,    # 4
        lens_shadow,    # 5
        lens_ring,      # 6
        lens_glass,     # 7
        lens_glint,     # 8
    ]
    shapes = [
        (0, 0),
        (1, 1),
        (2, 2),
        (4, 3),
        (3, 4),
        (0, 5),
        (5, 6),
        (6, 7),
        (5, 8),
    ]

    if is_prefs:
        # Add a warm golden badge dot in the bottom-left to distinguish Preferences
        paths.append(circle_points(15.0, 49.0, 7.0, 16))  # 9
        paths.append(circle_points(15.0, 49.0, 5.2, 16))  # 10
        paths.append(circle_points(15.0, 49.0, 2.2, 12))  # 11
        shapes.extend([(4, 9), (3, 10), (0, 11)])

    return build_hvif(styles, paths, shapes)


def format_rdef(signature: str, short_info: str, long_info: str, hvif: bytes) -> str:
    hex_str = hvif.hex().upper()
    lines = [
        f'\t$"{hex_str[i:i+64]}"' for i in range(0, len(hex_str), 64)
    ]
    icon_block = "\n".join(lines)
    return (
        f'resource app_signature "{signature}";\n\n'
        f'resource app_flags B_MULTIPLE_LAUNCH;\n\n'
        f'resource app_version {{\n'
        f'\tmajor      = 0,\n'
        f'\tmiddle     = 1,\n'
        f'\tminor      = 0,\n'
        f'\tvariety    = B_APPV_FINAL,\n'
        f'\tinternal   = 0,\n'
        f'\tshort_info = "{short_info}",\n'
        f'\tlong_info  = "{long_info}"\n'
        f'}};\n\n'
        f'resource vector_icon {{\n'
        f'{icon_block}\n'
        f'}};\n'
    )


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    pkg_dir = os.path.join(root, "packaging")
    os.makedirs(pkg_dir, exist_ok=True)

    app_rdef = format_rdef(
        "application/x-vnd.RenkuOS-Spotlight",
        "RenkuSpotLight",
        "RenkuSpotLight 0.1.0 - Unified launcher for RenkuOS",
        spotlight_hvif(is_prefs=False),
    )
    prefs_rdef = format_rdef(
        "application/x-vnd.RenkuOS-SpotlightPrefs",
        "Spotlight Preferences",
        "Spotlight Preferences 0.1.0 - Configure RenkuSpotLight",
        spotlight_hvif(is_prefs=True),
    )

    with open(os.path.join(pkg_dir, "RenkuSpotLight.rdef"), "w") as f:
        f.write(app_rdef)
    with open(os.path.join(pkg_dir, "SpotlightPrefs.rdef"), "w") as f:
        f.write(prefs_rdef)
    print(f"[OK] Generated HVIF .rdef icons in {pkg_dir}")


if __name__ == "__main__":
    main()

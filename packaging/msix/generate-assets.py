#!/usr/bin/env python3
"""Generate all FerrumTerm MSIX visual PNG assets from alacritty/windows/ferrumterm.svg.

Renders the source SVG once at 512x512 RGBA with a transparent background via
headless Microsoft Edge, then uses pure-Python premultiplied-alpha area-box
downsampling and PNG encoding (stdlib only, zero external dependencies).
"""

from __future__ import annotations

import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
SVG_PATH = REPO_ROOT / "alacritty" / "windows" / "ferrumterm.svg"
ASSETS_DIR = Path(__file__).resolve().parent / "Assets"
MASTER_SIZE = 512

# (filename, canvas_width, canvas_height, icon_width, icon_height)
ASSET_SPECS: list[tuple[str, int, int, int, int]] = [
    ("StoreLogo.png", 50, 50, 50, 50),
    ("Square44x44Logo.png", 44, 44, 44, 44),
    ("Square44x44Logo.targetsize-16.png", 16, 16, 16, 16),
    ("Square44x44Logo.targetsize-24.png", 24, 24, 24, 24),
    ("Square44x44Logo.targetsize-32.png", 32, 32, 32, 32),
    ("Square44x44Logo.targetsize-48.png", 48, 48, 48, 48),
    ("Square44x44Logo.targetsize-256.png", 256, 256, 256, 256),
    ("Square44x44Logo.altform-unplated_targetsize-16.png", 16, 16, 16, 16),
    ("Square44x44Logo.altform-unplated_targetsize-24.png", 24, 24, 24, 24),
    ("Square44x44Logo.altform-unplated_targetsize-32.png", 32, 32, 32, 32),
    ("Square44x44Logo.altform-unplated_targetsize-48.png", 48, 48, 48, 48),
    ("Square44x44Logo.altform-unplated_targetsize-256.png", 256, 256, 256, 256),
    ("Square150x150Logo.png", 150, 150, 104, 104),
    ("Wide310x150Logo.png", 310, 150, 104, 104),
]


def find_msedge() -> str:
    """Locate msedge.exe on Windows."""
    candidates = [
        os.environ.get("MSEDGE_PATH", ""),
        shutil.which("msedge") or "",
        shutil.which("msedge.exe") or "",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    for candidate in candidates:
        if candidate and Path(candidate).is_file():
            return candidate
    raise FileNotFoundError(
        "Microsoft Edge (msedge.exe) not found. Set MSEDGE_PATH or install Microsoft Edge."
    )


def paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_png_rgba(data: bytes) -> tuple[int, int, int, bytearray]:
    """Decode an 8-bit non-interlaced RGB or RGBA PNG into (width, height, color_type, rgba)."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("Invalid PNG signature")

    pos = 8
    idat = bytearray()
    width = height = color_type = 0

    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, bit_depth, color_type, comp, filt, interlace = struct.unpack(
                ">IIBBBBB", chunk
            )
            if (bit_depth, comp, filt, interlace) != (8, 0, 0, 0):
                raise ValueError(
                    f"Unsupported PNG format: bit_depth={bit_depth}, comp={comp}, "
                    f"filt={filt}, interlace={interlace}"
                )
            if color_type not in (2, 6):
                raise ValueError(f"Unsupported PNG color_type={color_type}")
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break

    bpp = 4 if color_type == 6 else 3
    raw = zlib.decompress(bytes(idat))
    stride = width * bpp
    recon = bytearray(height * stride)

    for y in range(height):
        row_in_off = y * (stride + 1)
        f = raw[row_in_off]
        row_in = raw[row_in_off + 1 : row_in_off + 1 + stride]
        row_out_off = y * stride
        for i in range(stride):
            x = row_in[i]
            a = recon[row_out_off + i - bpp] if i >= bpp else 0
            b = recon[row_out_off - stride + i] if y > 0 else 0
            c = recon[row_out_off - stride + i - bpp] if (y > 0 and i >= bpp) else 0
            if f == 0:
                val = x
            elif f == 1:
                val = (x + a) & 0xFF
            elif f == 2:
                val = (x + b) & 0xFF
            elif f == 3:
                val = (x + ((a + b) >> 1)) & 0xFF
            elif f == 4:
                val = (x + paeth(a, b, c)) & 0xFF
            else:
                raise ValueError(f"Unsupported PNG filter {f}")
            recon[row_out_off + i] = val

    if bpp == 4:
        return width, height, color_type, recon

    rgba = bytearray(width * height * 4)
    for i in range(width * height):
        rgba[i * 4 : i * 4 + 3] = recon[i * 3 : i * 3 + 3]
        rgba[i * 4 + 3] = 255
    return width, height, color_type, rgba


def encode_png_rgba(width: int, height: int, rgba: bytes | bytearray) -> bytes:
    """Encode raw 8-bit RGBA pixels into a PNG file (color_type=6)."""

    def make_chunk(ctype: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(ctype + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    raw = bytearray()
    stride = width * 4
    for y in range(height):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])
    idat = zlib.compress(bytes(raw), 9)
    return (
        b"\x89PNG\r\n\x1a\n"
        + make_chunk(b"IHDR", ihdr)
        + make_chunk(b"IDAT", idat)
        + make_chunk(b"IEND", b"")
    )


def downsample_area(
    src_w: int, src_h: int, rgba: bytearray, dst_w: int, dst_h: int
) -> bytearray:
    """Premultiplied-alpha exact area-box downsampling for crisp anti-aliased icons."""
    out = bytearray(dst_w * dst_h * 4)
    scale_x = src_w / dst_w
    scale_y = src_h / dst_h

    # Precompute x-span pixel indices and fractional weights for speed.
    x_spans: list[list[tuple[int, float]]] = []
    for dx in range(dst_w):
        fx0 = dx * scale_x
        fx1 = (dx + 1) * scale_x
        ix0 = int(math.floor(fx0))
        ix1 = min(src_w, int(math.ceil(fx1)))
        span = []
        for sx in range(ix0, ix1):
            w = min(sx + 1.0, fx1) - max(float(sx), fx0)
            if w > 0.0:
                span.append((sx * 4, w))
        x_spans.append(span)

    for dy in range(dst_h):
        fy0 = dy * scale_y
        fy1 = (dy + 1) * scale_y
        iy0 = int(math.floor(fy0))
        iy1 = min(src_h, int(math.ceil(fy1)))
        y_weights = []
        for sy in range(iy0, iy1):
            wy = min(sy + 1.0, fy1) - max(float(sy), fy0)
            if wy > 0.0:
                y_weights.append((sy * src_w * 4, wy))

        out_row = dy * dst_w * 4
        for dx in range(dst_w):
            r_sum = 0.0
            g_sum = 0.0
            b_sum = 0.0
            a_sum = 0.0
            w_sum = 0.0
            span = x_spans[dx]
            for row_off, wy in y_weights:
                for col_off, wx in span:
                    weight = wx * wy
                    idx = row_off + col_off
                    alpha = rgba[idx + 3] / 255.0
                    wa = weight * alpha
                    r_sum += rgba[idx] * wa
                    g_sum += rgba[idx + 1] * wa
                    b_sum += rgba[idx + 2] * wa
                    a_sum += wa
                    w_sum += weight

            if w_sum > 0.0:
                a_avg = a_sum / w_sum
                if a_avg > 1e-6:
                    o_idx = out_row + dx * 4
                    out[o_idx] = min(255, int(round(r_sum / a_sum)))
                    out[o_idx + 1] = min(255, int(round(g_sum / a_sum)))
                    out[o_idx + 2] = min(255, int(round(b_sum / a_sum)))
                    out[o_idx + 3] = min(255, int(round(a_avg * 255.0)))

    return out


def center_on_canvas(
    canvas_w: int,
    canvas_h: int,
    icon_w: int,
    icon_h: int,
    icon_rgba: bytearray,
) -> bytearray:
    """Place an RGBA icon centered on a fully transparent canvas."""
    if canvas_w == icon_w and canvas_h == icon_h:
        return icon_rgba

    canvas = bytearray(canvas_w * canvas_h * 4)
    x_off = (canvas_w - icon_w) // 2
    y_off = (canvas_h - icon_h) // 2
    icon_stride = icon_w * 4
    canvas_stride = canvas_w * 4

    for y in range(icon_h):
        src_start = y * icon_stride
        dst_start = (y_off + y) * canvas_stride + x_off * 4
        canvas[dst_start : dst_start + icon_stride] = icon_rgba[
            src_start : src_start + icon_stride
        ]
    return canvas


def render_svg_master(svg_path: Path, size: int) -> tuple[int, int, bytearray]:
    """Rasterize the SVG once at size x size transparent RGBA via headless Edge."""
    edge = find_msedge()
    svg_text = svg_path.read_text(encoding="utf-8")

    tmp_dir = Path(tempfile.mkdtemp(prefix="ferrumterm_msix_assets_"))
    try:
        html_path = tmp_dir / "icon.html"
        png_path = tmp_dir / f"icon_{size}.png"
        profile_dir = tmp_dir / "edge_profile"

        html = f"""<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
  html, body {{
    margin: 0;
    padding: 0;
    width: {size}px;
    height: {size}px;
    background: transparent;
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
  }}
  svg {{
    display: block;
    width: 100%;
    height: 100%;
  }}
</style>
</head>
<body>{svg_text}</body>
</html>
"""
        html_path.write_text(html, encoding="utf-8")

        cmd = [
            edge,
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--default-background-color=00000000",
            f"--user-data-dir={profile_dir}",
            f"--window-size={size},{size}",
            f"--screenshot={png_path}",
            html_path.as_uri(),
        ]
        result = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        if result.returncode != 0 or not png_path.is_file():
            raise RuntimeError(
                f"Headless Edge failed (rc={result.returncode}): {result.stderr.strip()}"
            )

        src_w, src_h, color_type, src_rgba = decode_png_rgba(png_path.read_bytes())
        if color_type != 6:
            raise RuntimeError(
                f"Expected transparent RGBA master PNG (color_type=6), got {color_type}"
            )

        # Crop top-left size x size in case Edge output differs slightly from viewport.
        if src_w != size or src_h != size:
            cropped = bytearray(size * size * 4)
            copy_w = min(size, src_w) * 4
            for y in range(min(size, src_h)):
                cropped[y * size * 4 : y * size * 4 + copy_w] = src_rgba[
                    y * src_w * 4 : y * src_w * 4 + copy_w
                ]
            src_w, src_h, src_rgba = size, size, cropped

        return src_w, src_h, src_rgba
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


def main() -> int:
    if not SVG_PATH.is_file():
        print(f"ERROR: Source SVG not found: {SVG_PATH}", file=sys.stderr)
        return 1

    ASSETS_DIR.mkdir(parents=True, exist_ok=True)
    print(f"Rendering {SVG_PATH} at {MASTER_SIZE}x{MASTER_SIZE} via headless Edge...")
    src_w, src_h, src_rgba = render_svg_master(SVG_PATH, MASTER_SIZE)

    downsampled_cache: dict[tuple[int, int], bytearray] = {}
    for filename, canvas_w, canvas_h, icon_w, icon_h in ASSET_SPECS:
        key = (icon_w, icon_h)
        if key not in downsampled_cache:
            downsampled_cache[key] = downsample_area(
                src_w, src_h, src_rgba, icon_w, icon_h
            )
        pixels = center_on_canvas(
            canvas_w, canvas_h, icon_w, icon_h, downsampled_cache[key]
        )
        png_bytes = encode_png_rgba(canvas_w, canvas_h, pixels)
        out_path = ASSETS_DIR / filename
        out_path.write_bytes(png_bytes)
        print(
            f"  wrote {filename:<50} {canvas_w}x{canvas_h} "
            f"(icon {icon_w}x{icon_h}, {len(png_bytes)} bytes)"
        )

    print(f"Generated {len(ASSET_SPECS)} MSIX assets in {ASSETS_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

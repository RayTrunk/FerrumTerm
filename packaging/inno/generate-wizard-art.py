#!/usr/bin/env python3
"""Generate branded Inno Setup wizard BMP artwork for FerrumTerm.

Reads alacritty/windows/ferrumterm.svg and the package version from
alacritty/Cargo.toml, renders high-resolution HTML/CSS/SVG compositions via
headless Microsoft Edge, downsamples using exact area-box filtering, and writes
uncompressed 24-bit Windows BMP (BI_RGB, bottom-up BGR) files.

Pure Python standard library only (zero external dependencies).
"""

from __future__ import annotations

import base64
import html
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
SVG_PATH = REPO_ROOT / "alacritty" / "windows" / "ferrumterm.svg"
PNG_PATH = REPO_ROOT / "alacritty" / "windows" / "ferrumterm-256.png"
CARGO_TOML_PATH = REPO_ROOT / "alacritty" / "Cargo.toml"
ASSETS_DIR = Path(__file__).resolve().parent / "assets"

# Logical 200% DPI sidebar dimensions; rendered at 2x (656x1256) when Edge
# preserves the full viewport height, or 1x (328x628) as fallback.
SIDEBAR_TARGETS: list[tuple[str, int, int]] = [
    ("wizard-sidebar-200.bmp", 328, 628),
    ("wizard-sidebar.bmp", 164, 314),
]

SMALL_RENDER_SIZE = 440
SMALL_TARGETS: list[tuple[str, int, int]] = [
    ("wizard-small-200.bmp", 110, 110),
    ("wizard-small.bmp", 55, 55),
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


def read_cargo_version(cargo_toml: Path) -> str:
    """Read [package].version from alacritty/Cargo.toml using stdlib only."""
    text = cargo_toml.read_text(encoding="utf-8")
    in_package = False
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            in_package = line == "[package]"
            continue
        if in_package:
            match = re.match(r'^version\s*=\s*"([^"]+)"', line)
            if match:
                return match.group(1)
    raise ValueError(f"Could not find [package] version in {cargo_toml}")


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


def downsample_area(
    src_w: int, src_h: int, rgba: bytearray, dst_w: int, dst_h: int
) -> bytearray:
    """Premultiplied-alpha exact area-box downsampling for crisp anti-aliased output."""
    if src_w == dst_w and src_h == dst_h:
        return bytearray(rgba)

    out = bytearray(dst_w * dst_h * 4)
    scale_x = src_w / dst_w
    scale_y = src_h / dst_h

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


def encode_bmp_24(width: int, height: int, rgba: bytes | bytearray) -> bytes:
    """Encode opaque RGBA pixels into uncompressed 24-bit Windows BMP (BI_RGB, bottom-up BGR)."""
    row_stride = ((width * 3 + 3) // 4) * 4
    pad_len = row_stride - width * 3
    pad_bytes = b"\x00" * pad_len
    pixel_data_size = row_stride * height
    file_size = 54 + pixel_data_size

    file_header = struct.pack("<2sIHHI", b"BM", file_size, 0, 0, 54)
    info_header = struct.pack(
        "<IiiHHIIiiII",
        40,              # biSize
        width,           # biWidth
        height,          # biHeight (positive = bottom-up)
        1,               # biPlanes
        24,              # biBitCount
        0,               # biCompression (BI_RGB)
        pixel_data_size, # biSizeImage
        2835,            # biXPelsPerMeter (72 DPI)
        2835,            # biYPelsPerMeter (72 DPI)
        0,               # biClrUsed
        0,               # biClrImportant
    )

    pixels = bytearray(pixel_data_size)
    src_stride = width * 4
    for dst_y in range(height):
        src_y = height - 1 - dst_y
        src_row_off = src_y * src_stride
        dst_row_off = dst_y * row_stride
        for x in range(width):
            s = src_row_off + x * 4
            d = dst_row_off + x * 3
            pixels[d] = rgba[s + 2]      # B
            pixels[d + 1] = rgba[s + 1]  # G
            pixels[d + 2] = rgba[s]      # R
        if pad_len:
            pixels[dst_row_off + width * 3 : dst_row_off + row_stride] = pad_bytes

    return file_header + info_header + bytes(pixels)


def render_html_png(
    edge: str,
    html_content: str,
    width: int,
    height: int,
    label: str,
) -> tuple[int, int, bytearray]:
    """Render an HTML document via headless Edge and return decoded RGBA pixels."""
    tmp_dir = Path(tempfile.mkdtemp(prefix=f"ferrumterm_inno_{label}_"))
    try:
        html_path = tmp_dir / f"{label}.html"
        png_path = tmp_dir / f"{label}.png"
        profile_dir = tmp_dir / "edge_profile"

        html_path.write_text(html_content, encoding="utf-8")

        cmd = [
            edge,
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--force-device-scale-factor=1",
            f"--user-data-dir={profile_dir}",
            f"--window-size={width},{height}",
            f"--screenshot={png_path}",
            html_path.as_uri(),
        ]
        result = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        if result.returncode != 0 or not png_path.is_file():
            raise RuntimeError(
                f"Headless Edge failed for {label} (rc={result.returncode}): "
                f"{result.stderr.strip()}"
            )

        src_w, src_h, _color_type, src_rgba = decode_png_rgba(png_path.read_bytes())
        return src_w, src_h, src_rgba
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


def build_sidebar_html(svg_text: str, version: str, scale: int) -> str:
    """Compose the Inno Setup sidebar banner at 328x628 * scale."""
    w = 328 * scale
    h = 628 * scale
    safe_ver = html.escape(f"v{version}")

    # All dimensions scaled proportionally from the 328x628 base design.
    s = scale
    return f"""<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
  * {{
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }}
  html, body {{
    width: {w}px;
    height: {h}px;
    overflow: hidden;
    background: linear-gradient(165deg, #171d29 0%, #10141d 55%, #0b0e15 100%);
    font-family: 'Segoe UI', system-ui, -apple-system, sans-serif;
    -webkit-font-smoothing: antialiased;
    position: relative;
  }}
  .ambient-cyan {{
    position: absolute;
    left: 50%;
    top: {228 * s}px;
    width: {360 * s}px;
    height: {360 * s}px;
    transform: translate(-50%, -50%);
    background: radial-gradient(
      circle,
      rgba(56, 189, 248, 0.24) 0%,
      rgba(14, 165, 233, 0.10) 38%,
      rgba(14, 165, 233, 0.0) 72%
    );
    pointer-events: none;
  }}
  .ambient-warm {{
    position: absolute;
    left: {136 * s}px;
    top: {205 * s}px;
    width: {220 * s}px;
    height: {220 * s}px;
    transform: translate(-50%, -50%);
    background: radial-gradient(
      circle,
      rgba(251, 191, 36, 0.11) 0%,
      rgba(239, 68, 68, 0.04) 45%,
      rgba(239, 68, 68, 0.0) 72%
    );
    pointer-events: none;
  }}
  .right-rule {{
    position: absolute;
    top: 0;
    right: 0;
    width: {2 * s}px;
    height: 100%;
    background: #263247;
  }}
  .content {{
    position: relative;
    z-index: 1;
    width: 100%;
    height: 100%;
    padding: {48 * s}px {24 * s}px {54 * s}px {24 * s}px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
  }}
  .logo-wrap {{
    width: {174 * s}px;
    height: {174 * s}px;
    margin-bottom: {32 * s}px;
    filter: drop-shadow(0 {14 * s}px {28 * s}px rgba(0, 0, 0, 0.55));
  }}
  .logo-wrap svg, .logo-wrap img {{
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }}
  .wordmark {{
    color: #f1f5f9;
    font-size: {32 * s}px;
    font-weight: 700;
    letter-spacing: {0.14 * 32 * s:.2f}px;
    padding-left: {0.14 * 32 * s:.2f}px;
    line-height: 1.1;
    text-align: center;
    white-space: nowrap;
  }}
  .subtitle {{
    margin-top: {12 * s}px;
    color: #8b9bb4;
    font-size: {13 * s}px;
    font-weight: 600;
    letter-spacing: {0.24 * 13 * s:.2f}px;
    padding-left: {0.24 * 13 * s:.2f}px;
    text-transform: uppercase;
    line-height: 1.2;
    text-align: center;
    white-space: nowrap;
  }}
  .divider {{
    margin-top: {24 * s}px;
    margin-bottom: {24 * s}px;
    width: {48 * s}px;
    height: {2 * s}px;
    border-radius: {2 * s}px;
    background: linear-gradient(90deg, rgba(56, 189, 248, 0.0) 0%, rgba(56, 189, 248, 0.75) 50%, rgba(56, 189, 248, 0.0) 100%);
  }}
  .badge {{
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: {8 * s}px;
    padding: {7 * s}px {18 * s}px;
    border-radius: {999 * s}px;
    background: rgba(56, 189, 248, 0.10);
    border: {1.5 * s}px solid rgba(56, 189, 248, 0.38);
    color: #e2e8f0;
    font-family: 'Cascadia Mono', 'Consolas', 'Segoe UI', monospace;
    font-size: {15 * s}px;
    font-weight: 600;
    letter-spacing: {1.2 * s}px;
    line-height: 1;
    white-space: nowrap;
  }}
  .badge-dot {{
    width: {7 * s}px;
    height: {7 * s}px;
    border-radius: 50%;
    background: #38bdf8;
    box-shadow: 0 0 {8 * s}px rgba(56, 189, 248, 0.85);
    flex-shrink: 0;
  }}
</style>
</head>
<body>
  <div class="ambient-cyan"></div>
  <div class="ambient-warm"></div>
  <div class="right-rule"></div>
  <main class="content">
    <div class="logo-wrap">{svg_text}</div>
    <div class="wordmark">FerrumTerm</div>
    <div class="subtitle">GPU TERMINAL</div>
    <div class="divider"></div>
    <div class="badge"><span class="badge-dot"></span><span>{safe_ver}</span></div>
  </main>
</body>
</html>
"""


def build_small_html(svg_text: str, size: int) -> str:
    """Compose the Inno Setup small header tile at size x size."""
    icon_px = int(round(size * 0.82))
    border_px = max(4, int(round(size * (8 / 440))))
    return f"""<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
  * {{
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }}
  html, body {{
    width: {size}px;
    height: {size}px;
    overflow: hidden;
    background: radial-gradient(circle at 50% 42%, #1d2638 0%, #141821 72%, #0e121a 100%);
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
  }}
  .frame {{
    position: absolute;
    inset: 0;
    border: {border_px}px solid #263247;
    pointer-events: none;
  }}
  .glow {{
    position: absolute;
    left: 50%;
    top: 50%;
    width: {int(round(size * 0.88))}px;
    height: {int(round(size * 0.88))}px;
    transform: translate(-50%, -50%);
    background: radial-gradient(
      circle,
      rgba(56, 189, 248, 0.24) 0%,
      rgba(56, 189, 248, 0.0) 68%
    );
    pointer-events: none;
  }}
  .logo-wrap {{
    position: relative;
    z-index: 1;
    width: {icon_px}px;
    height: {icon_px}px;
  }}
  .logo-wrap svg, .logo-wrap img {{
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }}
</style>
</head>
<body>
  <div class="glow"></div>
  <div class="frame"></div>
  <div class="logo-wrap">{svg_text}</div>
</body>
</html>
"""


def render_sidebar_master(
    edge: str, svg_text: str, version: str
) -> tuple[int, int, bytearray]:
    """Render sidebar banner at 2x supersampled (656x1256), falling back to 1x (328x628) if clamped."""
    for scale in (2, 1):
        req_w = 328 * scale
        req_h = 628 * scale
        html_doc = build_sidebar_html(svg_text, version, scale)
        src_w, src_h, src_rgba = render_html_png(
            edge, html_doc, req_w, req_h, f"sidebar_{scale}x"
        )
        print(f"  Edge sidebar render ({scale}x): requested {req_w}x{req_h}, captured {src_w}x{src_h}")
        if src_w == req_w and src_h == req_h:
            return src_w, src_h, src_rgba
        if scale == 2:
            print("  Note: viewport height clamped at 2x; falling back to native 328x628 render.")

    raise RuntimeError(
        f"Headless Edge did not preserve requested sidebar dimensions (last captured {src_w}x{src_h})"
    )


def verify_bmp_file(path: Path, expected_w: int, expected_h: int) -> None:
    """Assert valid 24-bit BI_RGB Windows BMP header and exact file size."""
    data = path.read_bytes()
    if len(data) < 54:
        raise ValueError(f"{path.name}: file too small ({len(data)} bytes)")

    magic, file_size, _r1, _r2, data_offset = struct.unpack("<2sIHHI", data[:14])
    (
        dib_size,
        width,
        height,
        planes,
        bpp,
        compression,
        image_size,
    ) = struct.unpack("<IiiHHII", data[14:38])

    expected_stride = ((expected_w * 3 + 3) // 4) * 4
    expected_image_size = expected_stride * expected_h
    expected_file_size = 54 + expected_image_size

    errors: list[str] = []
    if magic != b"BM":
        errors.append(f"magic={magic!r} != b'BM'")
    if dib_size != 40:
        errors.append(f"dib_size={dib_size} != 40")
    if data_offset != 54:
        errors.append(f"data_offset={data_offset} != 54")
    if (width, height) != (expected_w, expected_h):
        errors.append(f"dims=({width},{height}) != ({expected_w},{expected_h})")
    if planes != 1:
        errors.append(f"planes={planes} != 1")
    if bpp != 24:
        errors.append(f"bpp={bpp} != 24")
    if compression != 0:
        errors.append(f"compression={compression} != 0 (BI_RGB)")
    if image_size != expected_image_size:
        errors.append(f"image_size={image_size} != {expected_image_size}")
    if file_size != expected_file_size or len(data) != expected_file_size:
        errors.append(
            f"file_size={file_size}, actual_len={len(data)}, expected={expected_file_size}"
        )

    if errors:
        raise ValueError(f"BMP verification failed for {path.name}: {'; '.join(errors)}")


def load_logo_markup() -> str:
    if SVG_PATH.is_file():
        return SVG_PATH.read_text(encoding="utf-8")
    if PNG_PATH.is_file():
        encoded = base64.b64encode(PNG_PATH.read_bytes()).decode("ascii")
        return f'<img alt="FerrumTerm" src="data:image/png;base64,{encoded}">'
    raise FileNotFoundError(f"Neither {SVG_PATH} nor {PNG_PATH} found")


def main() -> int:
    try:
        svg_text = load_logo_markup()
    except FileNotFoundError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1
    if not CARGO_TOML_PATH.is_file():
        print(f"ERROR: Cargo.toml not found: {CARGO_TOML_PATH}", file=sys.stderr)
        return 1

    edge = find_msedge()
    version = read_cargo_version(CARGO_TOML_PATH)
    ASSETS_DIR.mkdir(parents=True, exist_ok=True)

    print(f"Generating FerrumTerm Inno Setup wizard BMPs (v{version}) using {edge}...")

    # 1. Sidebar banners
    sb_w, sb_h, sb_rgba = render_sidebar_master(edge, svg_text, version)
    for filename, dst_w, dst_h in SIDEBAR_TARGETS:
        pixels = downsample_area(sb_w, sb_h, sb_rgba, dst_w, dst_h)
        bmp_bytes = encode_bmp_24(dst_w, dst_h, pixels)
        out_path = ASSETS_DIR / filename
        out_path.write_bytes(bmp_bytes)
        verify_bmp_file(out_path, dst_w, dst_h)
        print(f"  wrote {filename:<26} {dst_w}x{dst_h}  24-bit BI_RGB  ({len(bmp_bytes)} bytes)")

    # 2. Small header icons
    sm_html = build_small_html(svg_text, SMALL_RENDER_SIZE)
    sm_w, sm_h, sm_rgba = render_html_png(
        edge, sm_html, SMALL_RENDER_SIZE, SMALL_RENDER_SIZE, "small"
    )
    print(
        f"  Edge small render: requested {SMALL_RENDER_SIZE}x{SMALL_RENDER_SIZE}, "
        f"captured {sm_w}x{sm_h}"
    )
    if (sm_w, sm_h) != (SMALL_RENDER_SIZE, SMALL_RENDER_SIZE):
        raise RuntimeError(
            f"Headless Edge small render mismatch: expected "
            f"{SMALL_RENDER_SIZE}x{SMALL_RENDER_SIZE}, got {sm_w}x{sm_h}"
        )

    for filename, dst_w, dst_h in SMALL_TARGETS:
        pixels = downsample_area(sm_w, sm_h, sm_rgba, dst_w, dst_h)
        bmp_bytes = encode_bmp_24(dst_w, dst_h, pixels)
        out_path = ASSETS_DIR / filename
        out_path.write_bytes(bmp_bytes)
        verify_bmp_file(out_path, dst_w, dst_h)
        print(f"  wrote {filename:<26} {dst_w}x{dst_h}  24-bit BI_RGB  ({len(bmp_bytes)} bytes)")

    print(f"All 4 Inno Setup wizard BMP assets generated and verified in {ASSETS_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Render a fake cosmic-meta-osd tray widget with N generated icons.

Usage:
  ./tools/tray-lab.py 12
  ./tools/tray-lab.py 24 --rows 4 --max-columns 6 --open
  COSMIC_META_OSD_BIN=./target/debug/cosmic-meta-osd ./tools/tray-lab.py 70
"""
import argparse
import colorsys
import json
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zlib

FONT = {
    "0": ["111", "101", "101", "101", "111"],
    "1": ["010", "110", "010", "010", "111"],
    "2": ["111", "001", "111", "100", "111"],
    "3": ["111", "001", "111", "001", "111"],
    "4": ["101", "101", "111", "001", "001"],
    "5": ["111", "100", "111", "001", "111"],
    "6": ["111", "100", "111", "101", "111"],
    "7": ["111", "001", "010", "010", "010"],
    "8": ["111", "101", "111", "101", "111"],
    "9": ["111", "101", "111", "001", "111"],
    "+": ["000", "010", "111", "010", "000"],
}


def png_chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)


def write_png(path, w, h, pixels):
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        for x in range(w):
            i = (y * w + x) * 4
            raw.extend(pixels[i:i + 4])
    data = b"\x89PNG\r\n\x1a\n"
    data += png_chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    data += png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
    data += png_chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)


def make_icon(path, index, total):
    size = 48
    pixels = bytearray(size * size * 4)
    h = (index * 0.61803398875) % 1.0
    r, g, b = colorsys.hsv_to_rgb(h, 0.65, 0.82)
    cr = cg = cb = 0.0
    cx = cy = (size - 1) / 2.0
    for y in range(size):
        for x in range(size):
            dx, dy = x - cx, y - cy
            dist = math.hypot(dx, dy)
            if dist <= 21.5:
                # slight shading
                shade = 1.0 - 0.18 * (dy / 21.5)
                i = (y * size + x) * 4
                pixels[i] = int(max(0, min(1, r * shade)) * 255)
                pixels[i + 1] = int(max(0, min(1, g * shade)) * 255)
                pixels[i + 2] = int(max(0, min(1, b * shade)) * 255)
                pixels[i + 3] = 255
    # white label (index + 1)
    label = str(index + 1)
    scale = 2 if len(label) <= 2 else 1
    glyph_w = len(label) * 4 * scale - scale
    glyph_h = 5 * scale
    ox = (size - glyph_w) // 2
    oy = (size - glyph_h) // 2
    for ci, ch in enumerate(label):
        rows = FONT.get(ch, FONT["0"])
        for gy, row in enumerate(rows):
            for gx, bit in enumerate(row):
                if bit != "1":
                    continue
                for sy in range(scale):
                    for sx in range(scale):
                        x = ox + ci * 4 * scale + gx * scale + sx
                        y = oy + gy * scale + sy
                        if 0 <= x < size and 0 <= y < size:
                            i = (y * size + x) * 4
                            pixels[i:i + 4] = bytes((245, 245, 245, 255))
    write_png(path, size, size, pixels)


def find_binary(explicit=None):
    candidates = []
    if explicit:
        candidates.append(explicit)
    if os.environ.get("COSMIC_META_OSD_BIN"):
        candidates.append(os.environ["COSMIC_META_OSD_BIN"])
    repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    candidates += [
        os.path.join(repo, "target/release/cosmic-meta-osd"),
        os.path.join(repo, "target/debug/cosmic-meta-osd"),
        shutil.which("cosmic-meta-osd") or "",
    ]
    valid = []
    for c in candidates:
        if c and os.path.isfile(c) and os.access(c, os.X_OK):
            valid.append(c)
    if not valid:
        raise SystemExit("cosmic-meta-osd binary not found; set COSMIC_META_OSD_BIN")
    # Prefer the most recently built candidate (repo debug/release target).
    return max(valid, key=lambda p: os.path.getmtime(p))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("count", nargs="?", type=int, default=12)
    ap.add_argument("--rows", type=int, default=4)
    ap.add_argument("--icon-size", type=float, default=18.0)
    ap.add_argument("--gap", type=float, default=4.0)
    ap.add_argument("--max-columns", type=int, default=16)
    ap.add_argument("--out", default=None)
    ap.add_argument("--binary", default=None)
    ap.add_argument("--open", action="store_true", help="open the preview with xdg-open")
    args = ap.parse_args()
    if args.count < 1:
        raise SystemExit("count must be >= 1")
    rows = max(1, min(16, args.rows))
    max_columns = max(1, min(64, args.max_columns))
    out = args.out or f"/tmp/opencode/tray-lab-{args.count}.png"
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)

    runtime = tempfile.mkdtemp(prefix="cosmic-meta-osd-tray-lab-")
    try:
        live_runtime = os.path.join(os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}"), "cosmic-meta-osd")
        for name in ("state.json", "system.json", "icons.json"):
            src = os.path.join(live_runtime, name)
            if os.path.isfile(src):
                shutil.copy2(src, os.path.join(runtime, name))
        icons_dir = os.path.join(runtime, "tray")
        os.makedirs(icons_dir, exist_ok=True)
        items = []
        for i in range(args.count):
            icon_path = os.path.join(icons_dir, f"icon-{i:03d}.png")
            make_icon(icon_path, i, args.count)
            items.append({
                "id": f"demo-{i + 1:02d}",
                "title": f"Demo App {i + 1}",
                "status": "NeedsAttention" if (i + 1) % 5 == 0 else "Active",
                "icon_path": icon_path,
                "icon_name": f"demo-{i + 1:02d}",
            })
        tray = {
            "version": 1,
            "updated_ms": int(time.clock_gettime(time.CLOCK_MONOTONIC) * 1000),
            "items": items,
        }
        with open(os.path.join(runtime, "tray.json"), "w") as f:
            json.dump(tray, f)

        cfg_src = os.environ.get("COSMIC_META_OSD_CONFIG") or os.path.expanduser("~/.config/cosmic-meta-osd/config.json")
        cfg = {}
        if os.path.isfile(cfg_src):
            try:
                cfg = json.load(open(cfg_src))
            except Exception:
                cfg = {}
        layout = cfg.get("layout")
        if not isinstance(layout, list) or "tray" not in layout:
            layout = ["system", "separator", "workspaces", "separator", "tray", "separator", "media"]
        cfg["layout"] = layout
        widgets = cfg.setdefault("widgets", {})
        tray_cfg = widgets.setdefault("tray", {})
        tray_cfg["rows"] = rows
        tray_cfg["icon_size"] = args.icon_size
        tray_cfg["gap"] = args.gap
        tray_cfg["max_columns"] = max_columns
        cfg_path = os.path.join(runtime, "config.json")
        with open(cfg_path, "w") as f:
            json.dump(cfg, f, indent=2)

        env = os.environ.copy()
        env["COSMIC_META_OSD_RUNTIME_DIR"] = runtime
        env["COSMIC_META_OSD_CONFIG"] = cfg_path
        binary = find_binary(args.binary)
        proc = subprocess.run([binary, "--preview", out], env=env, capture_output=True, text=True)
        if proc.returncode != 0:
            sys.stdout.write(proc.stdout)
            sys.stderr.write(proc.stderr)
            raise SystemExit(proc.returncode)
        natural_cols = math.ceil(args.count / rows)
        shown_cols = min(natural_cols, max_columns)
        cap = rows * max_columns
        print(f"icons={args.count} rows={rows} columns={shown_cols} (natural={natural_cols}, max={max_columns}, capacity={cap})")
        if args.count > cap:
            print(f"overflow: displays {cap - 1} icons + +{args.count - (cap - 1)} cell")
        print(out)
        if args.open:
            opener = shutil.which("swayimg") or shutil.which("xdg-open")
            if opener:
                subprocess.Popen([opener, out], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    finally:
        shutil.rmtree(runtime, ignore_errors=True)


if __name__ == "__main__":
    main()

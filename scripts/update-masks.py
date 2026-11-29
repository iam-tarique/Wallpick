#!/usr/bin/env python3
"""Generate 1:1 pocket-dots Outline masks (<stem>-campo.png & <stem>-linea.png) for wallpick."""
import argparse
import os
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from rembg import new_session, remove

FIELD_MAX = 1280
SD_RANGE = 16.0
WIDE = 48.0
IMAGE_EXTS = {".jpg", ".jpeg", ".png", ".webp", ".bmp", ".gif"}


def read_wallpaper_dir(base_dir: Path) -> Path:
    default_dir = Path(os.environ.get("USERPROFILE", str(Path.home()))) / "Pictures" / "Wallpapers"
    ini_path = base_dir / "config.ini"
    if not ini_path.is_file():
        return default_dir
    with open(ini_path, "r", encoding="utf-8-sig") as f:
        for raw in f:
            line = raw.strip()
            if not line or line.startswith(("#", ";", "[")) or "=" not in line:
                continue
            k, v = line.split("=", 1)
            if k.strip().lower() == "wallpaper_dir":
                val = os.path.expandvars(v.strip().strip('"'))
                if val and "CHANGE_ME" not in val and "YOUR_NAME" not in val:
                    p = Path(val)
                    if p.is_dir():
                        return p
    return default_dir


def value_noise(rng: np.random.Generator, w: int, h: int, scale: float) -> np.ndarray:
    nx, ny = int(w / scale) + 3, int(h / scale) + 3
    lat = rng.random((ny, nx), dtype=np.float32)
    xs = np.arange(w, dtype=np.float32) / scale
    ys = np.arange(h, dtype=np.float32) / scale
    ix, iy = xs.astype(np.int32), ys.astype(np.int32)
    fx, fy = xs - ix, ys - iy
    fx = fx * fx * (3.0 - 2.0 * fx)
    fy = fy * fy * (3.0 - 2.0 * fy)
    top = lat[iy][:, ix] * (1.0 - fx) + lat[iy][:, ix + 1] * fx
    bot = lat[iy + 1][:, ix] * (1.0 - fx) + lat[iy + 1][:, ix + 1] * fx
    return top * (1.0 - fy)[:, None] + bot * fy[:, None]


def rgb16(v: np.ndarray, extra: np.ndarray | None = None) -> np.ndarray:
    q = np.clip(v * 65535.0 + 0.5, 0, 65535).astype(np.uint16)
    rgb = np.zeros(v.shape + (3,), dtype=np.uint8)
    if extra is not None:
        rgb[..., 0] = extra
    rgb[..., 1] = (q >> 8).astype(np.uint8)
    rgb[..., 2] = (q & 255).astype(np.uint8)
    return rgb


def build_masks(img_path: Path, session) -> tuple[np.ndarray, np.ndarray] | None:
    with Image.open(img_path) as im:
        im = im.convert("RGB")
        w, h = im.size
        scale = min(1.0, FIELD_MAX / max(w, h))
        mw, mh = max(64, int(round(w * scale))), max(64, int(round(h * scale)))
        if scale < 1.0:
            im = im.resize((mw, mh), Image.Resampling.LANCZOS)

    cutout = remove(im, session=session, only_mask=True)
    alpha = np.asarray(cutout, dtype=np.uint8)
    if alpha.ndim == 3:
        alpha = alpha[..., 0]

    fg = (alpha >= 128).astype(np.uint8)
    ratio = float(fg.mean())
    # Skip images with no clear isolated foreground subject (scenery, full-frame textures)
    if ratio < 0.03 or ratio > 0.86:
        return None

    # Clean tiny speckles & holes
    kernel = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (5, 5))
    fg = cv2.morphologyEx(fg, cv2.MORPH_CLOSE, kernel)
    fg = cv2.morphologyEx(fg, cv2.MORPH_OPEN, kernel)

    contours, _ = cv2.findContours(fg, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_NONE)
    min_perim = max(mw, mh) * 0.25
    kept = [c for c in contours if cv2.arcLength(c, True) >= min_perim]
    if not kept:
        return None

    clean_fg = np.zeros_like(fg)
    cv2.drawContours(clean_fg, kept, -1, 1, thickness=cv2.FILLED)

    # Distance transforms: din (inside fg), dout (outside fg)
    din = cv2.distanceTransform(clean_fg, cv2.DIST_L2, 5)
    dout = cv2.distanceTransform(1 - clean_fg, cv2.DIST_L2, 5)
    sd = dout - din

    din_max = max(float(din.max()), 1.0)
    campo = np.zeros((mh, mw, 3), dtype=np.uint8)
    campo[..., 0] = np.clip((dout / WIDE) * 255.0 + 0.5, 0, 255).astype(np.uint8)
    campo[..., 1] = np.clip((din / din_max) * 255.0 + 0.5, 0, 255).astype(np.uint8)
    campo[..., 2] = np.clip(((sd + SD_RANGE) / (2.0 * SD_RANGE)) * 255.0 + 0.5, 0, 255).astype(np.uint8)

    # Two-pen top-down contour trace parameter `lp` (1..255), spread near silhouette
    lp_seed = np.zeros((mh, mw), dtype=np.uint8)
    for c in kept:
        pts = c[:, 0, :]  # (N, 2) x,y
        n = len(pts)
        if n < 8:
            continue
        top_idx = int(np.argmin(pts[:, 1]))
        pts = np.roll(pts, -top_idx, axis=0)
        diffs = np.diff(pts, axis=0, append=pts[:1])
        seg_len = np.hypot(diffs[:, 0], diffs[:, 1])
        cum = np.concatenate(([0.0], np.cumsum(seg_len[:-1])))
        total = max(float(cum[-1] + seg_len[-1]), 1.0)
        u = cum / total
        # Two pens start at top (u=0 and u=1) and meet at bottom (u=0.5)
        pen = 1.0 - np.abs(2.0 * u - 1.0)
        vals = np.clip(np.round(pen * 254.0) + 1.0, 1, 255).astype(np.uint8)
        lp_seed[pts[:, 1], pts[:, 0]] = vals

    # Spread contour trace parameter outward/inward to all pixels near the outline
    inv_seed = (lp_seed == 0).astype(np.uint8)
    _, labels = cv2.distanceTransformWithLabels(
        inv_seed, cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL
    )
    sy, sx = np.nonzero(lp_seed)
    if len(sy) > 0:
        # labels are 1-based indices into nonzero pixels of (inv_seed == 0)
        flat_vals = lp_seed[sy, sx]
        idx = np.clip(labels - 1, 0, len(flat_vals) - 1)
        line_ch = flat_vals[idx]
        # Zero out pixels far from the outline
        line_ch[np.abs(sd) > SD_RANGE] = 0
    else:
        line_ch = lp_seed

    # Warped outside arrival order (outwards from subject, roughened with value noise)
    rng = np.random.default_rng(abs(hash(img_path.name)) % (2**32))
    n1 = value_noise(rng, mw, mh, max(mw / 14.0, 12.0))
    n2 = value_noise(rng, mw, mh, max(mw / 36.0, 6.0))
    noise = 0.65 * n1 + 0.35 * n2

    dout_max = max(float(dout.max()), 1.0)
    outside_order = (dout / dout_max) + (noise - 0.5) * 0.22
    outside_order = np.clip(outside_order, 0.0, 1.0)
    outside_order[clean_fg > 0] = 0.0
    smooth = cv2.GaussianBlur(outside_order.astype(np.float32), (0, 0), sigmaX=4.0, sigmaY=4.0)
    s_min, s_max = float(smooth.min()), float(smooth.max())
    if s_max > s_min:
        smooth = (smooth - s_min) / (s_max - s_min)

    linea = rgb16(smooth, extra=line_ch)
    return campo, linea


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-dir", type=Path, required=True)
    ap.add_argument("--limit", type=int, default=0, help="Process at most N new wallpapers (0 = all)")
    ap.add_argument("--force", action="store_true", help="Regenerate existing masks and re-check skipped")
    args = ap.parse_args()

    base_dir = args.base_dir.resolve()
    wall_dir = read_wallpaper_dir(base_dir)
    masks_dir = base_dir / "masks"
    masks_dir.mkdir(parents=True, exist_ok=True)
    skipped_file = masks_dir / "skipped.txt"

    skipped: set[str] = set()
    if skipped_file.is_file() and not args.force:
        skipped = {
            line.strip()
            for line in skipped_file.read_text(encoding="utf-8-sig").splitlines()
            if line.strip()
        }

    files = sorted(
        [p for p in wall_dir.iterdir() if p.is_file() and p.suffix.lower() in IMAGE_EXTS],
        key=lambda p: p.name.lower(),
    )
    todo = []
    for p in files:
        campo = masks_dir / f"{p.stem}-campo.png"
        linea = masks_dir / f"{p.stem}-linea.png"
        if not args.force and ((campo.is_file() and linea.is_file()) or p.name in skipped):
            continue
        todo.append(p)

    if args.limit > 0:
        todo = todo[: args.limit]

    print(f"Wallpaper dir: {wall_dir} | Total: {len(files)} | To process: {len(todo)}")
    if not todo:
        print("All wallpapers already processed.")
        return 0

    print("Loading rembg session (birefnet-general-lite)...")
    session = new_session("birefnet-general-lite", providers=["CPUExecutionProvider"])

    made = 0
    skip_new = 0
    for idx, p in enumerate(todo, 1):
        print(f"[{idx}/{len(todo)}] {p.name} ... ", end="", flush=True)
        try:
            res = build_masks(p, session)
            if res is None:
                skipped.add(p.name)
                skip_new += 1
                print("skipped (no clear foreground subject -> Contagion)")
            else:
                campo, linea = res
                Image.fromarray(campo, mode="RGB").save(masks_dir / f"{p.stem}-campo.png")
                Image.fromarray(linea, mode="RGB").save(masks_dir / f"{p.stem}-linea.png")
                skipped.discard(p.name)
                made += 1
                print("OK (Outline mask created)")
        except Exception as e:
            print(f"ERROR: {e}")

    skipped_file.write_text("\n".join(sorted(skipped)) + ("\n" if skipped else ""), encoding="utf-8")
    print(f"Done: {made} Outline masks created, {skip_new} added to skipped.txt.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
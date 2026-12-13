#!/usr/bin/env python3
"""Put ewe Mail 0.1.0's reference shot and the libewe build's shot of the
same scene side by side: <folder>/side/<scene>-<theme>.png = ref (left) | new
(right), an 8 px grey seam between, and below them a diff strip (the pixels
that differ by more than a small threshold, in magenta over the ref, dimmed).
Also prints, per pair, the share of pixels that differ — a pointer to where to
look, not a verdict (WebKit rasterises the fonts on one side, cosmic-text on
the other).

    python3 -I scripts/side.py <folder> [scene-theme …]

<folder>/ref/ holds scripts/mock-shots.sh's shots, <folder>/new/ the app's
`--shot=<scene>` shots under the same names (<scene>-dark.png …). A new shot
larger than its reference (a narrow scene laid out inside a wider output) is
cropped to the reference's size from the top left; a narrow scene's width is
also in its name (<scene>-w700-dark.png). Scenes with a reference and no new
shot are listed at the end — that list is what is left to port.
"""
import os
import re
import sys

from PIL import Image, ImageChops

SEAM = 8
THRESHOLD = 24  # per channel, after grey conversion: anti-aliasing noise stays out


def main():
    if len(sys.argv) < 2:
        print(__doc__.strip(), file=sys.stderr)
        sys.exit(2)
    folder = sys.argv[1]
    only = set(sys.argv[2:])
    ref_dir, new_dir, out_dir = (os.path.join(folder, d) for d in ("ref", "new", "side"))
    os.makedirs(out_dir, exist_ok=True)
    refs = {n[:-4] for n in os.listdir(ref_dir) if n.endswith(".png")}
    news = {n[:-4] for n in os.listdir(new_dir) if n.endswith(".png")} if os.path.isdir(new_dir) else set()
    for key in sorted(news):
        if only and key not in only:
            continue
        if key not in refs:
            print(f"{key}: no reference")
            continue
        ref = Image.open(os.path.join(ref_dir, key + ".png")).convert("RGB")
        new = Image.open(os.path.join(new_dir, key + ".png")).convert("RGB")
        m = re.search(r"-w(\d+)-(dark|light)$", key)
        w = int(m.group(1)) if m else ref.width
        if new.width > w or new.height > ref.height:
            new = new.crop((0, 0, min(new.width, w), min(new.height, ref.height)))
        h = max(ref.height, new.height)
        same = ref.size == new.size
        side = Image.new("RGB", (ref.width + SEAM + new.width, h + (SEAM + h if same else 0)), (128, 128, 128))
        side.paste(ref, (0, 0))
        side.paste(new, (ref.width + SEAM, 0))
        if same:
            mask = ImageChops.difference(ref, new).convert("L").point(lambda v: 255 if v > THRESHOLD else 0)
            share = mask.histogram()[255] / (ref.width * ref.height)
            dim = Image.blend(ref, Image.new("RGB", ref.size, (0, 0, 0)), 0.6)
            dim.paste(Image.new("RGB", ref.size, (255, 0, 255)), (0, 0), mask)
            side.paste(dim, (0, h + SEAM))
            print(f"{key}: {share * 100:.1f}% of pixels differ")
        else:
            print(f"{key}: sizes {ref.size} vs {new.size}")
        side.save(os.path.join(out_dir, key + ".png"))
    missing = sorted(k for k in refs - news if not only or k in only)
    if missing and news:
        print(f"\n{len(missing)} reference shots without a new shot:")
        for k in missing:
            print(f"  {k}")


if __name__ == "__main__":
    main()

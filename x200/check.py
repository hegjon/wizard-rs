#!/usr/bin/env python3
"""check.py SHOTDIR: per run, is the back-step frame stale? (differs from the post-chvt repaint)
Stale = any pixel channel diff > 40 between backN and repaint. Dead capture = confirm == back1."""
import sys, os, re, json
from collections import defaultdict
from PIL import Image, ImageChops

d = sys.argv[1]
runs = sorted({re.sub(r"-(confirm|back1|back2|repaint)\.png$", "", f) for f in os.listdir(d) if f.endswith(".png")})


def bbox(a, b):
    x = ImageChops.difference(Image.open(f"{d}/{a}.png").convert("RGB"), Image.open(f"{d}/{b}.png").convert("RGB"))
    return x.convert("L").point(lambda v: 255 if v > 40 else 0).getbbox()


out, tally = {}, defaultdict(lambda: [0, 0, 0])
for r in runs:
    if not all(os.path.exists(f"{d}/{r}-{n}.png") for n in ("confirm", "back1", "back2", "repaint")):
        continue
    b1, b2, live = bbox(f"{r}-back1", f"{r}-repaint"), bbox(f"{r}-back2", f"{r}-repaint"), bbox(f"{r}-confirm", f"{r}-back1")
    out[r] = {"back1": b1, "back2": b2, "confirm_vs_back1": live}
    m = re.match(r"(k\d+-\w+)-(rs|go)\d+-1", r)
    key = f"{m.group(1)} {m.group(2)}" if m else r
    tally[key][0] += 1
    tally[key][1] += b1 is not None or b2 is not None
    tally[key][2] += live is None
for r, v in out.items():
    if v["back1"] or v["back2"] or not v["confirm_vs_back1"]:
        print(r, v)
print("block                   runs stale dead")
for k, (n, s, dd) in sorted(tally.items()):
    print(f"{k:22} {n:5} {s:5} {dd:4}")
json.dump(out, open(f"{d}/check.json", "w"), indent=1)

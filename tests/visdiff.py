#!/usr/bin/env python3
"""tests/visdiff.py A B: compare two matrix.sh output dirs by what is visible; exit 1 when they differ.

Parses the SGR escapes of `tmux capture-pane -e` into per-cell (char, fg, bg, attrs) and drops the
foreground of blank cells (invisible), so differences in where an escape is reset don't count.
Colour names and their 256-colour indexes (36 vs 38;5;6) are treated as the same colour.
"""
import os, re, sys

SGR = re.compile(r"\x1b\[([0-9;]*)m")


def cells(line, state):
    """One line's cells. `state` is the (fg, bg, attrs) the line starts in, updated in place:
    capture-pane -e carries a colour across lines without repeating its escape."""
    fg, bg, attrs = state
    out = []
    pos = 0
    for m in list(SGR.finditer(line)) + [None]:
        end = m.start() if m else len(line)
        for ch in line[pos:end]:
            out.append((ch, fg, bg, attrs))
        if not m:
            break
        pos = m.end()
        ps = [int(p) if p else 0 for p in m.group(1).split(";")] or [0]
        i = 0
        while i < len(ps):
            p = ps[i]
            if p == 0:
                fg = bg = None
                attrs = frozenset()
            elif 30 <= p <= 37:
                fg = p - 30
            elif 90 <= p <= 97:
                fg = p - 90 + 8
            elif p == 39:
                fg = None
            elif 40 <= p <= 47:
                bg = p - 40
            elif 100 <= p <= 107:
                bg = p - 100 + 8
            elif p == 49:
                bg = None
            elif p in (38, 48) and i + 2 < len(ps) and ps[i + 1] == 5:
                if p == 38:
                    fg = ps[i + 2]
                else:
                    bg = ps[i + 2]
                i += 2
            elif p in (22, 23, 24, 25, 27, 28, 29):
                attrs = frozenset(a for a in attrs if a != p - 20 and not (p == 22 and a == 2))
            else:
                attrs = attrs | {p}
            i += 1
    state[:] = fg, bg, attrs
    norm = []
    for ch, f, b, a in out:
        if ch == " " and b is None and not (a & {4, 7}):
            f, a = None, frozenset()
        norm.append((ch, f, b, a))
    while norm and norm[-1] == (" ", None, None, frozenset()):
        norm.pop()
    return norm


def load(path):
    state = [None, None, frozenset()]
    return [cells(l.rstrip("\n"), state) for l in open(path, encoding="utf-8", errors="replace")]


def plain(cs):
    return "".join(c[0] for c in cs)


a, b = sys.argv[1], sys.argv[2]
names = sorted(set(os.listdir(a)) | set(os.listdir(b)))
bad = 0
for n in names:
    pa, pb = os.path.join(a, n), os.path.join(b, n)
    if not (os.path.exists(pa) and os.path.exists(pb)):
        print(f"only in one: {n}")
        bad += 1
        continue
    la, lb = load(pa), load(pb)
    diffs = [i for i in range(max(len(la), len(lb))) if (la[i] if i < len(la) else []) != (lb[i] if i < len(lb) else [])]
    if diffs:
        bad += 1
        print(f"== {n}: {len(diffs)} lines differ")
        for i in diffs[:6]:
            x = la[i] if i < len(la) else []
            y = lb[i] if i < len(lb) else []
            print(f"  {i+1}< {plain(x)!r}")
            print(f"  {i+1}> {plain(y)!r}")
            if plain(x) == plain(y):
                d = [k for k in range(max(len(x), len(y))) if (x[k] if k < len(x) else None) != (y[k] if k < len(y) else None)]
                k = d[0]
                print(f"     style differs from col {k}: {x[k] if k < len(x) else None} vs {y[k] if k < len(y) else None}")
print(f"{len(names) - bad}/{len(names)} visually identical")
sys.exit(1 if bad else 0)

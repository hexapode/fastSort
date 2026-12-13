#!/usr/bin/env python3
"""Markdown report comparing two leaderboards (e.g. suite v1 vs suite v2).

Usage: rescore_report.py OLD_DIR NEW_DIR   (each holding scorecard.{callgrind,scale,std}.json)
"""
import json
import math
import os
import sys
from collections import defaultdict

TYPES = ["int", "float", "str", "by"]
PAIRS = [
    ("1k", "1k"), ("10k", "1k"), ("10k", "10k"), ("100k", "1k"), ("100k", "10k"), ("100k", "100k"),
    ("1m", "1k"), ("1m", "10k"), ("1m", "100k"), ("1m", "1m"),
    ("10m", "1k"), ("10m", "10k"), ("10m", "100k"), ("10m", "1m"), ("10m", "10m"),
    ("100m", "1k"), ("100m", "1m"), ("100m", "10m"), ("100m", "100m"),
    ("1g", "1k"), ("1g", "1m"), ("1g", "10m"), ("1g", "100m"), ("1g", "1g"),
    ("10g", "1k"), ("10g", "1m"), ("10g", "10m"), ("10g", "100m"), ("10g", "1g"), ("10g", "10g"),
]
CELLS = [f"{t}_{a}_{b}" for t in TYPES for a, b in PAIRS]


def load(d, name):
    p = os.path.join(d, name)
    return json.load(open(p)).get("entries", {}) if os.path.isfile(p) else {}


def speedup(cg, std, sc, cell):
    e = cg.get(cell)
    if e:
        if "cycles" in e:
            return 1.0 / e["score"]
        s = std.get(cell)
        return s["score"] / e["score"] if s and "dists" not in s else None
    e = sc.get(cell)
    return 1.0 / e["score"] if e else None


def dists_of(cg, sc, cell):
    e = cg.get(cell) or sc.get(cell) or {}
    return e.get("dists") or {}


def gm(xs):
    xs = [x for x in xs if x]
    return math.exp(sum(math.log(x) for x in xs) / len(xs)) if xs else float("nan")


old_dir, new_dir = sys.argv[1], sys.argv[2]
o_cg, o_sc, o_std = (load(old_dir, f"scorecard.{k}.json") for k in ("callgrind", "scale", "std"))
n_cg, n_sc, n_std = (load(new_dir, f"scorecard.{k}.json") for k in ("callgrind", "scale", "std"))

rows, olds, news, per_dist = [], [], [], defaultdict(list)
for c in CELLS:
    o = speedup(o_cg, o_std, o_sc, c)
    n = speedup(n_cg, n_std, n_sc, c)
    d = dists_of(n_cg, n_sc, c)
    for k, r in d.items():
        per_dist[k].append(1.0 / r)
    if o is None and n is None:
        continue
    olds.append(o or 1.0)
    news.append(n or 1.0)
    worst = min(d.items(), key=lambda kv: 1.0 / kv[1], default=None)
    rnd = 1.0 / d["uniform_random"] if "uniform_random" in d else None
    rows.append((c, o, n, rnd, worst))

print("# Suite v2 rescore report\n")
print(f"Overall geomean speedup vs std across {len(rows)} cells: **{gm(olds):.2f}x (v1) -> {gm(news):.2f}x (v2)**.\n")
print("## Speedup vs std per distribution (geomean across cells, v2, uncapped)\n")
print("| Distribution | Geomean speedup | Cells slower than std |")
print("| :--- | ---: | ---: |")
for k in sorted(per_dist, key=lambda k: gm(per_dist[k])):
    v = per_dist[k]
    print(f"| `{k}` | {gm(v):.2f}x | {sum(1 for x in v if x < 1.0)}/{len(v)} |")
print("\n## Per cell\n")
print("| Cell | v1 vs std | v2 vs std | Change | v2 `uniform_random` | v2 worst distribution |")
print("| :--- | ---: | ---: | ---: | ---: | :--- |")
for c, o, n, rnd, worst in rows:
    ch = f"{(n / o - 1) * 100:+.0f}%" if o and n else "—"
    w = f"`{worst[0]}` {1.0 / worst[1]:.2f}x" if worst else "—"
    fmt = lambda x: f"{x:.2f}x" if x else "—"
    print(f"| `{c}` | {fmt(o)} | {fmt(n)} | {ch} | {fmt(rnd)} | {w} |")

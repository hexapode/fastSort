#!/usr/bin/env python3
"""Shared scorecard helpers (suite v2).

Scorecards are JSON with one entry per line, which the Rust harness parses line by line, so every
writer must go through `write_scorecard` (it preserves all entry fields, e.g. `rand`/`cycles`).

Subcommands (used by the GitHub workflows):
  merge   BASE CAND "t1 t2"        copy CAND entries for the targets into BASE when new or better
  merge-into DST SRC target        put SRC's entry for target into DST (adopting SRC's suite/seed)
  rebase  LATEST CAND "t1 t2" OUT  LATEST entries overridden by CAND for the targets -> OUT
"""
import json
import math
import subprocess
import sys

FIELD_ORDER = ["score", "hash", "rand", "cycles", "wall_secs", "cand_ms", "std_ms", "dists"]


def _fmt(v):
    if isinstance(v, float):
        return f"{v:.6f}" if abs(v) < 1e6 else f"{v:.0f}"
    return json.dumps(v, sort_keys=True)


def write_scorecard(path, data):
    entries = data.get("entries", {})
    lines = ["{", f'  "mode": {json.dumps(data.get("mode", "unknown"))},', f'  "seed": {int(data.get("seed", 0))},']
    for k in ("suite", "speedup_cap"):
        if k in data:
            lines.append(f'  "{k}": {json.dumps(data[k])},')
    lines.append('  "entries": {')
    keys = sorted(entries)
    for i, k in enumerate(keys):
        e = entries[k]
        fields = [f for f in FIELD_ORDER if f in e] + sorted(f for f in e if f not in FIELD_ORDER)
        body = ", ".join(f'"{f}": {_fmt(e[f])}' for f in fields)
        lines.append(f'    "{k}": {{ {body} }}' + ("," if i + 1 < len(keys) else ""))
    lines += ["  }", "}", ""]
    with open(path, "w") as f:
        f.write("\n".join(lines))


def load(path):
    with open(path) as f:
        return json.load(f)


def suite(bin_path="./target/release/harness"):
    return json.loads(subprocess.check_output([bin_path, "dists"], text=True))


def capped_score(ratios, suite_info):
    """Weighted geomean of per-distribution cost ratios (lower is better), each floored at 1/cap."""
    cap = suite_info["speedup_cap"]
    weights = {d["name"]: d["weight"] for d in suite_info["dists"]}
    num = sum(weights[d] * math.log(max(r, 1.0 / cap)) for d, r in ratios.items())
    den = sum(weights[d] for d in ratios)
    return math.exp(num / den)


def cmd_merge(base_p, cand_p, targets_s):
    base, cand = load(base_p), load(cand_p)
    if base.get("mode") != cand.get("mode") or base.get("seed") != cand.get("seed"):
        raise SystemExit(f"refusing to merge scorecards from different suites/seeds ({base_p} vs {cand_p})")
    targets = set(targets_s.split()) if targets_s.strip() else set(cand["entries"])
    for k in targets:
        v = cand["entries"].get(k)
        if v is None:
            continue
        cur = base["entries"].get(k)
        if cur is None or v["score"] < cur["score"] or "cand_ms" not in cur and "cand_ms" in v:
            base["entries"][k] = v
    write_scorecard(base_p, base)


def cmd_merge_into(dst_p, src_p, target):
    """Unconditionally put SRC's entry for TARGET into DST, adopting SRC's suite/seed identity so a
    stale DST (other suite or seed) can never be compared as if it were current."""
    dst, src = load(dst_p), load(src_p)
    dst["entries"][target] = src["entries"][target]
    for k in ("mode", "seed", "suite", "speedup_cap"):
        if k in src:
            dst[k] = src[k]
    write_scorecard(dst_p, dst)


def cmd_rebase(latest_p, cand_p, targets_s, out_p):
    latest, cand = load(latest_p), load(cand_p)
    merged = dict(latest["entries"])
    for t in targets_s.split():
        if t in cand["entries"]:
            merged[t] = cand["entries"][t]
    cand["entries"] = merged
    write_scorecard(out_p, cand)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(2)
    cmd = sys.argv[1]
    if cmd == "merge":
        cmd_merge(sys.argv[2], sys.argv[3], sys.argv[4] if len(sys.argv) > 4 else "")
    elif cmd == "merge-into":
        cmd_merge_into(sys.argv[2], sys.argv[3], sys.argv[4])
    elif cmd == "rebase":
        cmd_rebase(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5])
    else:
        print(__doc__)
        sys.exit(2)

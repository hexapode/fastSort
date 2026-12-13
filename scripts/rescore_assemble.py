#!/usr/bin/env python3
"""Merges the per-job outputs of the `Rescore Leaderboard` workflow into the three scorecards."""
import glob
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from scorecard_tools import write_scorecard  # noqa: E402

parts = sys.argv[1] if len(sys.argv) > 1 else "parts"


def combine(pattern, out):
    docs = [json.load(open(p)) for p in sorted(glob.glob(os.path.join(parts, pattern)))]
    if not docs:
        print(f"WARNING: no parts for {out}; leaving it untouched", file=sys.stderr)
        return
    ids = {(d["mode"], d["seed"]) for d in docs}
    if len(ids) != 1:
        raise SystemExit(f"inconsistent suites/seeds in parts for {out}: {ids}")
    merged = {k: v for k, v in docs[0].items() if k != "entries"}
    merged["entries"] = {}
    for d in docs:
        merged["entries"].update(d["entries"])
    write_scorecard(out, merged)
    print(f"{out}: {len(merged['entries'])} entries from {len(docs)} part(s)")


combine("std-*/std_*.json", "scorecard.std.json")
combine("cg-*/cg_*.json", "scorecard.callgrind.json")
combine("scale-*/scale_*.json", "scorecard.scale.json")

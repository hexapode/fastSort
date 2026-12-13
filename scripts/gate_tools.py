#!/usr/bin/env python3
"""PR-gate helpers for suite v2 (priority rescoring of stale baselines).

A committed baseline entry is VALID for a target when the scorecard was measured with the current
suite (`mode`) and seed fingerprint AND its `hash` matches origin/main's current version of the
target file. Otherwise the gate re-measures main's version itself before judging the PR, so
validation never waits for a full leaderboard rescore.

  stale     BASE MODE SEED_ID "targets"              -> targets needing a fresh baseline (exist on main)
  gate-base BASE MEASURED MODE SEED_ID "targets" OUT -> baseline restricted to the targets
  only      CAND "targets" OUT                       -> candidate restricted to the targets
  recheck   LATEST GATE_BASE GATE_CAND "targets" MIN_GAIN
                                                     -> exit 1 if a newer valid entry on main beats us
  sync      BASE GATE_CAND "targets"                 -> after merge: write targets into BASE (converting
                                                        a stale-suite BASE to the candidate's identity)
  rescore-merge LATEST RESCORED OUT                  -> combine a full rescore with entries PRs
                                                        measured since it started, by file hash
"""
import json
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from scorecard_tools import write_scorecard  # noqa: E402

ALGOS = "fast_sort/src/algos"


def fnv1a_128(data: bytes) -> str:
    h = 0x6C62272E07BB014262B821756295C58D
    prime = 0x0000000001000000000000000000013B
    mask = (1 << 128) - 1
    for b in data:
        h ^= b
        h = (h * prime) & mask
    return f"{h:032x}"


def main_hash(target, ref="origin/main"):
    try:
        blob = subprocess.check_output(["git", "show", f"{ref}:{ALGOS}/{target}.rs"], stderr=subprocess.DEVNULL)
    except subprocess.CalledProcessError:
        return None
    return fnv1a_128(blob)


def worktree_hash(target):
    path = os.path.join(ALGOS, f"{target}.rs")
    return fnv1a_128(open(path, "rb").read()) if os.path.isfile(path) else None


def load(path):
    if not path or not os.path.isfile(path):
        return {"mode": "", "seed": 0, "entries": {}}
    return json.load(open(path))


def same_identity(a, b):
    return a.get("mode") == b.get("mode") and a.get("seed") == b.get("seed")


def valid_entry(doc, mode, seed_id, target, expected_hash):
    if doc.get("mode") != mode or doc.get("seed") != seed_id:
        return None
    e = doc.get("entries", {}).get(target)
    return e if e and e.get("hash") == expected_hash else None


def cmd_stale(base_p, mode, seed_id, targets):
    base = load(base_p)
    out = []
    for t in targets.split():
        h = main_hash(t)
        if h is None:
            continue  # brand-new cell: no baseline exists on main
        if valid_entry(base, mode, int(seed_id), t, h) is None:
            out.append(t)
    print(" ".join(out))


def cmd_gate_base(base_p, measured_p, mode, seed_id, targets, out_p):
    base, measured = load(base_p), load(measured_p)
    seed_id = int(seed_id)
    entries = {}
    for t in targets.split():
        h = main_hash(t)
        if h is None:
            continue
        e = valid_entry(base, mode, seed_id, t, h) or valid_entry(measured, mode, seed_id, t, h)
        if e is None:
            raise SystemExit(f"no valid baseline for {t} (expected main hash {h})")
        entries[t] = e
    write_scorecard(out_p, {"mode": mode, "seed": seed_id, "entries": entries})


def cmd_only(cand_p, targets, out_p):
    cand = load(cand_p)
    keep = set(targets.split())
    cand["entries"] = {k: v for k, v in cand["entries"].items() if k in keep}
    write_scorecard(out_p, cand)


def cmd_recheck(latest_p, gate_base_p, gate_cand_p, targets, min_gain):
    latest, base, cand = load(latest_p), load(gate_base_p), load(gate_cand_p)
    min_gain = float(min_gain)
    failed = []
    for t in targets.split():
        c = cand["entries"].get(t)
        if c is None:
            continue
        h_now = main_hash(t)
        b = base["entries"].get(t)
        if h_now is None or (b and b.get("hash") == h_now):
            continue  # main's version of the target is the one we were compared against
        newer = valid_entry(latest, cand["mode"], cand["seed"], t, h_now)
        if newer is None:
            failed.append(f"{t}: changed on main since evaluation and has no current-suite score yet; re-run the gate")
        elif (newer["score"] - c["score"]) / newer["score"] < min_gain:
            failed.append(f"{t}: main now scores {newer['score']:.6f}; this PR's {c['score']:.6f} is not {min_gain:.2%} better")
    if failed:
        print("SUPERSEDED:\n  - " + "\n  - ".join(failed))
        sys.exit(1)
    print("Recheck OK: no newer frontier on main for the evaluated targets.")


def cmd_sync(base_p, gate_cand_p, targets):
    base, cand = load(base_p), load(gate_cand_p)
    if not same_identity(base, cand):
        # Suite/seed changed: drop stale entries (they are re-measured by PRs or the rescore).
        base = {k: v for k, v in cand.items() if k != "entries"}
        base["entries"] = {}
        old = load(base_p)
        if same_identity(old, cand):
            base["entries"] = old["entries"]
    for t in targets.split():
        if t in cand["entries"]:
            base["entries"][t] = cand["entries"][t]  # the PR's file IS main's file for t now
    write_scorecard(base_p, base)


def cmd_rescore_merge(latest_p, rescored_p, out_p):
    """Per target, keep whichever entry matches the target file currently in the work tree:
    a PR-measured entry committed while the rescore ran beats the rescore's older measurement."""
    latest, rescored = load(latest_p), load(rescored_p)
    out = {k: v for k, v in rescored.items() if k != "entries"}
    out["entries"] = {}
    names = set(rescored["entries"]) | (set(latest.get("entries", {})) if same_identity(latest, rescored) else set())
    dropped = []
    for t in sorted(names):
        h = worktree_hash(t)
        cur = latest["entries"].get(t) if same_identity(latest, rescored) else None
        if cur and cur.get("hash") == h:
            out["entries"][t] = cur
        elif rescored["entries"].get(t, {}).get("hash") == h:
            out["entries"][t] = rescored["entries"][t]
        else:
            dropped.append(t)
    write_scorecard(out_p, out)
    if dropped:
        print(f"{out_p}: {len(dropped)} target(s) changed during the rescore and await a PR/backfill: {dropped}")


if __name__ == "__main__":
    cmd, args = sys.argv[1], sys.argv[2:]
    {
        "stale": cmd_stale,
        "gate-base": cmd_gate_base,
        "only": cmd_only,
        "recheck": cmd_recheck,
        "sync": cmd_sync,
        "rescore-merge": cmd_rescore_merge,
    }[cmd](*args)

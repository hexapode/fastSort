#!/usr/bin/env bash
# Deterministic, zero-noise, PARALLEL & INCREMENTAL Callgrind evaluation (suite v2).
# - Each target is measured PER DISTRIBUTION (20 Callgrind runs per cell, all CPU cores).
# - Score = weighted geometric mean over distributions of (candidate cycles / std cycles), each
#   ratio floored at 1/SPEEDUP_CAP (see `harness dists`). Lower is better; README shows 1/score.
# - `rand` = uniform_random ratio alone (the gate refuses regressions on it); `cycles` = raw total.
# - Enforces a 250%-of-previous-wall-clock timeout per run (floor 120s) once a v2 baseline exists.
# - FASTSORT_ONLY_TARGETS limits the run to those targets and preserves other baseline entries.
# - Needs the per-distribution std reference (scorecard.std.json, same seed). Missing or
#   mismatched (type, size) pairs are measured first via eval_std_callgrind.sh.
set -euo pipefail

SEED="${1:-42}"
OUT_JSON="${2:-scorecard.callgrind.json}"
BASELINE_JSON="${3:-}"
STD_JSON="${FASTSORT_STD_JSON:-scorecard.std.json}"
BIN="./target/release/harness"
JOBS="${FASTSORT_JOBS:-$(nproc 2>/dev/null || echo 4)}"
SCRIPTS="$(cd "$(dirname "$0")" && pwd)"
NO_ASLR=""
if command -v setarch >/dev/null 2>&1 && setarch "$(uname -m)" -R true 2>/dev/null; then
  NO_ASLR="setarch $(uname -m) -R"
fi

if ! command -v valgrind >/dev/null 2>&1; then
  echo "Error: valgrind not found. Run via Docker:" >&2
  echo "  docker build -t fastsort-eval . && docker run --rm -v \$PWD:/out fastsort-eval 42 /out/scorecard.callgrind.json" >&2
  exit 1
fi

"$BIN" lint
SEED_ID="$("$BIN" seed-id --seed "$SEED")"
MODE="callgrind_capped_weighted_v2"

if [ -n "${FASTSORT_ONLY_TARGETS:-}" ]; then
  read -r -a TARGETS <<< "$FASTSORT_ONLY_TARGETS"
  for T in "${TARGETS[@]}"; do
    "$BIN" verify --seed "$SEED" --filter "$T"
  done
else
  "$BIN" verify --seed "$SEED"
  TARGETS=(
    int_1k_1k int_10k_1k int_10k_10k int_100k_1k int_100k_10k int_100k_100k int_1m_1k int_1m_10k int_1m_100k int_1m_1m
    float_1k_1k float_10k_1k float_10k_10k float_100k_1k float_100k_10k float_100k_100k float_1m_1k float_1m_10k float_1m_100k float_1m_1m
    str_1k_1k str_10k_1k str_10k_10k str_100k_1k str_100k_10k str_100k_100k str_1m_1k str_1m_10k str_1m_100k str_1m_1m
    by_1k_1k by_10k_1k by_10k_10k by_100k_1k by_100k_10k by_100k_100k by_1m_1k by_1m_10k by_1m_100k by_1m_1m
  )
fi

# Make sure the std reference covers every needed (type, size) pair for this seed.
NEEDED_PAIRS="$(printf '%s\n' "${TARGETS[@]}" | awk -F_ '{print $1"_"$2"_"$2}' | sort -u | tr '\n' ' ')"
MISSING_PAIRS="$(python3 - "$STD_JSON" "$SEED_ID" "$NEEDED_PAIRS" <<'PY'
import json, os, sys
path, seed_id, pairs = sys.argv[1], int(sys.argv[2]), sys.argv[3].split()
ok = {}
if os.path.isfile(path):
    d = json.load(open(path))
    if d.get("mode") == "callgrind_std_reference_v2" and d.get("seed") == seed_id:
        ok = d.get("entries", {})
print(" ".join(p for p in pairs if "dists" not in ok.get(p, {})))
PY
)"
if [ -n "${MISSING_PAIRS// /}" ]; then
  echo "Measuring std reference for: $MISSING_PAIRS"
  FASTSORT_ONLY_PAIRS="$MISSING_PAIRS" "$SCRIPTS/eval_std_callgrind.sh" "$SEED" "$STD_JSON"
fi

mapfile -t DISTS < <("$BIN" dists | python3 -c 'import json,sys; [print(d["name"]) for d in json.load(sys.stdin)["dists"]]')

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

# Decide per target: CACHED (unchanged file, same suite+seed) or RUN (with timeout).
PLAN="$(python3 - "${BASELINE_JSON:-}" "$MODE" "$SEED_ID" "${TARGETS[@]}" <<'PY'
import json, math, os, subprocess, sys
base_p, mode, seed_id, targets = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4:]
entries = {}
if base_p and os.path.isfile(base_p):
    d = json.load(open(base_p))
    if d.get("mode") == mode and d.get("seed") == seed_id:
        entries = d.get("entries", {})
for t in targets:
    h = subprocess.check_output(["./target/release/harness", "hash", "--target", t], text=True).strip()
    e = entries.get(t)
    wall = float(e.get("wall_secs", 0.0)) if e else 0.0
    timeout_s = max(120, math.ceil(wall * 2.5)) if wall > 0 else 3600
    print(t, h, "CACHED" if e and e.get("hash") == h else "RUN", timeout_s)
PY
)"
echo "$PLAN" > "$TMP_DIR/plan.txt"

eval_one() {
  local T="$1" D="$2" TO="$3"
  local CG_OUT="$TMP_DIR/${T}__${D}.cg"
  local T_START T_END
  T_START="$(date +%s.%N)"
  if ! timeout --kill-after=10 "$TO" \
    $NO_ASLR valgrind --tool=callgrind \
      --cache-sim=yes --branch-sim=yes \
      --I1=32768,8,64 --D1=32768,8,64 --LL=8388608,16,64 \
      --collect-atstart=no \
      --toggle-collect="fast_sort::algos::${T}::sort_${T}" \
      --toggle-collect="fast_sort::algos::${T}::sort_${T}<*" \
      --callgrind-out-file="$CG_OUT" \
      "$BIN" exec --target "$T" --seed "$SEED" --dist "$D" >/dev/null 2>&1; then
    echo "  ERROR: ${T} on ${D} failed or exceeded the timeout (${TO}s)!" >&2
    return 1
  fi
  T_END="$(date +%s.%N)"
  python3 "$SCRIPTS/cg_cycles.py" "$CG_OUT" > "$TMP_DIR/${T}__${D}.res"
  python3 -c "print(f'{${T_END} - ${T_START}:.2f}')" > "$TMP_DIR/${T}__${D}.wall"
  rm -f "$CG_OUT"
}
export -f eval_one
export BIN SEED TMP_DIR NO_ASLR SCRIPTS

while read -r T H STATUS TO; do
  if [ "$STATUS" = "RUN" ]; then
    for D in "${DISTS[@]}"; do echo "$T $D $TO"; done
  else
    printf "  %-16s [CACHED]\n" "$T" >&2
  fi
done < "$TMP_DIR/plan.txt" | xargs -P "$JOBS" -n 3 bash -c 'eval_one "$1" "$2" "$3"' _

python3 - "$SEED_ID" "$OUT_JSON" "${BASELINE_JSON:-}" "$TMP_DIR" "$STD_JSON" "$MODE" "$JOBS" <<'PY'
import json, os, sys
sys.path.insert(0, "scripts")
from scorecard_tools import write_scorecard, suite, capped_score

seed_id, out_json, base_p, tmp, std_p, mode, jobs = int(sys.argv[1]), *sys.argv[2:]
suite_info = suite()
std = json.load(open(std_p))["entries"]
data = {"mode": mode, "seed": seed_id, "suite": suite_info["suite"], "speedup_cap": suite_info["speedup_cap"], "entries": {}}
if base_p and os.path.isfile(base_p):
    b = json.load(open(base_p))
    if b.get("mode") == mode and b.get("seed") == seed_id:
        data["entries"].update(b.get("entries", {}))

ran = cached = 0
for line in open(os.path.join(tmp, "plan.txt")):
    t, h, status, _ = line.split()
    if status == "CACHED":
        cached += 1
        continue
    cyc, wall, ratios = {}, 0.0, {}
    for d in suite_info["dists"]:
        name = d["name"]
        cyc[name] = float(open(os.path.join(tmp, f"{t}__{name}.res")).read())
        wall += float(open(os.path.join(tmp, f"{t}__{name}.wall")).read())
        ratios[name] = cyc[name] / std[t]["dists"][name]
    score = capped_score(ratios, suite_info)
    data["entries"][t] = {
        "score": score,
        "hash": h,
        "rand": ratios["uniform_random"],
        "cycles": sum(cyc.values()),
        "wall_secs": wall,
        "dists": {k: round(v, 6) for k, v in ratios.items()},
    }
    print(f"  {t:<16} -> {1/score:.3f}x vs std (capped, weighted); uniform_random {1/ratios['uniform_random']:.3f}x; {sum(cyc.values()):,.0f} cycles")
    ran += 1
write_scorecard(out_json, data)
print(f"Summary: {ran} evaluated, {cached} skipped (unchanged hash) across {jobs} parallel jobs. Wrote {out_json}")
PY

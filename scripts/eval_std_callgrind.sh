#!/usr/bin/env bash
# Deterministic Callgrind reference for Rust's `slice::sort_unstable`, PER DISTRIBUTION (suite v2).
# Measures the 16 unique (type, input_size) pairs x 20 distributions in parallel and writes
# `scorecard.std.json`: { entries: { <cell>: { score: <total cycles>, dists: { <dist>: <cycles> } } } }.
# Every cell shares the reference of its (type, input_size) pair.
#
#   FASTSORT_ONLY_PAIRS="int_1m_1m str_100k_100k"  restricts the run (used by the PR gate when the
#   committed reference was measured with another seed) and MERGES into an existing OUT_JSON.
set -euo pipefail

SEED="${1:-42}"
OUT_JSON="${2:-scorecard.std.json}"
BIN="./target/release/harness"
JOBS="${FASTSORT_JOBS:-$(nproc 2>/dev/null || echo 4)}"
SCRIPTS="$(cd "$(dirname "$0")" && pwd)"
NO_ASLR=""
if command -v setarch >/dev/null 2>&1 && setarch "$(uname -m)" -R true 2>/dev/null; then
  NO_ASLR="setarch $(uname -m) -R"
fi

ALL_PAIRS=(
  int_1k_1k int_10k_10k int_100k_100k int_1m_1m
  float_1k_1k float_10k_10k float_100k_100k float_1m_1m
  str_1k_1k str_10k_10k str_100k_100k str_1m_1m
  by_1k_1k by_10k_10k by_100k_100k by_1m_1m
)
if [ -n "${FASTSORT_ONLY_PAIRS:-}" ]; then
  read -r -a PAIRS <<< "$FASTSORT_ONLY_PAIRS"
else
  PAIRS=("${ALL_PAIRS[@]}")
fi
mapfile -t DISTS < <("$BIN" dists | python3 -c 'import json,sys; [print(d["name"]) for d in json.load(sys.stdin)["dists"]]')

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

eval_std_one() {
  local T="$1" D="$2"
  local CG_OUT="$TMP_DIR/${T}__${D}.cg"
  $NO_ASLR valgrind --tool=callgrind \
    --cache-sim=yes --branch-sim=yes \
    --I1=32768,8,64 --D1=32768,8,64 --LL=8388608,16,64 \
    --collect-atstart=no \
    --toggle-collect="harness::bench::std_sort_*" \
    --callgrind-out-file="$CG_OUT" \
    "$BIN" exec --target "$T" --seed "$SEED" --dist "$D" --mode std >/dev/null 2>&1
  python3 "$SCRIPTS/cg_cycles.py" "$CG_OUT" > "$TMP_DIR/${T}__${D}.res"
  rm -f "$CG_OUT"
  printf "  std %-16s %-22s -> %s est. cycles\n" "$T" "$D" "$(cat "$TMP_DIR/${T}__${D}.res")"
}
export -f eval_std_one
export BIN SEED TMP_DIR NO_ASLR SCRIPTS

for T in "${PAIRS[@]}"; do for D in "${DISTS[@]}"; do echo "$T $D"; done; done \
  | xargs -P "$JOBS" -n 2 bash -c 'eval_std_one "$1" "$2"' _

python3 - "$TMP_DIR" "$OUT_JSON" "$("$BIN" seed-id --seed "$SEED")" "${PAIRS[*]}" <<'PY'
import glob, json, os, sys
sys.path.insert(0, "scripts")
from scorecard_tools import write_scorecard, suite

tmp, out, seed_id, pairs = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4].split()
suite_info = suite()
data = {"mode": "callgrind_std_reference_v2", "seed": seed_id, "suite": suite_info["suite"], "entries": {}}
if os.path.isfile(out):
    old = json.load(open(out))
    if old.get("mode") == data["mode"] and old.get("seed") == seed_id:
        data["entries"] = old.get("entries", {})

ref = {}
for p in pairs:
    dists = {}
    for d in suite_info["dists"]:
        dists[d["name"]] = float(open(os.path.join(tmp, f"{p}__{d['name']}.res")).read())
    ref[p] = dists

# Every Callgrind cell maps to the reference of its (type, input_size) pair.
sizes = {"1k": ["1k"], "10k": ["1k", "10k"], "100k": ["1k", "10k", "100k"], "1m": ["1k", "10k", "100k", "1m"]}
for p, dists in ref.items():
    dtype, n, _ = p.split("_")
    for mem in sizes[n]:
        data["entries"][f"{dtype}_{n}_{mem}"] = {"score": sum(dists.values()), "dists": dists}
write_scorecard(out, data)
print(f"Wrote {out} ({len(ref)} reference pairs x {len(suite_info['dists'])} distributions)")
PY

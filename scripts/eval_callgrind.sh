#!/usr/bin/env bash
# Deterministic, zero-noise, PARALLEL & INCREMENTAL evaluation using Valgrind Callgrind.
# - Runs across all CPU cores (0% determinism loss since Callgrind is load-independent).
# - Enforces a strict 250% previous-best wall-clock timeout per target (floor 120s) to prevent
#   infinite loops or O(N^2) regressions from burning GitHub Actions minutes.
# - When FASTSORT_ONLY_TARGETS is set (e.g. on PRs), evaluates ONLY those targets and
#   preserves all existing baseline entries in OUT_JSON.
set -euo pipefail

SEED="${1:-42}"
OUT_JSON="${2:-scorecard.callgrind.json}"
BASELINE_JSON="${3:-}"
BIN="./target/release/harness"
JOBS="${FASTSORT_JOBS:-$(nproc 2>/dev/null || echo 4)}"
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

if [ -n "${FASTSORT_ONLY_TARGETS:-}" ]; then
  read -r -a TARGETS <<< "$FASTSORT_ONLY_TARGETS"
  for T in "${TARGETS[@]}"; do
    "$BIN" verify --seed "$SEED" --filter "$T"
  done
else
  if [ -n "$BASELINE_JSON" ] && [ -f "$BASELINE_JSON" ]; then
    "$BIN" verify --seed "$SEED" --baseline "$BASELINE_JSON"
  else
    "$BIN" verify --seed "$SEED"
  fi

  TARGETS=(
    int_1k_1k int_10k_1k int_10k_10k int_100k_1k int_100k_10k int_100k_100k int_1m_1k int_1m_10k int_1m_100k int_1m_1m
    float_1k_1k float_10k_1k float_10k_10k float_100k_1k float_100k_10k float_100k_100k float_1m_1k float_1m_10k float_1m_100k float_1m_1m
    str_1k_1k str_10k_1k str_10k_10k str_100k_1k str_100k_10k str_100k_100k str_1m_1k str_1m_10k str_1m_100k str_1m_1m
    by_1k_1k by_10k_1k by_10k_10k by_100k_1k by_100k_10k by_100k_100k by_1m_1k by_1m_10k by_1m_100k by_1m_1m
  )
  if [ "${FASTSORT_FULL_CALLGRIND:-0}" = "1" ]; then
    TARGETS+=(
      int_10m_1k int_10m_1m int_10m_10m
      float_10m_1k float_10m_1m float_10m_10m
      str_10m_1k str_10m_1m str_10m_10m
      by_10m_1k by_10m_1m by_10m_10m
    )
  fi
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

eval_one() {
  local T="$1"
  local CUR_HASH
  CUR_HASH="$("$BIN" hash --target "$T")"
  local CACHED_INFO=""
  local TIMEOUT_SECS="2400"

  if [ -n "$BASELINE_JSON" ] && [ -f "$BASELINE_JSON" ]; then
    CACHED_INFO="$(python3 - "$BASELINE_JSON" "$T" "$CUR_HASH" <<'PY'
import json, math, sys
data = json.load(open(sys.argv[1]))
entry = data.get("entries", {}).get(sys.argv[2])
if entry:
    wall = float(entry.get("wall_secs", 0.0))
    timeout_s = max(120, math.ceil(wall * 2.5)) if wall > 0 else 2400
    if entry.get("collection") == "entry_v1" and entry.get("hash") == sys.argv[3]:
        print(f"CACHED {entry['score']:.6f} {wall:.2f} {timeout_s}")
    else:
        print(f"RUN 0.0 {wall:.2f} {timeout_s}")
PY
)"
  fi

  if [ -n "$CACHED_INFO" ]; then
    local STATUS SCORE PREV_WALL TO_S
    read -r STATUS SCORE PREV_WALL TO_S <<< "$CACHED_INFO"
    TIMEOUT_SECS="$TO_S"
    if [ "$STATUS" = "CACHED" ]; then
      printf "  %-16s -> %s est. cycles (%ss) [CACHED]\n" "$T" "$SCORE" "$PREV_WALL"
      printf '%s %s %s CACHED\n' "$SCORE" "$CUR_HASH" "$PREV_WALL" > "$TMP_DIR/${T}.res"
      return 0
    fi
  fi

  local CG_OUT="$TMP_DIR/${T}.cg"
  local T_START T_END WALL_SECS
  T_START="$(python3 -c 'import time; print(time.monotonic())')"

  # Toggle only at the public entry point. Matching nested helpers toggles
  # collection off inside the sort and undercounts non-inlined algorithm work.
  if ! timeout --kill-after=10 "${TIMEOUT_SECS}" \
    $NO_ASLR valgrind --tool=callgrind \
      --cache-sim=yes \
      --branch-sim=yes \
      --I1=32768,8,64 \
      --D1=32768,8,64 \
      --LL=8388608,16,64 \
      --collect-atstart=no \
      --toggle-collect="fast_sort::algos::${T}::sort_${T}" \
      --callgrind-out-file="$CG_OUT" \
      "$BIN" exec --target "$T" --seed "$SEED" >/dev/null 2>&1; then
    echo "  ERROR: ${T} failed or exceeded 250% timeout (${TIMEOUT_SECS}s)!" >&2
    return 1
  fi

  T_END="$(python3 -c 'import time; print(time.monotonic())')"
  WALL_SECS="$(python3 -c "print(f'{${T_END} - ${T_START}:.2f}')")"

  local EST_CYCLES
  EST_CYCLES="$(python3 - "$CG_OUT" <<'PY'
import sys
events, summary = [], []
with open(sys.argv[1]) as f:
    for line in f:
        if line.startswith("events:"):
            events = line.split()[1:]
        elif line.startswith("summary:"):
            summary = [int(x) for x in line.split()[1:]]
            break
m = dict(zip(events, summary))
ir = m.get("Ir", 0)
if ir <= 0:
    raise SystemExit("ERROR: Callgrind collected no instructions; check the entry selector")
l1 = m.get("D1mr", 0) + m.get("D1mw", 0) + m.get("I1mr", 0)
ll = m.get("DLmr", 0) + m.get("DLmw", 0) + m.get("ILmr", 0)
br = m.get("Bcm", 0) + m.get("Bim", 0)
print(f"{ir + 10 * l1 + 100 * ll + 20 * br:.6f}")
PY
)" || return 1
  printf "  %-16s -> %s est. cycles (%ss, limit=%ss) [EVALUATED]\n" "$T" "$EST_CYCLES" "$WALL_SECS" "$TIMEOUT_SECS"
  printf '%s %s %s EVALUATED\n' "$EST_CYCLES" "$CUR_HASH" "$WALL_SECS" > "$TMP_DIR/${T}.res"
}

export -f eval_one
export BIN SEED BASELINE_JSON TMP_DIR NO_ASLR

printf '%s\n' "${TARGETS[@]}" | xargs -P "$JOBS" -I {} bash -c 'eval_one "$1"' _ {}

python3 - "$SEED" "$OUT_JSON" "$BASELINE_JSON" "$TMP_DIR" "$JOBS" <<'PY'
import glob, json, os, sys

seed = int(sys.argv[1])
out_json = sys.argv[2]
baseline_json = sys.argv[3]
tmp_dir = sys.argv[4]
jobs = sys.argv[5]

entries = {}
if baseline_json and os.path.isfile(baseline_json):
    entries.update(json.load(open(baseline_json)).get("entries", {}))

ran = 0
cached = 0
for res_path in sorted(glob.glob(os.path.join(tmp_dir, "*.res"))):
    target = os.path.basename(res_path)[:-4]
    score_s, h, wall_s, mode = open(res_path).read().strip().split()
    entries[target] = {
        "score": float(score_s),
        "hash": h,
        "wall_secs": float(wall_s),
        "collection": "entry_v1",
    }
    if mode == "CACHED":
        cached += 1
    else:
        ran += 1

lines = [
    "{",
    '  "mode": "callgrind_entry_estimated_cycles",',
    f'  "seed": {seed},',
    '  "entries": {',
]
keys = sorted(entries.keys())
for idx, k in enumerate(keys):
    e = entries[k]
    comma = "," if idx + 1 < len(keys) else ""
    lines.append(
        f'    "{k}": {{ "score": {e["score"]:.6f}, "hash": "{e["hash"]}", "wall_secs": {e.get("wall_secs", 0.0):.2f}, "collection": "{e.get("collection", "legacy")}" }}{comma}'
    )
lines.extend(["  }", "}", ""])
open(out_json, "w").write("\n".join(lines))
print(f"Summary: {ran} evaluated, {cached} skipped (unchanged hash) across {jobs} parallel jobs. Wrote {out_json}")
PY

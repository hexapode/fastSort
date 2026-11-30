#!/usr/bin/env bash
# Deterministic, zero-noise, PARALLEL & INCREMENTAL evaluation using Valgrind Callgrind.
# - Runs across all CPU cores (0% determinism loss since Callgrind is load-independent).
# - Enforces a strict 250% previous-best wall-clock timeout per target (floor 30s) to prevent
#   infinite loops or O(N^2) regressions from burning GitHub Actions minutes.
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

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

eval_one() {
  local T="$1"
  local CUR_HASH
  CUR_HASH="$("$BIN" hash --target "$T")"
  local CACHED_INFO=""
  local TIMEOUT_SECS="1200"

  if [ -n "$BASELINE_JSON" ] && [ -f "$BASELINE_JSON" ]; then
    CACHED_INFO="$(python3 - "$BASELINE_JSON" "$T" "$CUR_HASH" <<'PY'
import json, math, sys
data = json.load(open(sys.argv[1]))
entry = data.get("entries", {}).get(sys.argv[2])
if entry:
    wall = float(entry.get("wall_secs", 0.0))
    timeout_s = max(120, math.ceil(wall * 2.5)) if wall > 0 else 1200
    if entry.get("hash") == sys.argv[3]:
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

  if ! timeout --kill-after=10 "${TIMEOUT_SECS}" \
    $NO_ASLR valgrind --tool=callgrind \
      --cache-sim=yes \
      --branch-sim=yes \
      --I1=32768,8,64 \
      --D1=32768,8,64 \
      --LL=8388608,16,64 \
      --collect-atstart=no \
      --toggle-collect="fast_sort::*" \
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
l1 = m.get("D1mr", 0) + m.get("D1mw", 0) + m.get("I1mr", 0)
ll = m.get("DLmr", 0) + m.get("DLmw", 0) + m.get("ILmr", 0)
br = m.get("Bcm", 0) + m.get("Bim", 0)
print(f"{ir + 10 * l1 + 100 * ll + 20 * br:.6f}")
PY
)"
  printf "  %-16s -> %s est. cycles (%ss, limit=%ss) [EVALUATED]\n" "$T" "$EST_CYCLES" "$WALL_SECS" "$TIMEOUT_SECS"
  printf '%s %s %s EVALUATED\n' "$EST_CYCLES" "$CUR_HASH" "$WALL_SECS" > "$TMP_DIR/${T}.res"
}

export -f eval_one
export BIN SEED BASELINE_JSON TMP_DIR NO_ASLR

printf '%s\n' "${TARGETS[@]}" | xargs -P "$JOBS" -I {} bash -c 'eval_one "$1"' _ {}

echo "{" > "$OUT_JSON"
echo "  \"mode\": \"callgrind_estimated_cycles\"," >> "$OUT_JSON"
echo "  \"seed\": $SEED," >> "$OUT_JSON"
echo "  \"entries\": {" >> "$OUT_JSON"

COUNT=${#TARGETS[@]}
IDX=0
RAN=0
CACHED=0

for T in "${TARGETS[@]}"; do
  IDX=$((IDX + 1))
  read -r EST_CYCLES CUR_HASH WALL_SECS MODE < "$TMP_DIR/${T}.res"
  if [ "$MODE" = "CACHED" ]; then
    CACHED=$((CACHED + 1))
  else
    RAN=$((RAN + 1))
  fi
  COMMA=","
  if [ "$IDX" -eq "$COUNT" ]; then
    COMMA=""
  fi
  echo "    \"$T\": { \"score\": ${EST_CYCLES}, \"hash\": \"${CUR_HASH}\", \"wall_secs\": ${WALL_SECS} }${COMMA}" >> "$OUT_JSON"
done

echo "  }" >> "$OUT_JSON"
echo "}" >> "$OUT_JSON"
echo "Summary: ${RAN} evaluated, ${CACHED} skipped (unchanged hash) across ${JOBS} parallel jobs. Wrote $OUT_JSON"

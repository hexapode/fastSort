#!/usr/bin/env bash
# One-time deterministic Callgrind reference measurement for Rust's `std::slice::sort_unstable`.
# Evaluates the 8 unique (type, input_size) pairs across all CPU cores (~2-4 min total) and
# populates `scorecard.std.json` so README.md shows exact `Rust std` cycles and `Nx` speedup.
set -euo pipefail

SEED="${1:-42}"
OUT_JSON="${2:-scorecard.std.json}"
BIN="./target/release/harness"
JOBS="${FASTSORT_JOBS:-$(nproc 2>/dev/null || echo 4)}"
NO_ASLR=""
if command -v setarch >/dev/null 2>&1 && setarch "$(uname -m)" -R true 2>/dev/null; then
  NO_ASLR="setarch $(uname -m) -R"
fi

UNIQUE_TARGETS=(
  int_1k_1k int_10k_10k int_100k_100k int_1m_1m
  float_1k_1k float_10k_10k float_100k_100k float_1m_1m
  str_1k_1k str_10k_10k str_100k_100k str_1m_1m
  by_1k_1k by_10k_10k by_100k_100k by_1m_1m
)

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

eval_std_one() {
  local T="$1"
  local CG_OUT="$TMP_DIR/${T}.cg"

  $NO_ASLR valgrind --tool=callgrind \
    --cache-sim=yes \
    --branch-sim=yes \
    --I1=32768,8,64 \
    --D1=32768,8,64 \
    --LL=8388608,16,64 \
    --collect-atstart=no \
    --toggle-collect="harness::bench::std_sort_*" \
    --callgrind-out-file="$CG_OUT" \
    "$BIN" exec --target "$T" --seed "$SEED" --mode std >/dev/null 2>&1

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
  printf "  std %-14s -> %s est. cycles\n" "$T" "$EST_CYCLES"
  printf '%s\n' "$EST_CYCLES" > "$TMP_DIR/${T}.res"
}

export -f eval_std_one
export BIN SEED TMP_DIR NO_ASLR

printf '%s\n' "${UNIQUE_TARGETS[@]}" | xargs -P "$JOBS" -I {} bash -c 'eval_std_one "$1"' _ {}

python3 - "$TMP_DIR" "$SEED" "$OUT_JSON" <<'PY'
import pathlib, sys
tmp = pathlib.Path(sys.argv[1])
seed = int(sys.argv[2])
out = pathlib.Path(sys.argv[3])

mapping = [
    ("int_1k_1k", "int_1k_1k"),
    ("int_10k_1k", "int_10k_10k"), ("int_10k_10k", "int_10k_10k"),
    ("int_100k_1k", "int_100k_100k"), ("int_100k_10k", "int_100k_100k"), ("int_100k_100k", "int_100k_100k"),
    ("int_1m_1k", "int_1m_1m"), ("int_1m_10k", "int_1m_1m"), ("int_1m_100k", "int_1m_1m"), ("int_1m_1m", "int_1m_1m"),
    ("float_1k_1k", "float_1k_1k"),
    ("float_10k_1k", "float_10k_10k"), ("float_10k_10k", "float_10k_10k"),
    ("float_100k_1k", "float_100k_100k"), ("float_100k_10k", "float_100k_100k"), ("float_100k_100k", "float_100k_100k"),
    ("float_1m_1k", "float_1m_1m"), ("float_1m_10k", "float_1m_1m"), ("float_1m_100k", "float_1m_1m"), ("float_1m_1m", "float_1m_1m"),
    ("str_1k_1k", "str_1k_1k"),
    ("str_10k_1k", "str_10k_10k"), ("str_10k_10k", "str_10k_10k"),
    ("str_100k_1k", "str_100k_100k"), ("str_100k_10k", "str_100k_100k"), ("str_100k_100k", "str_100k_100k"),
    ("str_1m_1k", "str_1m_1m"), ("str_1m_10k", "str_1m_1m"), ("str_1m_100k", "str_1m_1m"), ("str_1m_1m", "str_1m_1m"),
    ("by_1k_1k", "by_1k_1k"),
    ("by_10k_1k", "by_10k_10k"), ("by_10k_10k", "by_10k_10k"),
    ("by_100k_1k", "by_100k_100k"), ("by_100k_10k", "by_100k_100k"), ("by_100k_100k", "by_100k_100k"),
    ("by_1m_1k", "by_1m_1m"), ("by_1m_10k", "by_1m_1m"), ("by_1m_100k", "by_1m_1m"), ("by_1m_1m", "by_1m_1m"),
]

lines = ["{", '  "mode": "callgrind_std_reference",', f'  "seed": {seed},', '  "entries": {']
for idx, (target, src) in enumerate(mapping):
    val = float((tmp / f"{src}.res").read_text().strip())
    comma = "," if idx + 1 < len(mapping) else ""
    lines.append(f'    "{target}": {{ "score": {val:.6f} }}{comma}')
lines.extend(["  }", "}", ""])
out.write_text("\n".join(lines))
print(f"Wrote {out}")
PY

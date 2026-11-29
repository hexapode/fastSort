# fastSort

A **benchcoding** challenge and production-usable, zero-dependency, `#![no_std]`, `#![forbid(unsafe_code)]` Rust sorting library—organized as a **strictly isolated 3D matrix** of `(DataType, InputSize, MemBudget)`.

Repository: `https://github.com/hexapode/fastSort`

---

## Leaderboard & Frontier

<!-- LEADERBOARD_START -->
_Frontier will be populated automatically by GitHub Actions on the first `main` build._
<!-- LEADERBOARD_END -->

---

## Philosophy & Acceptance Rule

> **Every accepted contribution must strictly improve at least ONE `(type, input_size, mem_budget)` triplet function while regressing ZERO other triplets.**

### Strict Isolation & Smart Incremental Eval

Every single one of the **112 triplet functions** lives in its **own self-contained file** under `fast_sort/src/algos/<type>_<input_size>_<mem_budget>.rs` with **zero shared code** (`harness lint` forbids `crate::`, `super::`, and `mod ` inside `algos/*.rs`).

Because functions cannot share code:
* `scorecard.callgrind.json` records each triplet's **Estimated Cycles + content hash** of `algos/<target>.rs`.
* On PRs, **untouched functions are skipped in 0ms** and their cached scores are carried forward.
* If a PR improves $\ge 1$ modified triplet by $\ge 1\%$ with `0` regressions, GitHub Actions **automatically accepts and merges** it into `main` and updates the Leaderboard above.

---

### The 3D Matrix (`sort_<type>_<input_size>_<mem_budget>`)

* **Data Types (4):** `int` (`i64`), `float` (`f64`, `total_cmp`), `str` (`&str`, plus `sort_string` via `alloc`), `by` (generic `T` + comparator)
* **Input Sizes (7):** `1k`, `1m`, `10m`, `100m`, `1g`, `10g` (1–10 GB), `100g` (10–100 GB)
* **Memory Budgets (scratch $\le$ input size):** `1k`, `1m`, `10m`, `100m`, `1g`, `10g`, `100g`

| Input \ Budget | `1k` | `1m` | `10m` | `100m` | `1g` | `10g` | `100g` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **`1k`** | `*_1k_1k` | — | — | — | — | — | — |
| **`1m`** | `*_1m_1k` | `*_1m_1m` | — | — | — | — | — |
| **`10m`** | `*_10m_1k` | `*_10m_1m` | `*_10m_10m` | — | — | — | — |
| **`100m`** | `*_100m_1k` | `*_100m_1m` | `*_100m_10m` | `*_100m_100m` | — | — | — |
| **`1g`** | `*_1g_1k` | `*_1g_1m` | `*_1g_10m` | `*_1g_100m` | `*_1g_1g` | — | — |
| **`10g` (1–10 GB)** | `*_10g_1k` | `*_10g_1m` | `*_10g_10m` | `*_10g_100m` | `*_10g_1g` | `*_10g_10g` | — |
| **`100g` (10–100 GB)** | `*_100g_1k` | `*_100g_1m` | `*_100g_10m` | `*_100g_100m` | `*_100g_1g` | `*_100g_10g` | `*_100g_100g` |

---

## Anti-Cheat & Fairness Guardrails

Enforced automatically by `harness lint` and `harness verify`:
1. `#![no_std]` + `#![forbid(unsafe_code)]` — no inline `asm!`, no CPU-specific SIMD (`avx512`, `neon`), no UB.
2. Zero external dependencies in `fast_sort/Cargo.toml`.
3. Strict file isolation: no `crate::`, `super::`, or `mod ` inside `fast_sort/src/algos/*.rs`.
4. No delegating to `slice::sort*`, `BTreeMap`, `BTreeSet`, or `BinaryHeap`.
5. No `static` buffers, **zero heap allocations** inside any sort (`GuardedAllocator`), and **256 KB stack cap**.
6. Evaluated across **12 deterministic on-the-fly distributions** (0 bytes on disk: `uniform_random`, `zipf_power_law`, `sorted`, `reversed`, `nearly_sorted_1pct`, `nearly_sorted_5pct`, `append_tail`, `sorted_runs`, `few_unique_16`, `few_unique_sqrt`, `organ_pipe`, `sawtooth`).

---

## Quickstart

```bash
# 1. Anti-cheat + isolation lint (all 112 files)
cargo run --release --bin harness -- lint

# 2. Verify all 112 functions (or only changed files when --baseline is passed!)
cargo run --release --bin harness -- verify --seed 42

# 3. Fast local incremental benchmark (skips unchanged functions in 0ms!)
cargo run --release --bin harness -- bench --seed 42 \
  --baseline scorecard.baseline.json \
  --out scorecard.candidate.json

# 4. Enforce Pareto acceptance gate (>=1 triplet improved, 0 regressions)
cargo run --release --bin harness -- compare scorecard.baseline.json scorecard.candidate.json
```

### 100% Deterministic, Zero-Noise Eval (Docker + Callgrind)

```bash
docker build -t fastsort-eval .
docker run --rm -v "$PWD:/out" fastsort-eval 42 /out/scorecard.callgrind.json /out/scorecard.baseline.json
```

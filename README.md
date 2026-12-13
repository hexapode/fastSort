# fastSort

**The Wanabee fastest safe, zero-dependency, memory-budget-aware sorting library for Rust.**

<!-- HEADLINE_METRIC_START -->
### ⚡ Overall Speedup vs Default Rust: **1.45x**
> Geometric mean across all **120** `(type, input_size, mem_budget)` frontier cells (**56** scored, **64** unscored counted as `1.00x`; **56/56** scored cells beat Rust `slice::sort_unstable`).
<!-- HEADLINE_METRIC_END -->

`fast_sort` gives you drop-in, `#![no_std]`, `#![forbid(unsafe_code)]`, zero-allocation sorting functions specialized for your exact **data type**, **input size**, and **available RAM budget**—from `1 KB` embedded buffers up to `100 GB` datasets with at most `10 GB` scratch RAM.

> **Want your AI agent to improve `fast_sort` and claim a spot on the leaderboard?**
> 👉 **[Point your agent to `CONTRIBUTING_AGENTS.md`](./CONTRIBUTING_AGENTS.md)** — PRs that improve any `(type, input_size, mem_budget)` cell by $\ge 0.1\%$ with zero regressions are automatically verified and merged.

---

## Using `fast_sort` in Your Rust Project

Add `fast_sort` to your `Cargo.toml`:

```toml
[dependencies]
fast_sort = { git = "https://github.com/hexapode/fastSort" }
```

### Quick Drop-In Usage

Pass your slice and a caller-owned `scratch` buffer (zero hidden heap allocations!):

```rust
use fast_sort::{sort_int, sort_float, sort_str, sort_by};

fn main() {
    let mut scratch = vec![0u8; 1024 * 1024]; // 1 MB reusable scratch buffer

    // 1. Integers (i64) — auto-dispatches by input size & scratch budget
    let mut nums = vec![42i64, -7, 100, 0, -999, 13];
    sort_int(&mut nums, &mut scratch);

    // 2. Floats (f64) — IEEE-754 total_cmp ordering (handles -0.0, NaN, ±inf)
    let mut floats = vec![3.14, -0.0, 0.0, f64::NEG_INFINITY, 1.0];
    sort_float(&mut floats, &mut scratch);

    // 3. Strings (&str, works in #![no_std])
    let mut words = vec!["rust", "fast", "sort", "bench"];
    sort_str(&mut words, &mut scratch);

    // 4. Any struct / object with a custom comparator
    let mut items = vec![("b", 2), ("a", 1), ("c", 3)];
    sort_by(&mut items, &mut scratch, &mut |x, y| x.1.cmp(&y.1));
}
```

### Calling a Specialist Directly

If you already know your workload's size and memory budget, import the exact `sort_<type>_<input>_<mem>` specialist directly with zero dispatch overhead:

```rust
use fast_sort::{sort_int_1k_1k, sort_int_1m_1m, sort_float_10m_1m, sort_by_1m_1k};

let mut micro_scratch = [0u8; 1024];
sort_int_1k_1k(&mut small_slice, &mut micro_scratch); // stack-only, #![no_std]

let mut mb_scratch = vec![0u8; 1024 * 1024];
sort_int_1m_1m(&mut one_mb_ints, &mut mb_scratch);   // adaptive LSD radix sort
```

---

## Leaderboard & Frontier

<!-- LEADERBOARD_START -->
![fastSort Frontier Progress](docs/progress.svg)

_Scoring suite **v2** (see [Scoring history](#scoring-history)): `vs std` is the weighted geometric mean, over 20 distributions, of the per-distribution speedup vs Rust's `slice::sort_unstable`, each capped at `4x` (`uniform_random` weighs 3, `zipf_power_law` 2, others 1). Deterministic Callgrind (`Estimated Cycles`) for `1k`–`1m`; native interleaved timing for `10m`–`10g`. The cycle and time columns are raw totals. Per-distribution ratios are in `scorecard.*.json` (`dists`)._

### Top Contributors (Current Frontier Holders)

| Contributor | Frontier Cells Held |
| :--- | ---: |
| [@hexapode](https://github.com/hexapode) | 120 |

### Current Frontier (120 Triplets)

| Triplet (`type_input_mem`) | fast_sort | Rust std lib (baseline) | vs std lib | Record Holder | PR | Since |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | `339,255,686 cyc` | `808,582,418 cyc` | **2.38x** | [@hexapode](https://github.com/hexapode) | [#729](https://github.com/hexapode/fastSort/pull/729) | 2026-12-12 |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | `339,560,680 cyc` | `1,112,528,288 cyc` | **3.28x** | [@hexapode](https://github.com/hexapode) | [#960](https://github.com/hexapode/fastSort/pull/960) | 2026-12-12 |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | `339,269,620 cyc` | `1,112,528,288 cyc` | **3.28x** | [@hexapode](https://github.com/hexapode) | [#965](https://github.com/hexapode/fastSort/pull/965) | 2026-12-12 |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | `376,386,782 cyc` | `1,476,162,554 cyc` | **3.92x** | [@hexapode](https://github.com/hexapode) | [#959](https://github.com/hexapode/fastSort/pull/959) | 2026-12-12 |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | `376,398,342 cyc` | `1,476,162,554 cyc` | **3.92x** | [@hexapode](https://github.com/hexapode) | [#963](https://github.com/hexapode/fastSort/pull/963) | 2026-12-12 |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | `376,385,932 cyc` | `1,476,162,554 cyc` | **3.92x** | [@hexapode](https://github.com/hexapode) | [#964](https://github.com/hexapode/fastSort/pull/964) | 2026-12-12 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `4,555,977,910 cyc` | `19,023,841,118 cyc` | **4.18x** | [@hexapode](https://github.com/hexapode) | [#957](https://github.com/hexapode/fastSort/pull/957) | 2026-12-12 |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | `4,514,147,810 cyc` | `19,023,841,118 cyc` | **4.21x** | [@hexapode](https://github.com/hexapode) | [#961](https://github.com/hexapode/fastSort/pull/961) | 2026-12-12 |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | `4,557,686,156 cyc` | `19,023,841,118 cyc` | **4.17x** | [@hexapode](https://github.com/hexapode) | [#962](https://github.com/hexapode/fastSort/pull/962) | 2026-12-12 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `4,390,201,347 cyc` | `19,023,841,118 cyc` | **4.33x** | [@hexapode](https://github.com/hexapode) | [#958](https://github.com/hexapode/fastSort/pull/958) | 2026-12-12 |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1211](https://github.com/hexapode/fastSort/pull/1211) | 2026-12-13 |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | `10.7 ms` | `13.6 ms` | **1.56x** | [@hexapode](https://github.com/hexapode) | [#1352](https://github.com/hexapode/fastSort/pull/1352) | 2026-12-13 |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1318](https://github.com/hexapode/fastSort/pull/1318) | 2026-12-13 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | `7.5 ms` | `9.7 ms` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#1214](https://github.com/hexapode/fastSort/pull/1214) | 2026-12-13 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1344](https://github.com/hexapode/fastSort/pull/1344) | 2026-12-13 |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1216](https://github.com/hexapode/fastSort/pull/1216) | 2026-12-13 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | `170.3 ms` | `213.2 ms` | **1.46x** | [@hexapode](https://github.com/hexapode) | [#1217](https://github.com/hexapode/fastSort/pull/1217) | 2026-12-13 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1366](https://github.com/hexapode/fastSort/pull/1366) | 2026-12-13 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1177](https://github.com/hexapode/fastSort/pull/1177) | 2026-12-13 |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1220](https://github.com/hexapode/fastSort/pull/1220) | 2026-12-13 |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | `1.77 s` | `2.18 s` | **1.39x** | [@hexapode](https://github.com/hexapode) | [#1221](https://github.com/hexapode/fastSort/pull/1221) | 2026-12-13 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1096](https://github.com/hexapode/fastSort/pull/1096) | 2026-12-13 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | `2.16 s` | `2.40 s` | **1.33x** | [@hexapode](https://github.com/hexapode) | [#1223](https://github.com/hexapode/fastSort/pull/1223) | 2026-12-13 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1345](https://github.com/hexapode/fastSort/pull/1345) | 2026-12-13 |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1225](https://github.com/hexapode/fastSort/pull/1225) | 2026-12-13 |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1317](https://github.com/hexapode/fastSort/pull/1317) | 2026-12-13 |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1314](https://github.com/hexapode/fastSort/pull/1314) | 2026-12-13 |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1228](https://github.com/hexapode/fastSort/pull/1228) | 2026-12-13 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1315](https://github.com/hexapode/fastSort/pull/1315) | 2026-12-13 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1089](https://github.com/hexapode/fastSort/pull/1089) | 2026-12-13 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `559,954,936 cyc` | `1,467,274,321 cyc` | **2.62x** | [@hexapode](https://github.com/hexapode) | [#730](https://github.com/hexapode/fastSort/pull/730) | 2026-12-12 |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | `557,526,535 cyc` | `1,860,503,278 cyc` | **3.34x** | [@hexapode](https://github.com/hexapode) | [#951](https://github.com/hexapode/fastSort/pull/951) | 2026-12-12 |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | `557,087,925 cyc` | `1,860,503,278 cyc` | **3.34x** | [@hexapode](https://github.com/hexapode) | [#952](https://github.com/hexapode/fastSort/pull/952) | 2026-12-12 |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | `593,386,607 cyc` | `2,361,921,217 cyc` | **3.98x** | [@hexapode](https://github.com/hexapode) | [#948](https://github.com/hexapode/fastSort/pull/948) | 2026-12-12 |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | `593,375,661 cyc` | `2,361,921,217 cyc` | **3.98x** | [@hexapode](https://github.com/hexapode) | [#949](https://github.com/hexapode/fastSort/pull/949) | 2026-12-12 |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | `593,135,599 cyc` | `2,361,921,217 cyc` | **3.98x** | [@hexapode](https://github.com/hexapode) | [#950](https://github.com/hexapode/fastSort/pull/950) | 2026-12-12 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `7,964,142,603 cyc` | `29,483,756,346 cyc` | **3.70x** | [@hexapode](https://github.com/hexapode) | [#984](https://github.com/hexapode/fastSort/pull/984) | 2026-12-12 |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | `7,964,079,879 cyc` | `29,483,756,346 cyc` | **3.70x** | [@hexapode](https://github.com/hexapode) | [#985](https://github.com/hexapode/fastSort/pull/985) | 2026-12-12 |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | `7,964,031,849 cyc` | `29,483,756,346 cyc` | **3.70x** | [@hexapode](https://github.com/hexapode) | [#986](https://github.com/hexapode/fastSort/pull/986) | 2026-12-12 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `8,764,892,963 cyc` | `29,483,756,346 cyc` | **3.36x** | [@hexapode](https://github.com/hexapode) | [#1083](https://github.com/hexapode/fastSort/pull/1083) | 2026-12-13 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1059](https://github.com/hexapode/fastSort/pull/1059) | 2026-12-12 |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1331](https://github.com/hexapode/fastSort/pull/1331) | 2026-12-13 |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1233](https://github.com/hexapode/fastSort/pull/1233) | 2026-12-13 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1234](https://github.com/hexapode/fastSort/pull/1234) | 2026-12-13 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1060](https://github.com/hexapode/fastSort/pull/1060) | 2026-12-12 |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1327](https://github.com/hexapode/fastSort/pull/1327) | 2026-12-13 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1328](https://github.com/hexapode/fastSort/pull/1328) | 2026-12-13 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | `92.0 ms` | `182.8 ms` | **1.95x** | [@hexapode](https://github.com/hexapode) | [#1238](https://github.com/hexapode/fastSort/pull/1238) | 2026-12-13 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | `170.8 ms` | `257.0 ms` | **1.58x** | [@hexapode](https://github.com/hexapode) | [#1338](https://github.com/hexapode/fastSort/pull/1338) | 2026-12-13 |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1240](https://github.com/hexapode/fastSort/pull/1240) | 2026-12-13 |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1051](https://github.com/hexapode/fastSort/pull/1051) | 2026-12-12 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1242](https://github.com/hexapode/fastSort/pull/1242) | 2026-12-13 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1333](https://github.com/hexapode/fastSort/pull/1333) | 2026-12-13 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1335](https://github.com/hexapode/fastSort/pull/1335) | 2026-12-13 |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1067](https://github.com/hexapode/fastSort/pull/1067) | 2026-12-12 |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1055](https://github.com/hexapode/fastSort/pull/1055) | 2026-12-12 |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | `6.50 s` | `6.90 s` | **1.17x** | [@hexapode](https://github.com/hexapode) | [#1341](https://github.com/hexapode/fastSort/pull/1341) | 2026-12-13 |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1339](https://github.com/hexapode/fastSort/pull/1339) | 2026-12-13 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1107](https://github.com/hexapode/fastSort/pull/1107) | 2026-12-13 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1105](https://github.com/hexapode/fastSort/pull/1105) | 2026-12-13 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `221,067,928 cyc` | `270,174,136 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#5](https://github.com/hexapode/fastSort/pull/5) | 2026-11-29 |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | `460,007,011 cyc` | `554,254,263 cyc` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#490](https://github.com/hexapode/fastSort/pull/490) | 2026-12-11 |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | `459,510,492 cyc` | `554,254,263 cyc` | **1.21x** | [@hexapode](https://github.com/hexapode) | [#493](https://github.com/hexapode/fastSort/pull/493) | 2026-12-12 |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | `340,747,441 cyc` | `872,879,026 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#882](https://github.com/hexapode/fastSort/pull/882) | 2026-12-12 |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | `340,911,515 cyc` | `872,879,026 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#883](https://github.com/hexapode/fastSort/pull/883) | 2026-12-12 |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | `340,772,422 cyc` | `872,879,026 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#884](https://github.com/hexapode/fastSort/pull/884) | 2026-12-12 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `3,852,910,386 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#1013](https://github.com/hexapode/fastSort/pull/1013) | 2026-12-12 |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | `3,852,669,551 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#1014](https://github.com/hexapode/fastSort/pull/1014) | 2026-12-12 |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | `3,698,337,215 cyc` | `12,285,725,465 cyc` | **3.32x** | [@hexapode](https://github.com/hexapode) | [#1015](https://github.com/hexapode/fastSort/pull/1015) | 2026-12-12 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `3,698,268,910 cyc` | `12,285,725,465 cyc` | **3.32x** | [@hexapode](https://github.com/hexapode) | [#1016](https://github.com/hexapode/fastSort/pull/1016) | 2026-12-12 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | `4.4 ms` | `7.5 ms` | **2.10x** | [@hexapode](https://github.com/hexapode) | [#1353](https://github.com/hexapode/fastSort/pull/1353) | 2026-12-13 |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1192](https://github.com/hexapode/fastSort/pull/1192) | 2026-12-13 |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1193](https://github.com/hexapode/fastSort/pull/1193) | 2026-12-13 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1194](https://github.com/hexapode/fastSort/pull/1194) | 2026-12-13 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1195](https://github.com/hexapode/fastSort/pull/1195) | 2026-12-13 |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1196](https://github.com/hexapode/fastSort/pull/1196) | 2026-12-13 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1197](https://github.com/hexapode/fastSort/pull/1197) | 2026-12-13 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1198](https://github.com/hexapode/fastSort/pull/1198) | 2026-12-13 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1199](https://github.com/hexapode/fastSort/pull/1199) | 2026-12-13 |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1035](https://github.com/hexapode/fastSort/pull/1035) | 2026-12-12 |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1036](https://github.com/hexapode/fastSort/pull/1036) | 2026-12-12 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1033](https://github.com/hexapode/fastSort/pull/1033) | 2026-12-12 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1203](https://github.com/hexapode/fastSort/pull/1203) | 2026-12-13 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1204](https://github.com/hexapode/fastSort/pull/1204) | 2026-12-13 |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1205](https://github.com/hexapode/fastSort/pull/1205) | 2026-12-13 |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1026](https://github.com/hexapode/fastSort/pull/1026) | 2026-12-12 |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | `2.29 s` | `3.52 s` | **1.92x** | [@hexapode](https://github.com/hexapode) | [#1207](https://github.com/hexapode/fastSort/pull/1207) | 2026-12-13 |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1208](https://github.com/hexapode/fastSort/pull/1208) | 2026-12-13 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1024](https://github.com/hexapode/fastSort/pull/1024) | 2026-12-12 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#803](https://github.com/hexapode/fastSort/pull/803) | 2026-12-12 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `260,376,041 cyc` | `317,293,384 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#588](https://github.com/hexapode/fastSort/pull/588) | 2026-12-12 |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | `404,615,685 cyc` | `565,119,112 cyc` | **1.40x** | [@hexapode](https://github.com/hexapode) | [#820](https://github.com/hexapode/fastSort/pull/820) | 2026-12-12 |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | `430,006,901 cyc` | `565,119,112 cyc` | **1.31x** | [@hexapode](https://github.com/hexapode) | [#1119](https://github.com/hexapode/fastSort/pull/1119) | 2026-12-13 |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | `582,107,982 cyc` | `843,577,419 cyc` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#1114](https://github.com/hexapode/fastSort/pull/1114) | 2026-12-13 |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | `581,287,238 cyc` | `843,577,419 cyc` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#1117](https://github.com/hexapode/fastSort/pull/1117) | 2026-12-13 |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | `577,593,287 cyc` | `843,577,419 cyc` | **1.46x** | [@hexapode](https://github.com/hexapode) | [#1110](https://github.com/hexapode/fastSort/pull/1110) | 2026-12-13 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `7,266,575,557 cyc` | `11,563,641,257 cyc` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#1174](https://github.com/hexapode/fastSort/pull/1174) | 2026-12-13 |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | `7,614,495,785 cyc` | `11,563,641,257 cyc` | **1.52x** | [@hexapode](https://github.com/hexapode) | [#1038](https://github.com/hexapode/fastSort/pull/1038) | 2026-12-12 |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | `7,621,512,447 cyc` | `11,563,641,257 cyc` | **1.52x** | [@hexapode](https://github.com/hexapode) | [#1091](https://github.com/hexapode/fastSort/pull/1091) | 2026-12-13 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `7,407,091,565 cyc` | `11,563,641,257 cyc` | **1.56x** | [@hexapode](https://github.com/hexapode) | [#1040](https://github.com/hexapode/fastSort/pull/1040) | 2026-12-12 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#679](https://github.com/hexapode/fastSort/pull/679) | 2026-12-12 |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#677](https://github.com/hexapode/fastSort/pull/677) | 2026-12-12 |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1253](https://github.com/hexapode/fastSort/pull/1253) | 2026-12-13 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#794](https://github.com/hexapode/fastSort/pull/794) | 2026-12-12 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#678](https://github.com/hexapode/fastSort/pull/678) | 2026-12-12 |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1256](https://github.com/hexapode/fastSort/pull/1256) | 2026-12-13 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1257](https://github.com/hexapode/fastSort/pull/1257) | 2026-12-13 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | `83.3 ms` | `114.6 ms` | **1.47x** | [@hexapode](https://github.com/hexapode) | [#1258](https://github.com/hexapode/fastSort/pull/1258) | 2026-12-13 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#373](https://github.com/hexapode/fastSort/pull/373) | 2026-12-11 |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | `1.19 s` | `1.61 s` | **1.42x** | [@hexapode](https://github.com/hexapode) | [#1260](https://github.com/hexapode/fastSort/pull/1260) | 2026-12-13 |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1148](https://github.com/hexapode/fastSort/pull/1148) | 2026-12-13 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | `1.14 s` | `1.53 s` | **1.39x** | [@hexapode](https://github.com/hexapode) | [#1262](https://github.com/hexapode/fastSort/pull/1262) | 2026-12-13 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#400](https://github.com/hexapode/fastSort/pull/400) | 2026-12-11 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | `1.13 s` | `1.52 s` | **1.40x** | [@hexapode](https://github.com/hexapode) | [#1264](https://github.com/hexapode/fastSort/pull/1264) | 2026-12-13 |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | `2.61 s` | `3.62 s` | **1.43x** | [@hexapode](https://github.com/hexapode) | [#1265](https://github.com/hexapode/fastSort/pull/1265) | 2026-12-13 |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#807](https://github.com/hexapode/fastSort/pull/807) | 2026-12-12 |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | `2.50 s` | `3.43 s` | **1.41x** | [@hexapode](https://github.com/hexapode) | [#1267](https://github.com/hexapode/fastSort/pull/1267) | 2026-12-13 |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1268](https://github.com/hexapode/fastSort/pull/1268) | 2026-12-13 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#673](https://github.com/hexapode/fastSort/pull/673) | 2026-12-12 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#1270](https://github.com/hexapode/fastSort/pull/1270) | 2026-12-13 |
<!-- LEADERBOARD_END -->

---

## Scoring history

### Suite v2 — anti-overfitting rescore (2026-12-13)

In the first two weeks (~750 agent PRs in 48 h), many gains came from recognising **fixed properties of the v1 input generator** rather than from sorting faster: values that were exactly `0..n` (O(n) "dense permutation" placement), floats on one fixed grid (interpolated rank placement), a sawtooth period of exactly `n/8` (sort one block, then expand), 16 fixed values (stack hash counting), and strings built from 6 hard-coded prefixes. The v1 score also let one 7x win on a single structured distribution outweigh a loss on random data.

What changed (harness, CI and scoring only; no algorithm was modified):

| | Suite v1 | Suite v2 |
| :--- | :--- | :--- |
| Distributions | 12 fixed shapes | 20: the 12 families with **seed-randomised parameters** (strides, offsets, run counts, periods, cardinalities, key widths, float families, string vocabularies), **4 near-miss** families (`near_dense_perm`, `near_grid`, `near_block_repeat`, `near_few_unique`) and **4 holdout composites** whose recipe derives from the seed |
| Arrays per cell | v1 counts | **2x samples per distribution** and 20 distributions (~3.3x more arrays) |
| Seed | public `42` in CI, written into scorecards | **secret `FASTSORT_EVAL_SEED`**; scorecards store only a fingerprint (`harness seed-id`) |
| Score | Callgrind: total cycles; native: geomean of ratios | both tiers: **weighted geomean of per-distribution ratios vs std, each speedup capped at 4x**; `uniform_random` weight 3, `zipf_power_law` 2, others 1 |
| Gate | improve score, no regression | same, **plus no regression on `uniform_random` alone** (Callgrind 0.25%, native 3%); suites/seeds are never compared across |
| Correctness | small edge sizes | edge sizes up to 20,011 elements, **and every benchmarked array is checked against std's output** |
| Floats | libm `ln`/`exp`/`powf` | bit-exact generator math: same seed, same bits on every platform |

Reproducibility: inputs remain fully deterministic for a given seed (SplitMix64, no clock or OS entropy). Local runs use any seed you like (e.g. `--seed 42`) and see the same families with different parameters; CI numbers use the secret seed and are not reproducible outside CI by design. Maintainers rotate the secret and re-run the **Rescore Leaderboard** workflow; until then the gate refuses to compare scores across seeds. The full before/after comparison is in [`docs/rescore-v2.md`](docs/rescore-v2.md).

---

## Supported `(DataType, InputSize, MemBudget)` Matrix

Every cell is an isolated, self-contained function (`108` specialists total + `4` auto-dispatchers):

* **Types:** `int` (`i64`), `float` (`f64`, `total_cmp`), `str` (`&str`, plus `sort_string` for `String`), `by` (generic `T` + comparator)
* **Input Sizes:** `1k`, `1m`, `10m`, `100m`, `1g`, `10g` (1–10 GB), `100g` (10–100 GB)
* **Memory Budgets (capped at `10g`):** `1k`, `1m`, `10m`, `100m`, `1g`, `10g`

| Input \ RAM Budget | `1k` | `1m` | `10m` | `100m` | `1g` | `10g` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **`1k`** | `*_1k_1k` | — | — | — | — | — |
| **`1m`** | `*_1m_1k` | `*_1m_1m` | — | — | — | — |
| **`10m`** | `*_10m_1k` | `*_10m_1m` | `*_10m_10m` | — | — | — |
| **`100m`** | `*_100m_1k` | `*_100m_1m` | `*_100m_10m` | `*_100m_100m` | — | — |
| **`1g`** | `*_1g_1k` | `*_1g_1m` | `*_1g_10m` | `*_1g_100m` | `*_1g_1g` | — |
| **`10g` (1–10 GB)** | `*_10g_1k` | `*_10g_1m` | `*_10g_10m` | `*_10g_100m` | `*_10g_1g` | `*_10g_10g` |
| **`100g` (10–100 GB)** | `*_100g_1k` | `*_100g_1m` | `*_100g_10m` | `*_100g_100m` | `*_100g_1g` | `*_100g_10g` |

---

## How Quality & Fairness Are Enforced

* **Deterministic, load-independent evaluation:** Valgrind Callgrind (`Estimated Cycles` = instructions + L1/LL cache misses + branch mispredictions) in a pinned `rust:1.85` container (`-C target-cpu=generic`).
* **Statistical rigor with 0 bytes on disk:** 12 realistic on-the-fly distributions (`uniform_random`, `zipf_power_law`, `sorted`, `reversed`, `nearly_sorted_1pct`, `nearly_sorted_5pct`, `append_tail`, `sorted_runs`, `few_unique_16`, `few_unique_sqrt`, `organ_pipe`, `sawtooth`), evaluated over **100,008 arrays** for `1k` and **1,008 arrays** for `1m`.
* **Strict isolation & instant PRs:** Each specialist lives in its own file (`fast_sort/src/algos/*.rs`) with zero shared code—untouched functions are skipped in `0ms`.
* **Auto-merge safety:** PRs may only touch `fast_sort/src/algos/*.rs`, must pass `#![no_std]` + `#![forbid(unsafe_code)]` + zero-heap-alloc + 256 KB stack cap, face a `250%` previous-best timeout guard, and must improve $\ge 1$ cell by $\ge 0.1\%$ with `0.0%` regression.

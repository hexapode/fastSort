# fastSort

**The Wanabee fastest safe, zero-dependency, memory-budget-aware sorting library for Rust.**

<!-- HEADLINE_METRIC_START -->
### ⚡ Overall Speedup vs Default Rust: **1.91x**
> Geometric mean across all **120** `(type, input_size, mem_budget)` frontier cells (**119** scored, **1** unscored counted as `1.00x`; **119/119** scored cells beat Rust `slice::sort_unstable`).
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
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [#729](https://github.com/hexapode/fastSort/pull/729) | 2026-12-12 |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | `2,420,866,934 cyc` | `1,112,528,288 cyc` | **1.74x** | [@hexapode](https://github.com/hexapode) | [#2156](https://github.com/hexapode/fastSort/pull/2156) | 2026-12-14 |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | `2,421,028,662 cyc` | `1,112,528,288 cyc` | **1.74x** | [@hexapode](https://github.com/hexapode) | [#2158](https://github.com/hexapode/fastSort/pull/2158) | 2026-12-14 |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | `2,461,312,485 cyc` | `1,476,162,554 cyc` | **2.17x** | [@hexapode](https://github.com/hexapode) | [#2034](https://github.com/hexapode/fastSort/pull/2034) | 2026-12-13 |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | `2,460,746,896 cyc` | `1,476,162,554 cyc` | **2.17x** | [@hexapode](https://github.com/hexapode) | [#2028](https://github.com/hexapode/fastSort/pull/2028) | 2026-12-13 |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | `2,460,848,393 cyc` | `1,476,162,554 cyc` | **2.17x** | [@hexapode](https://github.com/hexapode) | [#2038](https://github.com/hexapode/fastSort/pull/2038) | 2026-12-13 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `26,857,526,162 cyc` | `19,023,841,118 cyc` | **2.38x** | [@hexapode](https://github.com/hexapode) | [#2046](https://github.com/hexapode/fastSort/pull/2046) | 2026-12-13 |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | `26,784,750,449 cyc` | `19,023,841,118 cyc` | **2.39x** | [@hexapode](https://github.com/hexapode) | [#2036](https://github.com/hexapode/fastSort/pull/2036) | 2026-12-13 |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | `27,079,522,426 cyc` | `19,023,841,118 cyc` | **2.37x** | [@hexapode](https://github.com/hexapode) | [#2037](https://github.com/hexapode/fastSort/pull/2037) | 2026-12-13 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `26,740,766,016 cyc` | `19,023,841,118 cyc` | **2.39x** | [@hexapode](https://github.com/hexapode) | [#2079](https://github.com/hexapode/fastSort/pull/2079) | 2026-12-13 |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | `6.0 ms` | `11.3 ms` | **2.02x** | [@hexapode](https://github.com/hexapode) | [#2246](https://github.com/hexapode/fastSort/pull/2246) | 2026-12-14 |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | `6.2 ms` | `12.6 ms` | **2.06x** | [@hexapode](https://github.com/hexapode) | [#2233](https://github.com/hexapode/fastSort/pull/2233) | 2026-12-14 |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | `7.7 ms` | `14.0 ms` | **1.96x** | [@hexapode](https://github.com/hexapode) | [#2242](https://github.com/hexapode/fastSort/pull/2242) | 2026-12-14 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | `7.6 ms` | `13.9 ms` | **1.87x** | [@hexapode](https://github.com/hexapode) | [#1518](https://github.com/hexapode/fastSort/pull/1518) | 2026-12-13 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | `8.5 ms` | `14.0 ms` | **1.87x** | [@hexapode](https://github.com/hexapode) | [#1538](https://github.com/hexapode/fastSort/pull/1538) | 2026-12-13 |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | `77.6 ms` | `122.9 ms` | **1.61x** | [@hexapode](https://github.com/hexapode) | [#2176](https://github.com/hexapode/fastSort/pull/2176) | 2026-12-14 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | `122.8 ms` | `193.1 ms` | **1.62x** | [@hexapode](https://github.com/hexapode) | [#2168](https://github.com/hexapode/fastSort/pull/2168) | 2026-12-14 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | `130.1 ms` | `194.7 ms` | **1.71x** | [@hexapode](https://github.com/hexapode) | [#2054](https://github.com/hexapode/fastSort/pull/2054) | 2026-12-13 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | `113.8 ms` | `193.1 ms` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#2090](https://github.com/hexapode/fastSort/pull/2090) | 2026-12-13 |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | `1.11 s` | `2.31 s` | **1.98x** | [@hexapode](https://github.com/hexapode) | [#2256](https://github.com/hexapode/fastSort/pull/2256) | 2026-12-14 |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | `1.25 s` | `2.48 s` | **1.94x** | [@hexapode](https://github.com/hexapode) | [#2202](https://github.com/hexapode/fastSort/pull/2202) | 2026-12-14 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | `1.27 s` | `2.51 s` | **1.95x** | [@hexapode](https://github.com/hexapode) | [#2179](https://github.com/hexapode/fastSort/pull/2179) | 2026-12-14 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | `1.35 s` | `2.41 s` | **1.74x** | [@hexapode](https://github.com/hexapode) | [#2173](https://github.com/hexapode/fastSort/pull/2173) | 2026-12-14 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | `1.33 s` | `2.30 s` | **1.74x** | [@hexapode](https://github.com/hexapode) | [#1586](https://github.com/hexapode/fastSort/pull/1586) | 2026-12-13 |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | `2.80 s` | `4.86 s` | **1.67x** | [@hexapode](https://github.com/hexapode) | [#2180](https://github.com/hexapode/fastSort/pull/2180) | 2026-12-14 |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | `3.00 s` | `5.34 s` | **1.86x** | [@hexapode](https://github.com/hexapode) | [#2196](https://github.com/hexapode/fastSort/pull/2196) | 2026-12-14 |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | `2.88 s` | `5.08 s` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#2197](https://github.com/hexapode/fastSort/pull/2197) | 2026-12-14 |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | `3.33 s` | `5.80 s` | **1.83x** | [@hexapode](https://github.com/hexapode) | [#2188](https://github.com/hexapode/fastSort/pull/2188) | 2026-12-14 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | `2.91 s` | `5.15 s` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#2253](https://github.com/hexapode/fastSort/pull/2253) | 2026-12-14 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | `3.72 s` | `5.17 s` | **1.66x** | [@hexapode](https://github.com/hexapode) | [#2259](https://github.com/hexapode/fastSort/pull/2259) | 2026-12-14 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `3,795,966,385 cyc` | `1,467,274,321 cyc` | **1.64x** | [@hexapode](https://github.com/hexapode) | [#2033](https://github.com/hexapode/fastSort/pull/2033) | 2026-12-13 |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | `3,776,594,351 cyc` | `1,860,503,278 cyc` | **2.08x** | [@hexapode](https://github.com/hexapode) | [#2068](https://github.com/hexapode/fastSort/pull/2068) | 2026-12-13 |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | `3,770,433,416 cyc` | `1,860,503,278 cyc` | **2.08x** | [@hexapode](https://github.com/hexapode) | [#2140](https://github.com/hexapode/fastSort/pull/2140) | 2026-12-14 |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | `3,691,155,397 cyc` | `2,361,921,217 cyc` | **2.35x** | [@hexapode](https://github.com/hexapode) | [#2070](https://github.com/hexapode/fastSort/pull/2070) | 2026-12-13 |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | `3,691,145,607 cyc` | `2,361,921,217 cyc` | **2.35x** | [@hexapode](https://github.com/hexapode) | [#2065](https://github.com/hexapode/fastSort/pull/2065) | 2026-12-13 |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | `3,694,370,371 cyc` | `2,361,921,217 cyc` | **2.35x** | [@hexapode](https://github.com/hexapode) | [#2062](https://github.com/hexapode/fastSort/pull/2062) | 2026-12-13 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `33,931,821,586 cyc` | `29,483,756,346 cyc` | **2.92x** | [@hexapode](https://github.com/hexapode) | [#2021](https://github.com/hexapode/fastSort/pull/2021) | 2026-12-13 |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | `33,958,953,276 cyc` | `29,483,756,346 cyc` | **2.92x** | [@hexapode](https://github.com/hexapode) | [#2160](https://github.com/hexapode/fastSort/pull/2160) | 2026-12-14 |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | `33,958,985,944 cyc` | `29,483,756,346 cyc` | **2.92x** | [@hexapode](https://github.com/hexapode) | [#2085](https://github.com/hexapode/fastSort/pull/2085) | 2026-12-13 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `33,888,576,858 cyc` | `29,483,756,346 cyc` | **2.93x** | [@hexapode](https://github.com/hexapode) | [#2119](https://github.com/hexapode/fastSort/pull/2119) | 2026-12-14 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | `9.7 ms` | `23.5 ms` | **2.32x** | [@hexapode](https://github.com/hexapode) | [#2135](https://github.com/hexapode/fastSort/pull/2135) | 2026-12-14 |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | `7.0 ms` | `17.0 ms` | **2.34x** | [@hexapode](https://github.com/hexapode) | [#2092](https://github.com/hexapode/fastSort/pull/2092) | 2026-12-13 |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | `9.8 ms` | `23.5 ms` | **2.30x** | [@hexapode](https://github.com/hexapode) | [#1428](https://github.com/hexapode/fastSort/pull/1428) | 2026-12-13 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | `7.6 ms` | `17.6 ms` | **2.25x** | [@hexapode](https://github.com/hexapode) | [#1427](https://github.com/hexapode/fastSort/pull/1427) | 2026-12-13 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | `10.0 ms` | `23.5 ms` | **2.41x** | [@hexapode](https://github.com/hexapode) | [#1398](https://github.com/hexapode/fastSort/pull/1398) | 2026-12-13 |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | `115.2 ms` | `267.4 ms` | **2.17x** | [@hexapode](https://github.com/hexapode) | [#1595](https://github.com/hexapode/fastSort/pull/1595) | 2026-12-13 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | `93.9 ms` | `195.3 ms` | **2.03x** | [@hexapode](https://github.com/hexapode) | [#1662](https://github.com/hexapode/fastSort/pull/1662) | 2026-12-13 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | `112.5 ms` | `266.7 ms` | **2.20x** | [@hexapode](https://github.com/hexapode) | [#1577](https://github.com/hexapode/fastSort/pull/1577) | 2026-12-13 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | `142.6 ms` | `343.9 ms` | **2.32x** | [@hexapode](https://github.com/hexapode) | [#1382](https://github.com/hexapode/fastSort/pull/1382) | 2026-12-13 |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | `1.67 s` | `3.03 s` | **2.00x** | [@hexapode](https://github.com/hexapode) | [#1938](https://github.com/hexapode/fastSort/pull/1938) | 2026-12-13 |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | `1.78 s` | `3.50 s` | **2.03x** | [@hexapode](https://github.com/hexapode) | [#1434](https://github.com/hexapode/fastSort/pull/1434) | 2026-12-13 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | `1.52 s` | `3.03 s` | **2.07x** | [@hexapode](https://github.com/hexapode) | [#1702](https://github.com/hexapode/fastSort/pull/1702) | 2026-12-13 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | `1.83 s` | `3.50 s` | **2.03x** | [@hexapode](https://github.com/hexapode) | [#1517](https://github.com/hexapode/fastSort/pull/1517) | 2026-12-13 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | `1.67 s` | `3.04 s` | **1.96x** | [@hexapode](https://github.com/hexapode) | [#1436](https://github.com/hexapode/fastSort/pull/1436) | 2026-12-13 |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | `3.36 s` | `6.25 s` | **1.89x** | [@hexapode](https://github.com/hexapode) | [#1681](https://github.com/hexapode/fastSort/pull/1681) | 2026-12-13 |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | `2.78 s` | `5.15 s` | **1.76x** | [@hexapode](https://github.com/hexapode) | [#1596](https://github.com/hexapode/fastSort/pull/1596) | 2026-12-13 |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | `3.33 s` | `6.24 s` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#1536](https://github.com/hexapode/fastSort/pull/1536) | 2026-12-13 |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | `4.18 s` | `6.88 s` | **1.78x** | [@hexapode](https://github.com/hexapode) | [#2210](https://github.com/hexapode/fastSort/pull/2210) | 2026-12-14 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | `3.27 s` | `6.25 s` | **1.88x** | [@hexapode](https://github.com/hexapode) | [#1784](https://github.com/hexapode/fastSort/pull/1784) | 2026-12-13 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | `4.45 s` | `7.04 s` | **1.69x** | [@hexapode](https://github.com/hexapode) | [#1591](https://github.com/hexapode/fastSort/pull/1591) | 2026-12-13 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `788,191,967 cyc` | `270,174,136 cyc` | **1.09x** | [@hexapode](https://github.com/hexapode) | [#1820](https://github.com/hexapode/fastSort/pull/1820) | 2026-12-13 |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | `1,143,984,658 cyc` | `554,254,263 cyc` | **1.61x** | [@hexapode](https://github.com/hexapode) | [#2087](https://github.com/hexapode/fastSort/pull/2087) | 2026-12-13 |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | `1,145,230,546 cyc` | `554,254,263 cyc` | **1.61x** | [@hexapode](https://github.com/hexapode) | [#2045](https://github.com/hexapode/fastSort/pull/2045) | 2026-12-13 |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | `1,375,195,272 cyc` | `872,879,026 cyc` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#2136](https://github.com/hexapode/fastSort/pull/2136) | 2026-12-14 |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | `1,375,783,774 cyc` | `872,879,026 cyc` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#2137](https://github.com/hexapode/fastSort/pull/2137) | 2026-12-14 |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | `1,379,966,351 cyc` | `872,879,026 cyc` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#2016](https://github.com/hexapode/fastSort/pull/2016) | 2026-12-13 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `15,706,699,230 cyc` | `12,285,725,465 cyc` | **2.24x** | [@hexapode](https://github.com/hexapode) | [#2125](https://github.com/hexapode/fastSort/pull/2125) | 2026-12-14 |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | `15,672,947,486 cyc` | `12,285,725,465 cyc` | **2.24x** | [@hexapode](https://github.com/hexapode) | [#2120](https://github.com/hexapode/fastSort/pull/2120) | 2026-12-14 |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | `15,672,713,567 cyc` | `12,285,725,465 cyc` | **2.24x** | [@hexapode](https://github.com/hexapode) | [#2162](https://github.com/hexapode/fastSort/pull/2162) | 2026-12-14 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `15,672,781,582 cyc` | `12,285,725,465 cyc` | **2.24x** | [@hexapode](https://github.com/hexapode) | [#2155](https://github.com/hexapode/fastSort/pull/2155) | 2026-12-14 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | `4.8 ms` | `12.3 ms` | **2.47x** | [@hexapode](https://github.com/hexapode) | [#1491](https://github.com/hexapode/fastSort/pull/1491) | 2026-12-13 |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | `4.3 ms` | `8.8 ms` | **2.36x** | [@hexapode](https://github.com/hexapode) | [#1763](https://github.com/hexapode/fastSort/pull/1763) | 2026-12-13 |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | `3.8 ms` | `9.1 ms` | **2.44x** | [@hexapode](https://github.com/hexapode) | [#1493](https://github.com/hexapode/fastSort/pull/1493) | 2026-12-13 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | `2.7 ms` | `6.1 ms` | **2.46x** | [@hexapode](https://github.com/hexapode) | [#1765](https://github.com/hexapode/fastSort/pull/1765) | 2026-12-13 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | `4.8 ms` | `12.4 ms` | **2.48x** | [@hexapode](https://github.com/hexapode) | [#1495](https://github.com/hexapode/fastSort/pull/1495) | 2026-12-13 |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | `53.7 ms` | `102.3 ms` | **2.08x** | [@hexapode](https://github.com/hexapode) | [#1795](https://github.com/hexapode/fastSort/pull/1795) | 2026-12-13 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | `88.6 ms` | `158.8 ms` | **2.22x** | [@hexapode](https://github.com/hexapode) | [#1522](https://github.com/hexapode/fastSort/pull/1522) | 2026-12-13 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | `71.1 ms` | `177.6 ms` | **2.44x** | [@hexapode](https://github.com/hexapode) | [#1825](https://github.com/hexapode/fastSort/pull/1825) | 2026-12-13 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | `75.9 ms` | `170.2 ms` | **2.43x** | [@hexapode](https://github.com/hexapode) | [#1748](https://github.com/hexapode/fastSort/pull/1748) | 2026-12-13 |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | `718.7 ms` | `1.69 s` | **2.37x** | [@hexapode](https://github.com/hexapode) | [#1723](https://github.com/hexapode/fastSort/pull/1723) | 2026-12-13 |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | `663.4 ms` | `2.03 s` | **2.86x** | [@hexapode](https://github.com/hexapode) | [#1201](https://github.com/hexapode/fastSort/pull/1201) | 2026-12-13 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | `663.0 ms` | `1.75 s` | **2.64x** | [@hexapode](https://github.com/hexapode) | [#2113](https://github.com/hexapode/fastSort/pull/2113) | 2026-12-14 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | `686.2 ms` | `2.05 s` | **2.84x** | [@hexapode](https://github.com/hexapode) | [#1912](https://github.com/hexapode/fastSort/pull/1912) | 2026-12-13 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | `807.2 ms` | `2.46 s` | **2.79x** | [@hexapode](https://github.com/hexapode) | [#1826](https://github.com/hexapode/fastSort/pull/1826) | 2026-12-13 |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | `1.88 s` | `4.68 s` | **2.48x** | [@hexapode](https://github.com/hexapode) | [#1752](https://github.com/hexapode/fastSort/pull/1752) | 2026-12-13 |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | `1.57 s` | `4.40 s` | **2.63x** | [@hexapode](https://github.com/hexapode) | [#2191](https://github.com/hexapode/fastSort/pull/2191) | 2026-12-14 |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | `1.65 s` | `3.85 s` | **2.41x** | [@hexapode](https://github.com/hexapode) | [#1754](https://github.com/hexapode/fastSort/pull/1754) | 2026-12-13 |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | `1.61 s` | `3.80 s` | **2.35x** | [@hexapode](https://github.com/hexapode) | [#1798](https://github.com/hexapode/fastSort/pull/1798) | 2026-12-13 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | `1.51 s` | `4.22 s` | **2.67x** | [@hexapode](https://github.com/hexapode) | [#1209](https://github.com/hexapode/fastSort/pull/1209) | 2026-12-13 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | `2.09 s` | `3.86 s` | **2.43x** | [@hexapode](https://github.com/hexapode) | [#1210](https://github.com/hexapode/fastSort/pull/1210) | 2026-12-13 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `1,151,112,570 cyc` | `317,293,384 cyc` | **1.07x** | [@hexapode](https://github.com/hexapode) | [#1853](https://github.com/hexapode/fastSort/pull/1853) | 2026-12-13 |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | `1,811,713,441 cyc` | `565,119,112 cyc` | **1.17x** | [@hexapode](https://github.com/hexapode) | [#2096](https://github.com/hexapode/fastSort/pull/2096) | 2026-12-13 |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | `1,865,192,736 cyc` | `565,119,112 cyc` | **1.14x** | [@hexapode](https://github.com/hexapode) | [#2057](https://github.com/hexapode/fastSort/pull/2057) | 2026-12-13 |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | `2,274,264,524 cyc` | `843,577,419 cyc` | **1.44x** | [@hexapode](https://github.com/hexapode) | [#2264](https://github.com/hexapode/fastSort/pull/2264) | 2026-12-14 |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | `2,286,601,765 cyc` | `843,577,419 cyc` | **1.42x** | [@hexapode](https://github.com/hexapode) | [#2161](https://github.com/hexapode/fastSort/pull/2161) | 2026-12-14 |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | `2,295,269,410 cyc` | `843,577,419 cyc` | **1.41x** | [@hexapode](https://github.com/hexapode) | [#2144](https://github.com/hexapode/fastSort/pull/2144) | 2026-12-14 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `28,716,089,541 cyc` | `11,563,641,257 cyc` | **1.54x** | [@hexapode](https://github.com/hexapode) | [#2099](https://github.com/hexapode/fastSort/pull/2099) | 2026-12-13 |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | `28,640,823,208 cyc` | `11,563,641,257 cyc` | **1.54x** | [@hexapode](https://github.com/hexapode) | [#2145](https://github.com/hexapode/fastSort/pull/2145) | 2026-12-14 |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | `28,665,996,686 cyc` | `11,563,641,257 cyc` | **1.54x** | [@hexapode](https://github.com/hexapode) | [#2146](https://github.com/hexapode/fastSort/pull/2146) | 2026-12-14 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `28,633,020,869 cyc` | `11,563,641,257 cyc` | **1.54x** | [@hexapode](https://github.com/hexapode) | [#2147](https://github.com/hexapode/fastSort/pull/2147) | 2026-12-14 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | `6.2 ms` | `8.2 ms` | **1.46x** | [@hexapode](https://github.com/hexapode) | [#1251](https://github.com/hexapode/fastSort/pull/1251) | 2026-12-13 |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | `8.3 ms` | `10.5 ms` | **1.42x** | [@hexapode](https://github.com/hexapode) | [#1611](https://github.com/hexapode/fastSort/pull/1611) | 2026-12-13 |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | `6.5 ms` | `8.4 ms` | **1.44x** | [@hexapode](https://github.com/hexapode) | [#1612](https://github.com/hexapode/fastSort/pull/1612) | 2026-12-13 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | `6.5 ms` | `8.3 ms` | **1.43x** | [@hexapode](https://github.com/hexapode) | [#1613](https://github.com/hexapode/fastSort/pull/1613) | 2026-12-13 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | `6.5 ms` | `8.2 ms` | **1.43x** | [@hexapode](https://github.com/hexapode) | [#1614](https://github.com/hexapode/fastSort/pull/1614) | 2026-12-13 |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | `56.7 ms` | `82.4 ms` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#1615](https://github.com/hexapode/fastSort/pull/1615) | 2026-12-13 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | `60.4 ms` | `87.8 ms` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#1616](https://github.com/hexapode/fastSort/pull/1616) | 2026-12-13 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | `110.9 ms` | `158.4 ms` | **1.51x** | [@hexapode](https://github.com/hexapode) | [#1922](https://github.com/hexapode/fastSort/pull/1922) | 2026-12-13 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | `84.7 ms` | `119.9 ms` | **1.50x** | [@hexapode](https://github.com/hexapode) | [#1618](https://github.com/hexapode/fastSort/pull/1618) | 2026-12-13 |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | `1.17 s` | `1.66 s` | **1.49x** | [@hexapode](https://github.com/hexapode) | [#1619](https://github.com/hexapode/fastSort/pull/1619) | 2026-12-13 |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | `1.06 s` | `1.47 s` | **1.44x** | [@hexapode](https://github.com/hexapode) | [#1620](https://github.com/hexapode/fastSort/pull/1620) | 2026-12-13 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | `748.8 ms` | `1.06 s` | **1.49x** | [@hexapode](https://github.com/hexapode) | [#1621](https://github.com/hexapode/fastSort/pull/1621) | 2026-12-13 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | `1.09 s` | `1.51 s` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#1622](https://github.com/hexapode/fastSort/pull/1622) | 2026-12-13 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | `683.7 ms` | `946.9 ms` | **1.49x** | [@hexapode](https://github.com/hexapode) | [#1623](https://github.com/hexapode/fastSort/pull/1623) | 2026-12-13 |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | `2.61 s` | `3.62 s` | **1.43x** | [@hexapode](https://github.com/hexapode) | [#1265](https://github.com/hexapode/fastSort/pull/1265) | 2026-12-13 |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | `2.49 s` | `3.56 s` | **1.48x** | [@hexapode](https://github.com/hexapode) | [#1625](https://github.com/hexapode/fastSort/pull/1625) | 2026-12-13 |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | `3.11 s` | `4.51 s` | **1.49x** | [@hexapode](https://github.com/hexapode) | [#1626](https://github.com/hexapode/fastSort/pull/1626) | 2026-12-13 |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | `2.35 s` | `3.46 s` | **1.52x** | [@hexapode](https://github.com/hexapode) | [#1627](https://github.com/hexapode/fastSort/pull/1627) | 2026-12-13 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | `1.95 s` | `2.71 s` | **1.46x** | [@hexapode](https://github.com/hexapode) | [#1628](https://github.com/hexapode/fastSort/pull/1628) | 2026-12-13 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | `2.24 s` | `3.13 s` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#1629](https://github.com/hexapode/fastSort/pull/1629) | 2026-12-13 |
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

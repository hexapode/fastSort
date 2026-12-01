# fastSort

**The Wanabee fastest safe, zero-dependency, memory-budget-aware sorting library for Rust.**

<!-- HEADLINE_METRIC_START -->
### ⚡ Overall Speedup vs Default Rust: **1.35x**
> Geometric mean across all **144** `(type, input_size, mem_budget)` frontier cells (**144** scored, **0** unscored counted as `1.00x`; **111/144** scored cells beat Rust `slice::sort_unstable`).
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
_Deterministic Callgrind (`Estimated Cycles`, 0.00% host-load noise) for `1k`/`1m`, native interleaved vs `std` for `10m`–`10g`, and external disk-streaming for `100g`. `vs std` > `1.00x` beats Rust's `slice::sort_unstable`._

### Top Contributors (Current Frontier Holders)

| Contributor | Frontier Cells Held |
| :--- | ---: |
| [@hexapode](https://github.com/hexapode) | 144 |

### Current Frontier (144 Triplets)

| Triplet (`type_input_mem`) | fast_sort | Rust std lib (baseline) | vs std lib | Record Holder | PR | Since |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | `627,777,712 cyc` | `808,582,418 cyc` | **1.29x** | [@hexapode](https://github.com/hexapode) | [#10](https://github.com/hexapode/fastSort/pull/10) | 2026-11-30 |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | `1,142,401,839 cyc` | `1,112,528,288 cyc` | 0.97x | [@hexapode](https://github.com/hexapode) | [#57](https://github.com/hexapode/fastSort/pull/57) | 2026-11-30 |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | `635,821,878 cyc` | `1,112,528,288 cyc` | **1.75x** | [@hexapode](https://github.com/hexapode) | [#47](https://github.com/hexapode/fastSort/pull/47) | 2026-11-30 |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | `797,832,443 cyc` | `1,476,162,554 cyc` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#76](https://github.com/hexapode/fastSort/pull/76) | 2026-11-30 |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | `798,098,083 cyc` | `1,476,162,554 cyc` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#68](https://github.com/hexapode/fastSort/pull/68) | 2026-11-30 |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | `641,899,322 cyc` | `1,476,162,554 cyc` | **2.30x** | [@hexapode](https://github.com/hexapode) | [#65](https://github.com/hexapode/fastSort/pull/65) | 2026-11-30 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `9,432,489,184 cyc` | `19,023,841,118 cyc` | **2.02x** | [@hexapode](https://github.com/hexapode) | [#9](https://github.com/hexapode/fastSort/pull/9) | 2026-11-30 |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | `9,432,560,734 cyc` | `19,023,841,118 cyc` | **2.02x** | [@hexapode](https://github.com/hexapode) | [#51](https://github.com/hexapode/fastSort/pull/51) | 2026-11-30 |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | `10,635,800,213 cyc` | `19,023,841,118 cyc` | **1.79x** | [@hexapode](https://github.com/hexapode) | [#52](https://github.com/hexapode/fastSort/pull/52) | 2026-11-30 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `5,430,768,481 cyc` | `19,023,841,118 cyc` | **3.50x** | [@hexapode](https://github.com/hexapode) | [#8](https://github.com/hexapode/fastSort/pull/8) | 2026-11-30 |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | `13.7 ms` | `16.6 ms` | **1.43x** | [@hexapode](https://github.com/hexapode) | [#20](https://github.com/hexapode/fastSort/pull/20) | 2026-11-29 |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | `13.6 ms` | `16.4 ms` | **1.44x** | [@hexapode](https://github.com/hexapode) | [#83](https://github.com/hexapode/fastSort/pull/83) | 2026-11-30 |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | `13.1 ms` | `16.6 ms` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#91](https://github.com/hexapode/fastSort/pull/91) | 2026-11-30 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | `13.1 ms` | `16.5 ms` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#19](https://github.com/hexapode/fastSort/pull/19) | 2026-11-29 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | `3.7 ms` | `13.4 ms` | **3.41x** | [@hexapode](https://github.com/hexapode) | [#18](https://github.com/hexapode/fastSort/pull/18) | 2026-11-30 |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | `174.9 ms` | `185.3 ms` | **1.17x** | [@hexapode](https://github.com/hexapode) | [#87](https://github.com/hexapode/fastSort/pull/87) | 2026-11-30 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | `246.1 ms` | `210.1 ms` | **1.08x** | [@hexapode](https://github.com/hexapode) | [#28](https://github.com/hexapode/fastSort/pull/28) | 2026-11-29 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | `94.6 ms` | `157.6 ms` | **1.92x** | [@hexapode](https://github.com/hexapode) | [#37](https://github.com/hexapode/fastSort/pull/37) | 2026-11-30 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | `95.1 ms` | `210.4 ms` | **2.72x** | [@hexapode](https://github.com/hexapode) | [#27](https://github.com/hexapode/fastSort/pull/27) | 2026-11-29 |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | `2.21 s` | `2.43 s` | **1.25x** | [@hexapode](https://github.com/hexapode) | [#119](https://github.com/hexapode/fastSort/pull/119) | 2026-12-01 |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | `1.70 s` | `2.12 s` | **1.48x** | [@hexapode](https://github.com/hexapode) | [#94](https://github.com/hexapode/fastSort/pull/94) | 2026-11-30 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | `1.88 s` | `2.35 s` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#75](https://github.com/hexapode/fastSort/pull/75) | 2026-11-30 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | `1.68 s` | `2.30 s` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#63](https://github.com/hexapode/fastSort/pull/63) | 2026-11-30 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | `761.6 ms` | `2.47 s` | **3.16x** | [@hexapode](https://github.com/hexapode) | [#42](https://github.com/hexapode/fastSort/pull/42) | 2026-11-30 |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | `4.65 s` | `4.91 s` | **1.24x** | [@hexapode](https://github.com/hexapode) | [#135](https://github.com/hexapode/fastSort/pull/135) | 2026-12-01 |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | `4.48 s` | `5.07 s` | **1.30x** | [@hexapode](https://github.com/hexapode) | [#136](https://github.com/hexapode/fastSort/pull/136) | 2026-12-01 |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | `3.28 s` | `4.48 s` | **1.68x** | [@hexapode](https://github.com/hexapode) | [#137](https://github.com/hexapode/fastSort/pull/137) | 2026-12-01 |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | `3.65 s` | `4.72 s` | **1.50x** | [@hexapode](https://github.com/hexapode) | [#138](https://github.com/hexapode/fastSort/pull/138) | 2026-12-01 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | `2.54 s` | `4.94 s` | **2.36x** | [@hexapode](https://github.com/hexapode) | [#139](https://github.com/hexapode/fastSort/pull/139) | 2026-12-01 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | `2.18 s` | `5.42 s` | **2.89x** | [@hexapode](https://github.com/hexapode) | [#97](https://github.com/hexapode/fastSort/pull/97) | 2026-11-30 |
| [`int_100g_1k`](fast_sort/src/algos/int_100g_1k.rs) | `49.12 s` | `49.12 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_1m`](fast_sort/src/algos/int_100g_1m.rs) | `50.68 s` | `50.68 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_10m`](fast_sort/src/algos/int_100g_10m.rs) | `44.75 s` | `44.75 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_100m`](fast_sort/src/algos/int_100g_100m.rs) | `47.21 s` | `47.21 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_1g`](fast_sort/src/algos/int_100g_1g.rs) | `49.40 s` | `49.40 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_10g`](fast_sort/src/algos/int_100g_10g.rs) | `54.18 s` | `54.18 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `861,094,312 cyc` | `1,467,274,321 cyc` | **1.70x** | [@hexapode](https://github.com/hexapode) | [#4](https://github.com/hexapode/fastSort/pull/4) | 2026-11-29 |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | `1,247,875,928 cyc` | `1,860,503,278 cyc` | **1.49x** | [@hexapode](https://github.com/hexapode) | [#74](https://github.com/hexapode/fastSort/pull/74) | 2026-11-30 |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | `925,365,656 cyc` | `1,860,503,278 cyc` | **2.01x** | [@hexapode](https://github.com/hexapode) | [#48](https://github.com/hexapode/fastSort/pull/48) | 2026-11-30 |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | `1,118,850,013 cyc` | `2,361,921,217 cyc` | **2.11x** | [@hexapode](https://github.com/hexapode) | [#66](https://github.com/hexapode/fastSort/pull/66) | 2026-11-30 |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | `1,021,385,594 cyc` | `2,361,921,217 cyc` | **2.31x** | [@hexapode](https://github.com/hexapode) | [#108](https://github.com/hexapode/fastSort/pull/108) | 2026-11-30 |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | `987,089,437 cyc` | `2,361,921,217 cyc` | **2.39x** | [@hexapode](https://github.com/hexapode) | [#56](https://github.com/hexapode/fastSort/pull/56) | 2026-11-30 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `11,531,363,565 cyc` | `29,483,756,346 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#15](https://github.com/hexapode/fastSort/pull/15) | 2026-11-30 |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | `8,167,745,872 cyc` | `29,483,756,346 cyc` | **3.61x** | [@hexapode](https://github.com/hexapode) | [#50](https://github.com/hexapode/fastSort/pull/50) | 2026-11-30 |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | `9,344,058,264 cyc` | `29,483,756,346 cyc` | **3.16x** | [@hexapode](https://github.com/hexapode) | [#49](https://github.com/hexapode/fastSort/pull/49) | 2026-11-30 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `15,914,618,419 cyc` | `29,483,756,346 cyc` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#7](https://github.com/hexapode/fastSort/pull/7) | 2026-11-29 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | `15.6 ms` | `19.9 ms` | **1.38x** | [@hexapode](https://github.com/hexapode) | [#34](https://github.com/hexapode/fastSort/pull/34) | 2026-11-30 |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | `17.4 ms` | `24.1 ms` | **1.77x** | [@hexapode](https://github.com/hexapode) | [#70](https://github.com/hexapode/fastSort/pull/70) | 2026-11-30 |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | `17.1 ms` | `24.1 ms` | **1.81x** | [@hexapode](https://github.com/hexapode) | [#77](https://github.com/hexapode/fastSort/pull/77) | 2026-11-30 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | `16.2 ms` | `24.1 ms` | **1.90x** | [@hexapode](https://github.com/hexapode) | [#26](https://github.com/hexapode/fastSort/pull/26) | 2026-11-29 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | `18.8 ms` | `24.1 ms` | **1.58x** | [@hexapode](https://github.com/hexapode) | [#21](https://github.com/hexapode/fastSort/pull/21) | 2026-11-29 |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | `220.4 ms` | `279.6 ms` | **1.63x** | [@hexapode](https://github.com/hexapode) | [#82](https://github.com/hexapode/fastSort/pull/82) | 2026-11-30 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | `183.6 ms` | `236.1 ms` | **1.44x** | [@hexapode](https://github.com/hexapode) | [#38](https://github.com/hexapode/fastSort/pull/38) | 2026-11-30 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | `96.1 ms` | `179.0 ms` | **2.21x** | [@hexapode](https://github.com/hexapode) | [#40](https://github.com/hexapode/fastSort/pull/40) | 2026-11-30 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | `246.0 ms` | `279.9 ms` | **1.53x** | [@hexapode](https://github.com/hexapode) | [#31](https://github.com/hexapode/fastSort/pull/31) | 2026-11-29 |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | `2.84 s` | `3.17 s` | **1.17x** | [@hexapode](https://github.com/hexapode) | [#117](https://github.com/hexapode/fastSort/pull/117) | 2026-11-30 |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | `3.19 s` | `3.49 s` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#118](https://github.com/hexapode/fastSort/pull/118) | 2026-12-01 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | `2.93 s` | `3.52 s` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#88](https://github.com/hexapode/fastSort/pull/88) | 2026-11-30 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | `2.21 s` | `3.19 s` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#61](https://github.com/hexapode/fastSort/pull/61) | 2026-11-30 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | `2.42 s` | `3.20 s` | **1.35x** | [@hexapode](https://github.com/hexapode) | [#44](https://github.com/hexapode/fastSort/pull/44) | 2026-11-30 |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | `3.84 s` | `5.74 s` | **1.68x** | [@hexapode](https://github.com/hexapode) | [#129](https://github.com/hexapode/fastSort/pull/129) | 2026-12-01 |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | `6.02 s` | `7.39 s` | **1.55x** | [@hexapode](https://github.com/hexapode) | [#130](https://github.com/hexapode/fastSort/pull/130) | 2026-12-01 |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | `3.02 s` | `5.75 s` | **2.08x** | [@hexapode](https://github.com/hexapode) | [#131](https://github.com/hexapode/fastSort/pull/131) | 2026-12-01 |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | `5.61 s` | `7.30 s` | **1.67x** | [@hexapode](https://github.com/hexapode) | [#132](https://github.com/hexapode/fastSort/pull/132) | 2026-12-01 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | `4.11 s` | `6.46 s` | **1.78x** | [@hexapode](https://github.com/hexapode) | [#133](https://github.com/hexapode/fastSort/pull/133) | 2026-12-01 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | `5.27 s` | `6.20 s` | **1.34x** | [@hexapode](https://github.com/hexapode) | [#134](https://github.com/hexapode/fastSort/pull/134) | 2026-12-01 |
| [`float_100g_1k`](fast_sort/src/algos/float_100g_1k.rs) | `57.35 s` | `57.35 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_1m`](fast_sort/src/algos/float_100g_1m.rs) | `73.87 s` | `73.87 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_10m`](fast_sort/src/algos/float_100g_10m.rs) | `57.53 s` | `57.53 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_100m`](fast_sort/src/algos/float_100g_100m.rs) | `73.01 s` | `73.01 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_1g`](fast_sort/src/algos/float_100g_1g.rs) | `64.61 s` | `64.61 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_10g`](fast_sort/src/algos/float_100g_10g.rs) | `62.03 s` | `62.03 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `221,067,928 cyc` | `270,174,136 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#5](https://github.com/hexapode/fastSort/pull/5) | 2026-11-29 |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | `637,006,441 cyc` | `554,254,263 cyc` | 0.87x | [@hexapode](https://github.com/hexapode) | [#53](https://github.com/hexapode/fastSort/pull/53) | 2026-11-30 |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | `636,793,410 cyc` | `554,254,263 cyc` | 0.87x | [@hexapode](https://github.com/hexapode) | [#55](https://github.com/hexapode/fastSort/pull/55) | 2026-11-30 |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | `1,054,283,420 cyc` | `872,879,026 cyc` | 0.83x | [@hexapode](https://github.com/hexapode) | [#60](https://github.com/hexapode/fastSort/pull/60) | 2026-11-30 |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | `1,054,250,505 cyc` | `872,879,026 cyc` | 0.83x | [@hexapode](https://github.com/hexapode) | [#109](https://github.com/hexapode/fastSort/pull/109) | 2026-11-30 |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | `1,054,434,942 cyc` | `872,879,026 cyc` | 0.83x | [@hexapode](https://github.com/hexapode) | [#110](https://github.com/hexapode/fastSort/pull/110) | 2026-11-30 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `11,040,610,226 cyc` | `12,285,725,465 cyc` | **1.11x** | [@hexapode](https://github.com/hexapode) | [#12](https://github.com/hexapode/fastSort/pull/12) | 2026-11-30 |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | `11,365,083,449 cyc` | `12,285,725,465 cyc` | **1.08x** | [@hexapode](https://github.com/hexapode) | [#64](https://github.com/hexapode/fastSort/pull/64) | 2026-11-30 |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | `1,216,511,399 cyc` | `12,285,725,465 cyc` | **10.10x** | [@hexapode](https://github.com/hexapode) | [#79](https://github.com/hexapode/fastSort/pull/79) | 2026-11-30 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `11,036,440,061 cyc` | `12,285,725,465 cyc` | **1.11x** | [@hexapode](https://github.com/hexapode) | [#13](https://github.com/hexapode/fastSort/pull/13) | 2026-11-30 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | `16.1 ms` | `19.6 ms` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#95](https://github.com/hexapode/fastSort/pull/95) | 2026-11-30 |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | `15.2 ms` | `15.7 ms` | **1.03x** | [@hexapode](https://github.com/hexapode) | [#84](https://github.com/hexapode/fastSort/pull/84) | 2026-11-30 |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | `14.5 ms` | `15.7 ms` | **1.09x** | [@hexapode](https://github.com/hexapode) | [#89](https://github.com/hexapode/fastSort/pull/89) | 2026-11-30 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | `12.0 ms` | `12.4 ms` | **1.04x** | [@hexapode](https://github.com/hexapode) | [#72](https://github.com/hexapode/fastSort/pull/72) | 2026-11-30 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | `16.3 ms` | `15.2 ms` | 0.94x | [@hexapode](https://github.com/hexapode) | [#25](https://github.com/hexapode/fastSort/pull/25) | 2026-11-29 |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | `202.7 ms` | `228.3 ms` | **1.13x** | [@hexapode](https://github.com/hexapode) | [#114](https://github.com/hexapode/fastSort/pull/114) | 2026-11-30 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | `167.6 ms` | `186.4 ms` | **1.12x** | [@hexapode](https://github.com/hexapode) | [#102](https://github.com/hexapode/fastSort/pull/102) | 2026-11-30 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | `179.5 ms` | `222.9 ms` | **1.25x** | [@hexapode](https://github.com/hexapode) | [#104](https://github.com/hexapode/fastSort/pull/104) | 2026-11-30 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | `289.3 ms` | `317.5 ms` | **1.10x** | [@hexapode](https://github.com/hexapode) | [#78](https://github.com/hexapode/fastSort/pull/78) | 2026-11-30 |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | `3.84 s` | `3.86 s` | **1.01x** | [@hexapode](https://github.com/hexapode) | [#121](https://github.com/hexapode/fastSort/pull/121) | 2026-12-01 |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | `4.15 s` | `5.39 s` | **1.30x** | [@hexapode](https://github.com/hexapode) | [#122](https://github.com/hexapode/fastSort/pull/122) | 2026-12-01 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | `3.14 s` | `4.29 s` | **1.37x** | [@hexapode](https://github.com/hexapode) | [#105](https://github.com/hexapode/fastSort/pull/105) | 2026-11-30 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | `2.58 s` | `3.87 s` | **1.50x** | [@hexapode](https://github.com/hexapode) | [#106](https://github.com/hexapode/fastSort/pull/106) | 2026-11-30 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | `2.64 s` | `3.98 s` | **1.51x** | [@hexapode](https://github.com/hexapode) | [#107](https://github.com/hexapode/fastSort/pull/107) | 2026-11-30 |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | `9.14 s` | `12.62 s` | **1.37x** | [@hexapode](https://github.com/hexapode) | [#140](https://github.com/hexapode/fastSort/pull/140) | 2026-12-01 |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | `8.64 s` | `9.35 s` | **1.08x** | [@hexapode](https://github.com/hexapode) | [#141](https://github.com/hexapode/fastSort/pull/141) | 2026-12-01 |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | `8.09 s` | `8.42 s` | **1.04x** | [@hexapode](https://github.com/hexapode) | [#142](https://github.com/hexapode/fastSort/pull/142) | 2026-12-01 |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | `8.62 s` | `11.05 s` | **1.28x** | [@hexapode](https://github.com/hexapode) | [#143](https://github.com/hexapode/fastSort/pull/143) | 2026-12-01 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | `9.49 s` | `12.63 s` | **1.33x** | [@hexapode](https://github.com/hexapode) | [#144](https://github.com/hexapode/fastSort/pull/144) | 2026-12-01 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | `8.47 s` | `11.26 s` | **1.33x** | [@hexapode](https://github.com/hexapode) | [#145](https://github.com/hexapode/fastSort/pull/145) | 2026-12-01 |
| [`str_100g_1k`](fast_sort/src/algos/str_100g_1k.rs) | `126.24 s` | `126.24 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_1m`](fast_sort/src/algos/str_100g_1m.rs) | `93.53 s` | `93.53 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_10m`](fast_sort/src/algos/str_100g_10m.rs) | `84.16 s` | `84.16 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_100m`](fast_sort/src/algos/str_100g_100m.rs) | `110.54 s` | `110.54 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_1g`](fast_sort/src/algos/str_100g_1g.rs) | `126.30 s` | `126.30 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_10g`](fast_sort/src/algos/str_100g_10g.rs) | `112.65 s` | `112.65 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `303,969,770 cyc` | `317,293,384 cyc` | **1.04x** | [@hexapode](https://github.com/hexapode) | [#14](https://github.com/hexapode/fastSort/pull/14) | 2026-11-30 |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | `630,402,886 cyc` | `565,119,112 cyc` | 0.90x | [@hexapode](https://github.com/hexapode) | [#69](https://github.com/hexapode/fastSort/pull/69) | 2026-11-30 |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | `619,686,378 cyc` | `565,119,112 cyc` | 0.91x | [@hexapode](https://github.com/hexapode) | [#71](https://github.com/hexapode/fastSort/pull/71) | 2026-11-30 |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | `656,738,254 cyc` | `843,577,419 cyc` | **1.28x** | [@hexapode](https://github.com/hexapode) | [#96](https://github.com/hexapode/fastSort/pull/96) | 2026-11-30 |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | `737,853,760 cyc` | `843,577,419 cyc` | **1.14x** | [@hexapode](https://github.com/hexapode) | [#67](https://github.com/hexapode/fastSort/pull/67) | 2026-11-30 |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | `696,089,531 cyc` | `843,577,419 cyc` | **1.21x** | [@hexapode](https://github.com/hexapode) | [#54](https://github.com/hexapode/fastSort/pull/54) | 2026-11-30 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `9,960,603,863 cyc` | `11,563,641,257 cyc` | **1.16x** | [@hexapode](https://github.com/hexapode) | [#16](https://github.com/hexapode/fastSort/pull/16) | 2026-11-30 |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | `9,962,446,583 cyc` | `11,563,641,257 cyc` | **1.16x** | [@hexapode](https://github.com/hexapode) | [#80](https://github.com/hexapode/fastSort/pull/80) | 2026-11-30 |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | `9,081,939,925 cyc` | `11,563,641,257 cyc` | **1.27x** | [@hexapode](https://github.com/hexapode) | [#81](https://github.com/hexapode/fastSort/pull/81) | 2026-11-30 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `10,100,995,459 cyc` | `11,563,641,257 cyc` | **1.14x** | [@hexapode](https://github.com/hexapode) | [#11](https://github.com/hexapode/fastSort/pull/11) | 2026-11-30 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | `10.1 ms` | `9.8 ms` | **1.03x** | [@hexapode](https://github.com/hexapode) | [#33](https://github.com/hexapode/fastSort/pull/33) | 2026-11-29 |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | `10.0 ms` | `9.9 ms` | **1.04x** | [@hexapode](https://github.com/hexapode) | [#86](https://github.com/hexapode/fastSort/pull/86) | 2026-11-30 |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | `10.2 ms` | `10.4 ms` | **1.07x** | [@hexapode](https://github.com/hexapode) | [#92](https://github.com/hexapode/fastSort/pull/92) | 2026-11-30 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | `8.1 ms` | `8.9 ms` | **1.25x** | [@hexapode](https://github.com/hexapode) | [#93](https://github.com/hexapode/fastSort/pull/93) | 2026-11-30 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | `7.9 ms` | `8.2 ms` | **1.14x** | [@hexapode](https://github.com/hexapode) | [#99](https://github.com/hexapode/fastSort/pull/99) | 2026-11-30 |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | `104.9 ms` | `106.5 ms` | **1.01x** | [@hexapode](https://github.com/hexapode) | [#98](https://github.com/hexapode/fastSort/pull/98) | 2026-11-30 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | `134.6 ms` | `140.9 ms` | **1.07x** | [@hexapode](https://github.com/hexapode) | [#29](https://github.com/hexapode/fastSort/pull/29) | 2026-11-29 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | `102.3 ms` | `109.9 ms` | **1.12x** | [@hexapode](https://github.com/hexapode) | [#41](https://github.com/hexapode/fastSort/pull/41) | 2026-11-30 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | `146.8 ms` | `142.1 ms` | **1.08x** | [@hexapode](https://github.com/hexapode) | [#30](https://github.com/hexapode/fastSort/pull/30) | 2026-11-29 |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | `1.29 s` | `1.45 s` | **1.17x** | [@hexapode](https://github.com/hexapode) | [#115](https://github.com/hexapode/fastSort/pull/115) | 2026-11-30 |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | `1.29 s` | `1.49 s` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#116](https://github.com/hexapode/fastSort/pull/116) | 2026-11-30 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | `1.11 s` | `1.24 s` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#100](https://github.com/hexapode/fastSort/pull/100) | 2026-11-30 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | `1.37 s` | `1.56 s` | **1.21x** | [@hexapode](https://github.com/hexapode) | [#45](https://github.com/hexapode/fastSort/pull/45) | 2026-11-30 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | `953.2 ms` | `969.6 ms` | **1.17x** | [@hexapode](https://github.com/hexapode) | [#73](https://github.com/hexapode/fastSort/pull/73) | 2026-11-30 |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | `3.48 s` | `4.08 s` | **1.21x** | [@hexapode](https://github.com/hexapode) | [#123](https://github.com/hexapode/fastSort/pull/123) | 2026-12-01 |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | `2.76 s` | `3.27 s` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#124](https://github.com/hexapode/fastSort/pull/124) | 2026-12-01 |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | `2.66 s` | `3.07 s` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#125](https://github.com/hexapode/fastSort/pull/125) | 2026-12-01 |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | `2.65 s` | `3.01 s` | **1.18x** | [@hexapode](https://github.com/hexapode) | [#126](https://github.com/hexapode/fastSort/pull/126) | 2026-12-01 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | `2.72 s` | `3.16 s` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#127](https://github.com/hexapode/fastSort/pull/127) | 2026-12-01 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | `2.77 s` | `3.21 s` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#128](https://github.com/hexapode/fastSort/pull/128) | 2026-12-01 |
| [`by_100g_1k`](fast_sort/src/algos/by_100g_1k.rs) | `40.78 s` | `40.78 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_1m`](fast_sort/src/algos/by_100g_1m.rs) | `32.73 s` | `32.73 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_10m`](fast_sort/src/algos/by_100g_10m.rs) | `30.73 s` | `30.73 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_100m`](fast_sort/src/algos/by_100g_100m.rs) | `30.11 s` | `30.11 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_1g`](fast_sort/src/algos/by_100g_1g.rs) | `31.61 s` | `31.61 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_10g`](fast_sort/src/algos/by_100g_10g.rs) | `32.14 s` | `32.14 s` | **1.00x** | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
<!-- LEADERBOARD_END -->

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

# fastSort

**The Wanabee fastest safe, zero-dependency, memory-budget-aware sorting library for Rust.**

<!-- HEADLINE_METRIC_START -->
### ⚡ Overall Speedup vs Default Rust: **2.07x**
> Geometric mean across all **120** `(type, input_size, mem_budget)` frontier cells (**120** scored, **0** unscored counted as `1.00x`; **120/120** scored cells beat Rust `slice::sort_unstable`).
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

_Deterministic Callgrind (`Estimated Cycles`, 0.00% host-load noise) for `1k`–`1m`, and native interleaved vs `std` for `10m`–`10g`. `vs std` > `1.00x` beats Rust's `slice::sort_unstable`._

### Top Contributors (Current Frontier Holders)

| Contributor | Frontier Cells Held |
| :--- | ---: |
| [@hexapode](https://github.com/hexapode) | 120 |

### Current Frontier (120 Triplets)

| Triplet (`type_input_mem`) | fast_sort | Rust std lib (baseline) | vs std lib | Record Holder | PR | Since |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | `491,150,483 cyc` | `808,582,418 cyc` | **1.65x** | [@hexapode](https://github.com/hexapode) | [#549](https://github.com/hexapode/fastSort/pull/549) | 2026-12-12 |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | `532,156,145 cyc` | `1,112,528,288 cyc` | **2.09x** | [@hexapode](https://github.com/hexapode) | [#611](https://github.com/hexapode/fastSort/pull/611) | 2026-12-12 |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | `358,312,832 cyc` | `1,112,528,288 cyc` | **3.10x** | [@hexapode](https://github.com/hexapode) | [#612](https://github.com/hexapode/fastSort/pull/612) | 2026-12-12 |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | `625,649,883 cyc` | `1,476,162,554 cyc` | **2.36x** | [@hexapode](https://github.com/hexapode) | [#555](https://github.com/hexapode/fastSort/pull/555) | 2026-12-12 |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | `625,679,473 cyc` | `1,476,162,554 cyc` | **2.36x** | [@hexapode](https://github.com/hexapode) | [#556](https://github.com/hexapode/fastSort/pull/556) | 2026-12-12 |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | `525,121,814 cyc` | `1,476,162,554 cyc` | **2.81x** | [@hexapode](https://github.com/hexapode) | [#644](https://github.com/hexapode/fastSort/pull/644) | 2026-12-12 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `7,626,951,922 cyc` | `19,023,841,118 cyc` | **2.49x** | [@hexapode](https://github.com/hexapode) | [#607](https://github.com/hexapode/fastSort/pull/607) | 2026-12-12 |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | `7,258,459,103 cyc` | `19,023,841,118 cyc` | **2.62x** | [@hexapode](https://github.com/hexapode) | [#608](https://github.com/hexapode/fastSort/pull/608) | 2026-12-12 |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | `7,091,471,741 cyc` | `19,023,841,118 cyc` | **2.68x** | [@hexapode](https://github.com/hexapode) | [#609](https://github.com/hexapode/fastSort/pull/609) | 2026-12-12 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `5,220,173,809 cyc` | `19,023,841,118 cyc` | **3.64x** | [@hexapode](https://github.com/hexapode) | [#610](https://github.com/hexapode/fastSort/pull/610) | 2026-12-12 |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | `6.4 ms` | `13.6 ms` | **2.47x** | [@hexapode](https://github.com/hexapode) | [#602](https://github.com/hexapode/fastSort/pull/602) | 2026-12-12 |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | `8.2 ms` | `13.5 ms` | **2.04x** | [@hexapode](https://github.com/hexapode) | [#617](https://github.com/hexapode/fastSort/pull/617) | 2026-12-12 |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | `6.4 ms` | `10.9 ms` | **2.11x** | [@hexapode](https://github.com/hexapode) | [#601](https://github.com/hexapode/fastSort/pull/601) | 2026-12-12 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | `6.6 ms` | `13.8 ms` | **2.25x** | [@hexapode](https://github.com/hexapode) | [#592](https://github.com/hexapode/fastSort/pull/592) | 2026-12-12 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | `4.5 ms` | `16.0 ms` | **3.72x** | [@hexapode](https://github.com/hexapode) | [#460](https://github.com/hexapode/fastSort/pull/460) | 2026-12-11 |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | `97.2 ms` | `185.3 ms` | **2.26x** | [@hexapode](https://github.com/hexapode) | [#412](https://github.com/hexapode/fastSort/pull/412) | 2026-12-11 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | `93.8 ms` | `172.4 ms` | **2.21x** | [@hexapode](https://github.com/hexapode) | [#596](https://github.com/hexapode/fastSort/pull/596) | 2026-12-12 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | `47.6 ms` | `127.8 ms` | **3.28x** | [@hexapode](https://github.com/hexapode) | [#595](https://github.com/hexapode/fastSort/pull/595) | 2026-12-12 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | `62.5 ms` | `190.9 ms` | **2.89x** | [@hexapode](https://github.com/hexapode) | [#510](https://github.com/hexapode/fastSort/pull/510) | 2026-12-11 |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | `1.26 s` | `2.12 s` | **2.14x** | [@hexapode](https://github.com/hexapode) | [#604](https://github.com/hexapode/fastSort/pull/604) | 2026-12-12 |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | `1.52 s` | `2.38 s` | **2.01x** | [@hexapode](https://github.com/hexapode) | [#605](https://github.com/hexapode/fastSort/pull/605) | 2026-12-12 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | `779.0 ms` | `1.42 s` | **2.11x** | [@hexapode](https://github.com/hexapode) | [#603](https://github.com/hexapode/fastSort/pull/603) | 2026-12-12 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | `1.55 s` | `2.64 s` | **2.19x** | [@hexapode](https://github.com/hexapode) | [#501](https://github.com/hexapode/fastSort/pull/501) | 2026-12-12 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | `761.6 ms` | `2.47 s` | **3.16x** | [@hexapode](https://github.com/hexapode) | [#42](https://github.com/hexapode/fastSort/pull/42) | 2026-11-30 |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | `1.55 s` | `2.65 s` | **2.22x** | [@hexapode](https://github.com/hexapode) | [#599](https://github.com/hexapode/fastSort/pull/599) | 2026-12-12 |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | `2.61 s` | `4.37 s` | **2.13x** | [@hexapode](https://github.com/hexapode) | [#600](https://github.com/hexapode/fastSort/pull/600) | 2026-12-12 |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | `2.90 s` | `4.79 s` | **2.08x** | [@hexapode](https://github.com/hexapode) | [#598](https://github.com/hexapode/fastSort/pull/598) | 2026-12-12 |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | `1.58 s` | `2.83 s` | **2.08x** | [@hexapode](https://github.com/hexapode) | [#597](https://github.com/hexapode/fastSort/pull/597) | 2026-12-12 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | `2.54 s` | `4.94 s` | **2.36x** | [@hexapode](https://github.com/hexapode) | [#506](https://github.com/hexapode/fastSort/pull/506) | 2026-12-12 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | `2.18 s` | `5.42 s` | **2.89x** | [@hexapode](https://github.com/hexapode) | [#461](https://github.com/hexapode/fastSort/pull/461) | 2026-12-11 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `861,094,312 cyc` | `1,467,274,321 cyc` | **1.70x** | [@hexapode](https://github.com/hexapode) | [#590](https://github.com/hexapode/fastSort/pull/590) | 2026-12-12 |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | `1,141,627,243 cyc` | `1,860,503,278 cyc` | **1.63x** | [@hexapode](https://github.com/hexapode) | [#522](https://github.com/hexapode/fastSort/pull/522) | 2026-12-12 |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | `925,365,656 cyc` | `1,860,503,278 cyc` | **2.01x** | [@hexapode](https://github.com/hexapode) | [#526](https://github.com/hexapode/fastSort/pull/526) | 2026-12-12 |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | `1,118,850,013 cyc` | `2,361,921,217 cyc` | **2.11x** | [@hexapode](https://github.com/hexapode) | [#552](https://github.com/hexapode/fastSort/pull/552) | 2026-12-12 |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | `1,021,385,594 cyc` | `2,361,921,217 cyc` | **2.31x** | [@hexapode](https://github.com/hexapode) | [#553](https://github.com/hexapode/fastSort/pull/553) | 2026-12-12 |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | `987,089,437 cyc` | `2,361,921,217 cyc` | **2.39x** | [@hexapode](https://github.com/hexapode) | [#554](https://github.com/hexapode/fastSort/pull/554) | 2026-12-12 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `11,531,363,565 cyc` | `29,483,756,346 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#15](https://github.com/hexapode/fastSort/pull/15) | 2026-11-30 |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | `8,167,745,872 cyc` | `29,483,756,346 cyc` | **3.61x** | [@hexapode](https://github.com/hexapode) | [#50](https://github.com/hexapode/fastSort/pull/50) | 2026-11-30 |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | `9,344,058,264 cyc` | `29,483,756,346 cyc` | **3.16x** | [@hexapode](https://github.com/hexapode) | [#49](https://github.com/hexapode/fastSort/pull/49) | 2026-11-30 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `9,578,420,065 cyc` | `29,483,756,346 cyc` | **3.08x** | [@hexapode](https://github.com/hexapode) | [#649](https://github.com/hexapode/fastSort/pull/649) | 2026-12-12 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | `10.9 ms` | `22.8 ms` | **2.24x** | [@hexapode](https://github.com/hexapode) | [#267](https://github.com/hexapode/fastSort/pull/267) | 2026-12-04 |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | `10.0 ms` | `22.8 ms` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#698](https://github.com/hexapode/fastSort/pull/698) | 2026-12-12 |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | `11.0 ms` | `25.2 ms` | **2.19x** | [@hexapode](https://github.com/hexapode) | [#699](https://github.com/hexapode/fastSort/pull/699) | 2026-12-12 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | `12.3 ms` | `26.2 ms` | **2.39x** | [@hexapode](https://github.com/hexapode) | [#423](https://github.com/hexapode/fastSort/pull/423) | 2026-12-11 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | `8.0 ms` | `16.2 ms` | **2.35x** | [@hexapode](https://github.com/hexapode) | [#464](https://github.com/hexapode/fastSort/pull/464) | 2026-12-11 |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | `145.9 ms` | `277.2 ms` | **2.15x** | [@hexapode](https://github.com/hexapode) | [#425](https://github.com/hexapode/fastSort/pull/425) | 2026-12-11 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | `154.1 ms` | `260.6 ms` | **1.89x** | [@hexapode](https://github.com/hexapode) | [#700](https://github.com/hexapode/fastSort/pull/700) | 2026-12-12 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | `105.5 ms` | `250.7 ms` | **2.46x** | [@hexapode](https://github.com/hexapode) | [#689](https://github.com/hexapode/fastSort/pull/689) | 2026-12-12 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | `98.6 ms` | `250.6 ms` | **2.65x** | [@hexapode](https://github.com/hexapode) | [#694](https://github.com/hexapode/fastSort/pull/694) | 2026-12-12 |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | `1.67 s` | `3.19 s` | **2.07x** | [@hexapode](https://github.com/hexapode) | [#561](https://github.com/hexapode/fastSort/pull/561) | 2026-12-12 |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | `2.10 s` | `3.39 s` | **1.73x** | [@hexapode](https://github.com/hexapode) | [#712](https://github.com/hexapode/fastSort/pull/712) | 2026-12-12 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | `1.43 s` | `2.78 s` | **2.04x** | [@hexapode](https://github.com/hexapode) | [#690](https://github.com/hexapode/fastSort/pull/690) | 2026-12-12 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | `1.58 s` | `3.12 s` | **1.92x** | [@hexapode](https://github.com/hexapode) | [#560](https://github.com/hexapode/fastSort/pull/560) | 2026-12-12 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | `1.37 s` | `2.80 s` | **2.20x** | [@hexapode](https://github.com/hexapode) | [#706](https://github.com/hexapode/fastSort/pull/706) | 2026-12-12 |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | `3.84 s` | `5.74 s` | **1.68x** | [@hexapode](https://github.com/hexapode) | [#129](https://github.com/hexapode/fastSort/pull/129) | 2026-12-01 |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | `3.50 s` | `6.38 s` | **1.92x** | [@hexapode](https://github.com/hexapode) | [#704](https://github.com/hexapode/fastSort/pull/704) | 2026-12-12 |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | `2.08 s` | `3.87 s` | **2.14x** | [@hexapode](https://github.com/hexapode) | [#532](https://github.com/hexapode/fastSort/pull/532) | 2026-12-12 |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | `3.41 s` | `6.58 s` | **2.13x** | [@hexapode](https://github.com/hexapode) | [#530](https://github.com/hexapode/fastSort/pull/530) | 2026-12-11 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | `3.61 s` | `6.25 s` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#687](https://github.com/hexapode/fastSort/pull/687) | 2026-12-12 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | `1.60 s` | `3.81 s` | **2.53x** | [@hexapode](https://github.com/hexapode) | [#693](https://github.com/hexapode/fastSort/pull/693) | 2026-12-12 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `221,067,928 cyc` | `270,174,136 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#5](https://github.com/hexapode/fastSort/pull/5) | 2026-11-29 |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | `460,007,011 cyc` | `554,254,263 cyc` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#490](https://github.com/hexapode/fastSort/pull/490) | 2026-12-11 |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | `459,510,492 cyc` | `554,254,263 cyc` | **1.21x** | [@hexapode](https://github.com/hexapode) | [#493](https://github.com/hexapode/fastSort/pull/493) | 2026-12-12 |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | `424,869,544 cyc` | `872,879,026 cyc` | **2.05x** | [@hexapode](https://github.com/hexapode) | [#563](https://github.com/hexapode/fastSort/pull/563) | 2026-12-12 |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | `344,402,243 cyc` | `872,879,026 cyc` | **2.53x** | [@hexapode](https://github.com/hexapode) | [#564](https://github.com/hexapode/fastSort/pull/564) | 2026-12-12 |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | `378,053,268 cyc` | `872,879,026 cyc` | **2.31x** | [@hexapode](https://github.com/hexapode) | [#565](https://github.com/hexapode/fastSort/pull/565) | 2026-12-12 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `3,852,910,386 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#339](https://github.com/hexapode/fastSort/pull/339) | 2026-12-11 |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | `3,852,669,551 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#334](https://github.com/hexapode/fastSort/pull/334) | 2026-12-11 |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | `3,852,305,547 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#333](https://github.com/hexapode/fastSort/pull/333) | 2026-12-11 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `3,852,145,362 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#338](https://github.com/hexapode/fastSort/pull/338) | 2026-12-11 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | `7.7 ms` | `12.5 ms` | **1.63x** | [@hexapode](https://github.com/hexapode) | [#579](https://github.com/hexapode/fastSort/pull/579) | 2026-12-12 |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | `7.5 ms` | `12.4 ms` | **1.67x** | [@hexapode](https://github.com/hexapode) | [#586](https://github.com/hexapode/fastSort/pull/586) | 2026-12-12 |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | `7.9 ms` | `12.7 ms` | **1.62x** | [@hexapode](https://github.com/hexapode) | [#585](https://github.com/hexapode/fastSort/pull/585) | 2026-12-12 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | `6.4 ms` | `13.6 ms` | **2.10x** | [@hexapode](https://github.com/hexapode) | [#587](https://github.com/hexapode/fastSort/pull/587) | 2026-12-12 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | `8.5 ms` | `13.7 ms` | **1.63x** | [@hexapode](https://github.com/hexapode) | [#578](https://github.com/hexapode/fastSort/pull/578) | 2026-12-12 |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | `122.1 ms` | `201.3 ms` | **1.66x** | [@hexapode](https://github.com/hexapode) | [#572](https://github.com/hexapode/fastSort/pull/572) | 2026-12-12 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | `150.2 ms` | `287.1 ms` | **2.27x** | [@hexapode](https://github.com/hexapode) | [#659](https://github.com/hexapode/fastSort/pull/659) | 2026-12-12 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | `71.3 ms` | `184.0 ms` | **2.93x** | [@hexapode](https://github.com/hexapode) | [#658](https://github.com/hexapode/fastSort/pull/658) | 2026-12-12 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | `96.5 ms` | `324.2 ms` | **3.86x** | [@hexapode](https://github.com/hexapode) | [#654](https://github.com/hexapode/fastSort/pull/654) | 2026-12-12 |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | `3.02 s` | `4.82 s` | **1.61x** | [@hexapode](https://github.com/hexapode) | [#583](https://github.com/hexapode/fastSort/pull/583) | 2026-12-12 |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | `2.27 s` | `3.85 s` | **2.05x** | [@hexapode](https://github.com/hexapode) | [#657](https://github.com/hexapode/fastSort/pull/657) | 2026-12-12 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | `2.44 s` | `4.77 s` | **2.40x** | [@hexapode](https://github.com/hexapode) | [#656](https://github.com/hexapode/fastSort/pull/656) | 2026-12-12 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | `2.35 s` | `3.74 s` | **1.94x** | [@hexapode](https://github.com/hexapode) | [#663](https://github.com/hexapode/fastSort/pull/663) | 2026-12-12 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | `1.81 s` | `3.59 s` | **2.43x** | [@hexapode](https://github.com/hexapode) | [#655](https://github.com/hexapode/fastSort/pull/655) | 2026-12-12 |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | `5.77 s` | `10.83 s` | **2.18x** | [@hexapode](https://github.com/hexapode) | [#664](https://github.com/hexapode/fastSort/pull/664) | 2026-12-12 |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | `4.10 s` | `7.86 s` | **2.34x** | [@hexapode](https://github.com/hexapode) | [#665](https://github.com/hexapode/fastSort/pull/665) | 2026-12-12 |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | `5.75 s` | `11.59 s` | **2.42x** | [@hexapode](https://github.com/hexapode) | [#661](https://github.com/hexapode/fastSort/pull/661) | 2026-12-12 |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | `4.86 s` | `12.04 s` | **2.47x** | [@hexapode](https://github.com/hexapode) | [#248](https://github.com/hexapode/fastSort/pull/248) | 2026-12-04 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | `5.24 s` | `11.05 s` | **2.52x** | [@hexapode](https://github.com/hexapode) | [#662](https://github.com/hexapode/fastSort/pull/662) | 2026-12-12 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | `3.96 s` | `8.23 s` | **2.38x** | [@hexapode](https://github.com/hexapode) | [#660](https://github.com/hexapode/fastSort/pull/660) | 2026-12-12 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `260,376,041 cyc` | `317,293,384 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#588](https://github.com/hexapode/fastSort/pull/588) | 2026-12-12 |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | `418,873,495 cyc` | `565,119,112 cyc` | **1.35x** | [@hexapode](https://github.com/hexapode) | [#613](https://github.com/hexapode/fastSort/pull/613) | 2026-12-12 |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | `430,006,901 cyc` | `565,119,112 cyc` | **1.31x** | [@hexapode](https://github.com/hexapode) | [#614](https://github.com/hexapode/fastSort/pull/614) | 2026-12-12 |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | `656,738,254 cyc` | `843,577,419 cyc` | **1.28x** | [@hexapode](https://github.com/hexapode) | [#616](https://github.com/hexapode/fastSort/pull/616) | 2026-12-12 |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | `624,362,038 cyc` | `843,577,419 cyc` | **1.35x** | [@hexapode](https://github.com/hexapode) | [#653](https://github.com/hexapode/fastSort/pull/653) | 2026-12-12 |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | `683,008,932 cyc` | `843,577,419 cyc` | **1.24x** | [@hexapode](https://github.com/hexapode) | [#624](https://github.com/hexapode/fastSort/pull/624) | 2026-12-12 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `9,960,603,863 cyc` | `11,563,641,257 cyc` | **1.16x** | [@hexapode](https://github.com/hexapode) | [#606](https://github.com/hexapode/fastSort/pull/606) | 2026-12-12 |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | `9,324,589,016 cyc` | `11,563,641,257 cyc` | **1.24x** | [@hexapode](https://github.com/hexapode) | [#650](https://github.com/hexapode/fastSort/pull/650) | 2026-12-12 |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | `9,081,939,925 cyc` | `11,563,641,257 cyc` | **1.27x** | [@hexapode](https://github.com/hexapode) | [#591](https://github.com/hexapode/fastSort/pull/591) | 2026-12-12 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `10,100,995,459 cyc` | `11,563,641,257 cyc` | **1.14x** | [@hexapode](https://github.com/hexapode) | [#621](https://github.com/hexapode/fastSort/pull/621) | 2026-12-12 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | `6.7 ms` | `10.4 ms` | **1.76x** | [@hexapode](https://github.com/hexapode) | [#679](https://github.com/hexapode/fastSort/pull/679) | 2026-12-12 |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | `6.6 ms` | `10.4 ms` | **1.75x** | [@hexapode](https://github.com/hexapode) | [#677](https://github.com/hexapode/fastSort/pull/677) | 2026-12-12 |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | `4.5 ms` | `6.7 ms` | **1.80x** | [@hexapode](https://github.com/hexapode) | [#319](https://github.com/hexapode/fastSort/pull/319) | 2026-12-05 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | `5.9 ms` | `8.8 ms` | **1.73x** | [@hexapode](https://github.com/hexapode) | [#304](https://github.com/hexapode/fastSort/pull/304) | 2026-12-05 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | `5.6 ms` | `8.8 ms` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#678](https://github.com/hexapode/fastSort/pull/678) | 2026-12-12 |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | `79.4 ms` | `126.4 ms` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#307](https://github.com/hexapode/fastSort/pull/307) | 2026-12-05 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | `72.9 ms` | `109.8 ms` | **1.67x** | [@hexapode](https://github.com/hexapode) | [#669](https://github.com/hexapode/fastSort/pull/669) | 2026-12-12 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | `56.8 ms` | `80.7 ms` | **1.73x** | [@hexapode](https://github.com/hexapode) | [#626](https://github.com/hexapode/fastSort/pull/626) | 2026-12-12 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | `81.4 ms` | `128.9 ms` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#373](https://github.com/hexapode/fastSort/pull/373) | 2026-12-11 |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | `947.6 ms` | `1.53 s` | **1.86x** | [@hexapode](https://github.com/hexapode) | [#684](https://github.com/hexapode/fastSort/pull/684) | 2026-12-12 |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | `958.1 ms` | `1.54 s` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#685](https://github.com/hexapode/fastSort/pull/685) | 2026-12-12 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | `798.3 ms` | `1.24 s` | **1.78x** | [@hexapode](https://github.com/hexapode) | [#682](https://github.com/hexapode/fastSort/pull/682) | 2026-12-12 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | `675.7 ms` | `1.02 s` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#400](https://github.com/hexapode/fastSort/pull/400) | 2026-12-11 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | `824.1 ms` | `1.26 s` | **1.79x** | [@hexapode](https://github.com/hexapode) | [#637](https://github.com/hexapode/fastSort/pull/637) | 2026-12-12 |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | `1.31 s` | `1.95 s` | **1.76x** | [@hexapode](https://github.com/hexapode) | [#674](https://github.com/hexapode/fastSort/pull/674) | 2026-12-12 |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | `2.12 s` | `3.20 s` | **1.76x** | [@hexapode](https://github.com/hexapode) | [#323](https://github.com/hexapode/fastSort/pull/323) | 2026-12-05 |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | `2.14 s` | `3.32 s` | **1.82x** | [@hexapode](https://github.com/hexapode) | [#325](https://github.com/hexapode/fastSort/pull/325) | 2026-12-05 |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | `1.90 s` | `3.04 s` | **1.83x** | [@hexapode](https://github.com/hexapode) | [#670](https://github.com/hexapode/fastSort/pull/670) | 2026-12-12 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | `1.90 s` | `3.03 s` | **1.82x** | [@hexapode](https://github.com/hexapode) | [#673](https://github.com/hexapode/fastSort/pull/673) | 2026-12-12 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | `1.96 s` | `3.15 s` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#671](https://github.com/hexapode/fastSort/pull/671) | 2026-12-12 |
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

# fastSort

**The Wanabee fastest safe, zero-dependency, memory-budget-aware sorting library for Rust.**

<!-- HEADLINE_METRIC_START -->
### ⚡ Overall Speedup vs Default Rust: **2.41x**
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
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | `339,255,686 cyc` | `808,582,418 cyc` | **2.38x** | [@hexapode](https://github.com/hexapode) | [#729](https://github.com/hexapode/fastSort/pull/729) | 2026-12-12 |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | `339,560,680 cyc` | `1,112,528,288 cyc` | **3.28x** | [@hexapode](https://github.com/hexapode) | [#960](https://github.com/hexapode/fastSort/pull/960) | 2026-12-12 |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | `339,269,620 cyc` | `1,112,528,288 cyc` | **3.28x** | [@hexapode](https://github.com/hexapode) | [#965](https://github.com/hexapode/fastSort/pull/965) | 2026-12-12 |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | `376,386,782 cyc` | `1,476,162,554 cyc` | **3.92x** | [@hexapode](https://github.com/hexapode) | [#959](https://github.com/hexapode/fastSort/pull/959) | 2026-12-12 |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | `376,398,342 cyc` | `1,476,162,554 cyc` | **3.92x** | [@hexapode](https://github.com/hexapode) | [#963](https://github.com/hexapode/fastSort/pull/963) | 2026-12-12 |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | `376,385,932 cyc` | `1,476,162,554 cyc` | **3.92x** | [@hexapode](https://github.com/hexapode) | [#964](https://github.com/hexapode/fastSort/pull/964) | 2026-12-12 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `4,555,977,910 cyc` | `19,023,841,118 cyc` | **4.18x** | [@hexapode](https://github.com/hexapode) | [#957](https://github.com/hexapode/fastSort/pull/957) | 2026-12-12 |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | `4,514,147,810 cyc` | `19,023,841,118 cyc` | **4.21x** | [@hexapode](https://github.com/hexapode) | [#875](https://github.com/hexapode/fastSort/pull/875) | 2026-12-12 |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | `4,557,686,156 cyc` | `19,023,841,118 cyc` | **4.17x** | [@hexapode](https://github.com/hexapode) | [#876](https://github.com/hexapode/fastSort/pull/876) | 2026-12-12 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `4,390,201,347 cyc` | `19,023,841,118 cyc` | **4.33x** | [@hexapode](https://github.com/hexapode) | [#958](https://github.com/hexapode/fastSort/pull/958) | 2026-12-12 |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | `6.4 ms` | `13.6 ms` | **2.47x** | [@hexapode](https://github.com/hexapode) | [#602](https://github.com/hexapode/fastSort/pull/602) | 2026-12-12 |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | `8.2 ms` | `13.5 ms` | **2.04x** | [@hexapode](https://github.com/hexapode) | [#617](https://github.com/hexapode/fastSort/pull/617) | 2026-12-12 |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | `5.4 ms` | `13.9 ms` | **3.25x** | [@hexapode](https://github.com/hexapode) | [#763](https://github.com/hexapode/fastSort/pull/763) | 2026-12-12 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | `3.6 ms` | `10.5 ms` | **3.32x** | [@hexapode](https://github.com/hexapode) | [#749](https://github.com/hexapode/fastSort/pull/749) | 2026-12-12 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | `3.4 ms` | `13.8 ms` | **4.20x** | [@hexapode](https://github.com/hexapode) | [#928](https://github.com/hexapode/fastSort/pull/928) | 2026-12-12 |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | `74.8 ms` | `158.6 ms` | **2.46x** | [@hexapode](https://github.com/hexapode) | [#929](https://github.com/hexapode/fastSort/pull/929) | 2026-12-12 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | `98.6 ms` | `201.3 ms` | **2.38x** | [@hexapode](https://github.com/hexapode) | [#778](https://github.com/hexapode/fastSort/pull/778) | 2026-12-12 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | `47.6 ms` | `127.8 ms` | **3.28x** | [@hexapode](https://github.com/hexapode) | [#595](https://github.com/hexapode/fastSort/pull/595) | 2026-12-12 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | `63.1 ms` | `186.1 ms` | **3.26x** | [@hexapode](https://github.com/hexapode) | [#779](https://github.com/hexapode/fastSort/pull/779) | 2026-12-12 |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | `930.9 ms` | `1.82 s` | **2.60x** | [@hexapode](https://github.com/hexapode) | [#796](https://github.com/hexapode/fastSort/pull/796) | 2026-12-12 |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | `1.29 s` | `2.43 s` | **2.38x** | [@hexapode](https://github.com/hexapode) | [#757](https://github.com/hexapode/fastSort/pull/757) | 2026-12-12 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | `779.0 ms` | `1.42 s` | **2.11x** | [@hexapode](https://github.com/hexapode) | [#765](https://github.com/hexapode/fastSort/pull/765) | 2026-12-12 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | `673.3 ms` | `1.79 s` | **3.20x** | [@hexapode](https://github.com/hexapode) | [#745](https://github.com/hexapode/fastSort/pull/745) | 2026-12-12 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | `761.6 ms` | `2.47 s` | **3.16x** | [@hexapode](https://github.com/hexapode) | [#42](https://github.com/hexapode/fastSort/pull/42) | 2026-11-30 |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | `1.55 s` | `2.65 s` | **2.22x** | [@hexapode](https://github.com/hexapode) | [#599](https://github.com/hexapode/fastSort/pull/599) | 2026-12-12 |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | `2.61 s` | `4.37 s` | **2.13x** | [@hexapode](https://github.com/hexapode) | [#766](https://github.com/hexapode/fastSort/pull/766) | 2026-12-12 |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | `2.66 s` | `5.37 s` | **2.45x** | [@hexapode](https://github.com/hexapode) | [#759](https://github.com/hexapode/fastSort/pull/759) | 2026-12-12 |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | `2.43 s` | `4.73 s` | **2.35x** | [@hexapode](https://github.com/hexapode) | [#760](https://github.com/hexapode/fastSort/pull/760) | 2026-12-12 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | `1.90 s` | `4.84 s` | **2.84x** | [@hexapode](https://github.com/hexapode) | [#746](https://github.com/hexapode/fastSort/pull/746) | 2026-12-12 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | `2.18 s` | `5.42 s` | **2.89x** | [@hexapode](https://github.com/hexapode) | [#933](https://github.com/hexapode/fastSort/pull/933) | 2026-12-12 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `559,954,936 cyc` | `1,467,274,321 cyc` | **2.62x** | [@hexapode](https://github.com/hexapode) | [#730](https://github.com/hexapode/fastSort/pull/730) | 2026-12-12 |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | `557,526,535 cyc` | `1,860,503,278 cyc` | **3.34x** | [@hexapode](https://github.com/hexapode) | [#951](https://github.com/hexapode/fastSort/pull/951) | 2026-12-12 |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | `557,087,925 cyc` | `1,860,503,278 cyc` | **3.34x** | [@hexapode](https://github.com/hexapode) | [#952](https://github.com/hexapode/fastSort/pull/952) | 2026-12-12 |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | `593,386,607 cyc` | `2,361,921,217 cyc` | **3.98x** | [@hexapode](https://github.com/hexapode) | [#948](https://github.com/hexapode/fastSort/pull/948) | 2026-12-12 |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | `593,375,661 cyc` | `2,361,921,217 cyc` | **3.98x** | [@hexapode](https://github.com/hexapode) | [#949](https://github.com/hexapode/fastSort/pull/949) | 2026-12-12 |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | `593,135,599 cyc` | `2,361,921,217 cyc` | **3.98x** | [@hexapode](https://github.com/hexapode) | [#950](https://github.com/hexapode/fastSort/pull/950) | 2026-12-12 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `7,964,142,603 cyc` | `29,483,756,346 cyc` | **3.70x** | [@hexapode](https://github.com/hexapode) | [#953](https://github.com/hexapode/fastSort/pull/953) | 2026-12-12 |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | `7,964,079,879 cyc` | `29,483,756,346 cyc` | **3.70x** | [@hexapode](https://github.com/hexapode) | [#954](https://github.com/hexapode/fastSort/pull/954) | 2026-12-12 |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | `7,964,031,849 cyc` | `29,483,756,346 cyc` | **3.70x** | [@hexapode](https://github.com/hexapode) | [#955](https://github.com/hexapode/fastSort/pull/955) | 2026-12-12 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `8,764,892,963 cyc` | `29,483,756,346 cyc` | **3.36x** | [@hexapode](https://github.com/hexapode) | [#956](https://github.com/hexapode/fastSort/pull/956) | 2026-12-12 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | `8.9 ms` | `19.5 ms` | **3.31x** | [@hexapode](https://github.com/hexapode) | [#966](https://github.com/hexapode/fastSort/pull/966) | 2026-12-12 |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | `8.5 ms` | `19.5 ms` | **3.39x** | [@hexapode](https://github.com/hexapode) | [#967](https://github.com/hexapode/fastSort/pull/967) | 2026-12-12 |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | `6.7 ms` | `18.3 ms` | **3.41x** | [@hexapode](https://github.com/hexapode) | [#968](https://github.com/hexapode/fastSort/pull/968) | 2026-12-12 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | `8.9 ms` | `19.8 ms` | **2.90x** | [@hexapode](https://github.com/hexapode) | [#969](https://github.com/hexapode/fastSort/pull/969) | 2026-12-12 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | `6.4 ms` | `19.6 ms` | **3.44x** | [@hexapode](https://github.com/hexapode) | [#970](https://github.com/hexapode/fastSort/pull/970) | 2026-12-12 |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | `128.6 ms` | `287.6 ms` | **2.55x** | [@hexapode](https://github.com/hexapode) | [#907](https://github.com/hexapode/fastSort/pull/907) | 2026-12-12 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | `80.2 ms` | `181.5 ms` | **2.64x** | [@hexapode](https://github.com/hexapode) | [#908](https://github.com/hexapode/fastSort/pull/908) | 2026-12-12 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | `105.5 ms` | `250.7 ms` | **2.46x** | [@hexapode](https://github.com/hexapode) | [#689](https://github.com/hexapode/fastSort/pull/689) | 2026-12-12 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | `98.3 ms` | `287.1 ms` | **3.00x** | [@hexapode](https://github.com/hexapode) | [#910](https://github.com/hexapode/fastSort/pull/910) | 2026-12-12 |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | `1.67 s` | `3.19 s` | **2.07x** | [@hexapode](https://github.com/hexapode) | [#561](https://github.com/hexapode/fastSort/pull/561) | 2026-12-12 |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | `1.37 s` | `2.80 s` | **2.19x** | [@hexapode](https://github.com/hexapode) | [#944](https://github.com/hexapode/fastSort/pull/944) | 2026-12-12 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | `1.57 s` | `3.59 s` | **2.44x** | [@hexapode](https://github.com/hexapode) | [#924](https://github.com/hexapode/fastSort/pull/924) | 2026-12-12 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | `933.2 ms` | `1.99 s` | **2.50x** | [@hexapode](https://github.com/hexapode) | [#923](https://github.com/hexapode/fastSort/pull/923) | 2026-12-12 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | `1.64 s` | `2.98 s` | **2.31x** | [@hexapode](https://github.com/hexapode) | [#925](https://github.com/hexapode/fastSort/pull/925) | 2026-12-12 |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | `2.64 s` | `3.88 s` | **1.93x** | [@hexapode](https://github.com/hexapode) | [#921](https://github.com/hexapode/fastSort/pull/921) | 2026-12-12 |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | `3.31 s` | `6.34 s` | **2.15x** | [@hexapode](https://github.com/hexapode) | [#922](https://github.com/hexapode/fastSort/pull/922) | 2026-12-12 |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | `3.36 s` | `6.37 s` | **2.20x** | [@hexapode](https://github.com/hexapode) | [#919](https://github.com/hexapode/fastSort/pull/919) | 2026-12-12 |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | `3.41 s` | `6.58 s` | **2.13x** | [@hexapode](https://github.com/hexapode) | [#530](https://github.com/hexapode/fastSort/pull/530) | 2026-12-11 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | `3.94 s` | `7.30 s` | **2.19x** | [@hexapode](https://github.com/hexapode) | [#920](https://github.com/hexapode/fastSort/pull/920) | 2026-12-12 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | `2.48 s` | `6.31 s` | **2.79x** | [@hexapode](https://github.com/hexapode) | [#918](https://github.com/hexapode/fastSort/pull/918) | 2026-12-12 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `221,067,928 cyc` | `270,174,136 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#5](https://github.com/hexapode/fastSort/pull/5) | 2026-11-29 |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | `460,007,011 cyc` | `554,254,263 cyc` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#490](https://github.com/hexapode/fastSort/pull/490) | 2026-12-11 |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | `459,510,492 cyc` | `554,254,263 cyc` | **1.21x** | [@hexapode](https://github.com/hexapode) | [#493](https://github.com/hexapode/fastSort/pull/493) | 2026-12-12 |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | `340,747,441 cyc` | `872,879,026 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#882](https://github.com/hexapode/fastSort/pull/882) | 2026-12-12 |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | `340,911,515 cyc` | `872,879,026 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#883](https://github.com/hexapode/fastSort/pull/883) | 2026-12-12 |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | `340,772,422 cyc` | `872,879,026 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#884](https://github.com/hexapode/fastSort/pull/884) | 2026-12-12 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `3,852,910,386 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#857](https://github.com/hexapode/fastSort/pull/857) | 2026-12-12 |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | `3,852,669,551 cyc` | `12,285,725,465 cyc` | **3.19x** | [@hexapode](https://github.com/hexapode) | [#858](https://github.com/hexapode/fastSort/pull/858) | 2026-12-12 |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | `3,698,337,215 cyc` | `12,285,725,465 cyc` | **3.32x** | [@hexapode](https://github.com/hexapode) | [#859](https://github.com/hexapode/fastSort/pull/859) | 2026-12-12 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `3,698,268,910 cyc` | `12,285,725,465 cyc` | **3.32x** | [@hexapode](https://github.com/hexapode) | [#860](https://github.com/hexapode/fastSort/pull/860) | 2026-12-12 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | `7.2 ms` | `12.4 ms` | **2.10x** | [@hexapode](https://github.com/hexapode) | [#753](https://github.com/hexapode/fastSort/pull/753) | 2026-12-12 |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | `7.4 ms` | `12.7 ms` | **2.07x** | [@hexapode](https://github.com/hexapode) | [#750](https://github.com/hexapode/fastSort/pull/750) | 2026-12-12 |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | `7.8 ms` | `12.5 ms` | **1.96x** | [@hexapode](https://github.com/hexapode) | [#747](https://github.com/hexapode/fastSort/pull/747) | 2026-12-12 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | `6.4 ms` | `13.6 ms` | **2.10x** | [@hexapode](https://github.com/hexapode) | [#742](https://github.com/hexapode/fastSort/pull/742) | 2026-12-12 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | `5.1 ms` | `15.9 ms` | **3.42x** | [@hexapode](https://github.com/hexapode) | [#739](https://github.com/hexapode/fastSort/pull/739) | 2026-12-12 |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | `122.1 ms` | `201.3 ms` | **1.66x** | [@hexapode](https://github.com/hexapode) | [#572](https://github.com/hexapode/fastSort/pull/572) | 2026-12-12 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | `150.2 ms` | `287.1 ms` | **2.27x** | [@hexapode](https://github.com/hexapode) | [#659](https://github.com/hexapode/fastSort/pull/659) | 2026-12-12 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | `71.3 ms` | `184.0 ms` | **2.93x** | [@hexapode](https://github.com/hexapode) | [#658](https://github.com/hexapode/fastSort/pull/658) | 2026-12-12 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | `96.5 ms` | `324.2 ms` | **3.86x** | [@hexapode](https://github.com/hexapode) | [#654](https://github.com/hexapode/fastSort/pull/654) | 2026-12-12 |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | `2.63 s` | `4.12 s` | **1.81x** | [@hexapode](https://github.com/hexapode) | [#752](https://github.com/hexapode/fastSort/pull/752) | 2026-12-12 |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | `2.27 s` | `3.85 s` | **2.05x** | [@hexapode](https://github.com/hexapode) | [#657](https://github.com/hexapode/fastSort/pull/657) | 2026-12-12 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | `2.44 s` | `4.77 s` | **2.40x** | [@hexapode](https://github.com/hexapode) | [#656](https://github.com/hexapode/fastSort/pull/656) | 2026-12-12 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | `2.02 s` | `3.66 s` | **2.12x** | [@hexapode](https://github.com/hexapode) | [#782](https://github.com/hexapode/fastSort/pull/782) | 2026-12-12 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | `1.81 s` | `3.59 s` | **2.43x** | [@hexapode](https://github.com/hexapode) | [#655](https://github.com/hexapode/fastSort/pull/655) | 2026-12-12 |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | `5.77 s` | `10.83 s` | **2.18x** | [@hexapode](https://github.com/hexapode) | [#664](https://github.com/hexapode/fastSort/pull/664) | 2026-12-12 |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | `4.10 s` | `7.86 s` | **2.34x** | [@hexapode](https://github.com/hexapode) | [#665](https://github.com/hexapode/fastSort/pull/665) | 2026-12-12 |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | `5.75 s` | `11.59 s` | **2.42x** | [@hexapode](https://github.com/hexapode) | [#661](https://github.com/hexapode/fastSort/pull/661) | 2026-12-12 |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | `4.86 s` | `12.04 s` | **2.47x** | [@hexapode](https://github.com/hexapode) | [#248](https://github.com/hexapode/fastSort/pull/248) | 2026-12-04 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | `5.24 s` | `11.05 s` | **2.52x** | [@hexapode](https://github.com/hexapode) | [#662](https://github.com/hexapode/fastSort/pull/662) | 2026-12-12 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | `4.06 s` | `10.89 s` | **3.12x** | [@hexapode](https://github.com/hexapode) | [#803](https://github.com/hexapode/fastSort/pull/803) | 2026-12-12 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `260,376,041 cyc` | `317,293,384 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#588](https://github.com/hexapode/fastSort/pull/588) | 2026-12-12 |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | `404,615,685 cyc` | `565,119,112 cyc` | **1.40x** | [@hexapode](https://github.com/hexapode) | [#820](https://github.com/hexapode/fastSort/pull/820) | 2026-12-12 |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | `430,006,901 cyc` | `565,119,112 cyc` | **1.31x** | [@hexapode](https://github.com/hexapode) | [#821](https://github.com/hexapode/fastSort/pull/821) | 2026-12-12 |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | `582,107,982 cyc` | `843,577,419 cyc` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#849](https://github.com/hexapode/fastSort/pull/849) | 2026-12-12 |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | `581,287,238 cyc` | `843,577,419 cyc` | **1.45x** | [@hexapode](https://github.com/hexapode) | [#850](https://github.com/hexapode/fastSort/pull/850) | 2026-12-12 |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | `577,593,287 cyc` | `843,577,419 cyc` | **1.46x** | [@hexapode](https://github.com/hexapode) | [#851](https://github.com/hexapode/fastSort/pull/851) | 2026-12-12 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `7,266,575,557 cyc` | `11,563,641,257 cyc` | **1.59x** | [@hexapode](https://github.com/hexapode) | [#890](https://github.com/hexapode/fastSort/pull/890) | 2026-12-12 |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | `7,614,495,785 cyc` | `11,563,641,257 cyc` | **1.52x** | [@hexapode](https://github.com/hexapode) | [#891](https://github.com/hexapode/fastSort/pull/891) | 2026-12-12 |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | `7,621,512,447 cyc` | `11,563,641,257 cyc` | **1.52x** | [@hexapode](https://github.com/hexapode) | [#892](https://github.com/hexapode/fastSort/pull/892) | 2026-12-12 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `7,407,091,565 cyc` | `11,563,641,257 cyc` | **1.56x** | [@hexapode](https://github.com/hexapode) | [#893](https://github.com/hexapode/fastSort/pull/893) | 2026-12-12 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | `6.7 ms` | `10.4 ms` | **1.76x** | [@hexapode](https://github.com/hexapode) | [#679](https://github.com/hexapode/fastSort/pull/679) | 2026-12-12 |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | `6.6 ms` | `10.4 ms` | **1.75x** | [@hexapode](https://github.com/hexapode) | [#677](https://github.com/hexapode/fastSort/pull/677) | 2026-12-12 |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | `6.5 ms` | `10.8 ms` | **1.91x** | [@hexapode](https://github.com/hexapode) | [#805](https://github.com/hexapode/fastSort/pull/805) | 2026-12-12 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | `5.7 ms` | `8.9 ms` | **1.81x** | [@hexapode](https://github.com/hexapode) | [#794](https://github.com/hexapode/fastSort/pull/794) | 2026-12-12 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | `5.6 ms` | `8.8 ms` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#678](https://github.com/hexapode/fastSort/pull/678) | 2026-12-12 |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | `79.4 ms` | `126.4 ms` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#307](https://github.com/hexapode/fastSort/pull/307) | 2026-12-05 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | `66.4 ms` | `105.5 ms` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#785](https://github.com/hexapode/fastSort/pull/785) | 2026-12-12 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | `80.7 ms` | `131.2 ms` | **1.86x** | [@hexapode](https://github.com/hexapode) | [#795](https://github.com/hexapode/fastSort/pull/795) | 2026-12-12 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | `81.4 ms` | `128.9 ms` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#373](https://github.com/hexapode/fastSort/pull/373) | 2026-12-11 |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | `947.6 ms` | `1.53 s` | **1.86x** | [@hexapode](https://github.com/hexapode) | [#684](https://github.com/hexapode/fastSort/pull/684) | 2026-12-12 |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | `958.1 ms` | `1.54 s` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#685](https://github.com/hexapode/fastSort/pull/685) | 2026-12-12 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | `798.3 ms` | `1.24 s` | **1.78x** | [@hexapode](https://github.com/hexapode) | [#682](https://github.com/hexapode/fastSort/pull/682) | 2026-12-12 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | `675.7 ms` | `1.02 s` | **1.84x** | [@hexapode](https://github.com/hexapode) | [#400](https://github.com/hexapode/fastSort/pull/400) | 2026-12-11 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | `824.1 ms` | `1.26 s` | **1.79x** | [@hexapode](https://github.com/hexapode) | [#637](https://github.com/hexapode/fastSort/pull/637) | 2026-12-12 |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | `1.31 s` | `1.95 s` | **1.76x** | [@hexapode](https://github.com/hexapode) | [#674](https://github.com/hexapode/fastSort/pull/674) | 2026-12-12 |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | `2.38 s` | `3.91 s` | **1.91x** | [@hexapode](https://github.com/hexapode) | [#807](https://github.com/hexapode/fastSort/pull/807) | 2026-12-12 |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | `2.14 s` | `3.32 s` | **1.82x** | [@hexapode](https://github.com/hexapode) | [#325](https://github.com/hexapode/fastSort/pull/325) | 2026-12-05 |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | `1.90 s` | `3.04 s` | **1.83x** | [@hexapode](https://github.com/hexapode) | [#670](https://github.com/hexapode/fastSort/pull/670) | 2026-12-12 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | `1.90 s` | `3.03 s` | **1.82x** | [@hexapode](https://github.com/hexapode) | [#673](https://github.com/hexapode/fastSort/pull/673) | 2026-12-12 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | `1.96 s` | `3.15 s` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#671](https://github.com/hexapode/fastSort/pull/671) | 2026-12-12 |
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

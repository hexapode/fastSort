# fastSort

**The Wanabee fastest safe, zero-dependency, memory-budget-aware sorting library for Rust.**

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
| [@hexapode](https://github.com/hexapode) | 92 |

### Current Frontier (92 Triplets)

| Triplet (`type_input_mem`) | fast_sort | Rust std lib (baseline) | vs std lib | Record Holder | PR | Since |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | `627,777,712 cyc` | `808,582,418 cyc` | **1.29x** | [@hexapode](https://github.com/hexapode) | [#10](https://github.com/hexapode/fastSort/pull/10) | 2026-11-30 |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `9,432,489,184 cyc` | `19,023,841,118 cyc` | **2.02x** | [@hexapode](https://github.com/hexapode) | [#9](https://github.com/hexapode/fastSort/pull/9) | 2026-11-30 |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `5,430,768,481 cyc` | `19,023,841,118 cyc` | **3.50x** | [@hexapode](https://github.com/hexapode) | [#8](https://github.com/hexapode/fastSort/pull/8) | 2026-11-30 |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | _native_ | _native_ | 0.10x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | _native_ | _native_ | 0.10x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | _native_ | _native_ | 0.10x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_1g`](fast_sort/src/algos/int_100g_1g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_10g`](fast_sort/src/algos/int_100g_10g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `861,094,312 cyc` | `1,467,274,321 cyc` | **1.70x** | [@hexapode](https://github.com/hexapode) | [#4](https://github.com/hexapode/fastSort/pull/4) | 2026-11-29 |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `11,531,363,565 cyc` | `29,483,756,346 cyc` | **2.56x** | [@hexapode](https://github.com/hexapode) | [#15](https://github.com/hexapode/fastSort/pull/15) | 2026-11-30 |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `15,914,618,419 cyc` | `29,483,756,346 cyc` | **1.85x** | [@hexapode](https://github.com/hexapode) | [#7](https://github.com/hexapode/fastSort/pull/7) | 2026-11-29 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | _native_ | _native_ | 0.12x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_1g`](fast_sort/src/algos/float_100g_1g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_10g`](fast_sort/src/algos/float_100g_10g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `221,067,928 cyc` | `270,174,136 cyc` | **1.22x** | [@hexapode](https://github.com/hexapode) | [#5](https://github.com/hexapode/fastSort/pull/5) | 2026-11-29 |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `11,040,610,226 cyc` | `12,285,725,465 cyc` | **1.11x** | [@hexapode](https://github.com/hexapode) | [#12](https://github.com/hexapode/fastSort/pull/12) | 2026-11-30 |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `11,036,440,061 cyc` | `12,285,725,465 cyc` | **1.11x** | [@hexapode](https://github.com/hexapode) | [#13](https://github.com/hexapode/fastSort/pull/13) | 2026-11-30 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | _native_ | _native_ | 0.47x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | _native_ | _native_ | 0.47x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | _native_ | _native_ | 0.47x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | _native_ | _native_ | 0.47x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | _native_ | _native_ | 0.46x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | _native_ | _native_ | 0.47x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | _native_ | _native_ | 0.52x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | _native_ | _native_ | 0.52x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | _native_ | _native_ | 0.52x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_1g`](fast_sort/src/algos/str_100g_1g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_10g`](fast_sort/src/algos/str_100g_10g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `303,969,770 cyc` | `317,293,384 cyc` | **1.04x** | [@hexapode](https://github.com/hexapode) | [#14](https://github.com/hexapode/fastSort/pull/14) | 2026-11-30 |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `9,960,603,863 cyc` | `11,563,641,257 cyc` | **1.16x** | [@hexapode](https://github.com/hexapode) | [#16](https://github.com/hexapode/fastSort/pull/16) | 2026-11-30 |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`7b113d5`](https://github.com/hexapode/fastSort/commit/7b113d5863236d03f0db7124900b8cbc8d385bc7) | 2026-11-29 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `10,100,995,459 cyc` | `11,563,641,257 cyc` | **1.14x** | [@hexapode](https://github.com/hexapode) | [#11](https://github.com/hexapode/fastSort/pull/11) | 2026-11-30 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | _native_ | _native_ | 0.13x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | _native_ | _native_ | 0.16x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | _native_ | _native_ | 0.15x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | _native_ | _native_ | 0.15x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | _native_ | _native_ | 0.16x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | _native_ | _native_ | 0.16x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | _native_ | _native_ | 0.16x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | — | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_1g`](fast_sort/src/algos/by_100g_1g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_10g`](fast_sort/src/algos/by_100g_10g.rs) | _external_ | — | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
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

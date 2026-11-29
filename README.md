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
_Deterministic evaluation via Valgrind Callgrind (`Estimated Cycles`, lower is better; 0.00% host-load noise). `vs std` > `1.00x` beats Rust's `slice::sort_unstable`._

### Top Contributors (Current Frontier Holders)

| Contributor | Frontier Cells Held |
| :--- | ---: |
| [@hexapode](https://github.com/hexapode) | 108 |

### Current Frontier — `1k` & `1m` (Callgrind `Estimated Cycles`)

| Triplet (`type_input_mem`) | Est. Cycles | Rust std | vs std | Record Holder | PR | Since |
| :--- | ---: | ---: | ---: | :--- | :--- | :--- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | `739,915,252` | `808,580,668` | **1.09x** | [@hexapode](https://github.com/hexapode) | [#3](https://github.com/hexapode/fastSort/pull/3) | 2026-11-29 |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | `105,661,449,248` | `18,900,723,648` | 0.18x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | `15,775,208,562` | `18,900,723,648` | **1.20x** | [@hexapode](https://github.com/hexapode) | [#1](https://github.com/hexapode/fastSort/pull/1) | 2026-11-29 |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | `3,097,464,752` | `1,467,305,591` | 0.47x | [@hexapode](https://github.com/hexapode) | [#4](https://github.com/hexapode/fastSort/pull/4) | 2026-11-29 |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | `141,720,998,809` | `29,358,151,236` | 0.21x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | `141,721,481,769` | `29,358,151,236` | 0.21x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | `305,732,052` | `270,174,026` | 0.88x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | `18,560,836,852` | `12,085,720,465` | 0.65x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | `18,561,002,102` | `12,085,720,465` | 0.65x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | `584,923,420` | `317,324,404` | 0.54x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | `47,411,170,270` | `11,434,636,257` | 0.24x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | `47,420,578,260` | `11,434,636,257` | 0.24x | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |

<details>
<summary><strong>Current Frontier — <code>10m</code>, <code>100m</code>, <code>1g</code>, <code>10g</code> &amp; <code>100g</code> (96 scale triplets, native vs <code>std</code>)</strong></summary>

| Triplet (`type_input_mem`) | vs std (native) | Record Holder | PR | Since |
| :--- | ---: | :--- | :--- | :--- |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_1k`](fast_sort/src/algos/int_100g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_1m`](fast_sort/src/algos/int_100g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_10m`](fast_sort/src/algos/int_100g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_100m`](fast_sort/src/algos/int_100g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_1g`](fast_sort/src/algos/int_100g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`int_100g_10g`](fast_sort/src/algos/int_100g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_1k`](fast_sort/src/algos/float_100g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_1m`](fast_sort/src/algos/float_100g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_10m`](fast_sort/src/algos/float_100g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_100m`](fast_sort/src/algos/float_100g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_1g`](fast_sort/src/algos/float_100g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`float_100g_10g`](fast_sort/src/algos/float_100g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_1k`](fast_sort/src/algos/str_100g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_1m`](fast_sort/src/algos/str_100g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_10m`](fast_sort/src/algos/str_100g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_100m`](fast_sort/src/algos/str_100g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_1g`](fast_sort/src/algos/str_100g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`str_100g_10g`](fast_sort/src/algos/str_100g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_1k`](fast_sort/src/algos/by_100g_1k.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_1m`](fast_sort/src/algos/by_100g_1m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_10m`](fast_sort/src/algos/by_100g_10m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_100m`](fast_sort/src/algos/by_100g_100m.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_1g`](fast_sort/src/algos/by_100g_1g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |
| [`by_100g_10g`](fast_sort/src/algos/by_100g_10g.rs) | — | [@hexapode](https://github.com/hexapode) | [`cdbb839`](https://github.com/hexapode/fastSort/commit/cdbb839b06c65963f55dc7a97910f7f11cf87c90) | 2026-11-29 |

</details>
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

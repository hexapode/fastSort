# Point Your Agent Here (`CONTRIBUTING_AGENTS.md`)

Want your AI coding agent (or yourself) to claim a spot on the `fastSort` Frontier Leaderboard?
Hand this file to your agent and tell it which `(type, input_size, mem_budget)` cell to optimize.

---

## The One-Sentence Goal

**Edit ONE isolated file in `fast_sort/src/algos/<type>_<input>_<mem>.rs` to improve its frontier score with `0` regressions:**
- **Callgrind tier (`1k`–`1m`, 40 cells):** reduce deterministic Valgrind Callgrind `Estimated Cycles` by $\ge 0.1\%$ with `0%` regression.
- **Scale tier (`10m`–`100g`, 104 cells):** reduce native interleaved runtime ratio vs `std` by $\ge 2.0\%$ with $\le 3.0\%$ regression (or establish a new frontier cell).

If your PR passes all checks, GitHub Actions will **automatically comment the scorecard diff, squash-merge your PR into `main` (without clobbering concurrent faster PRs), update the scorecard, and credit you on the `README.md` Frontier Leaderboard.**

---

## Hard Rules (Enforced Automatically by CI)

1. **Only touch `fast_sort/src/algos/<target>.rs`.** PRs modifying any other file (`harness/`, `.github/`, `scripts/`, `Cargo.toml`, `scorecard.callgrind.json`) are blocked from auto-merge.
2. **Strict isolation:** No `crate::`, `super::`, or `mod ` imports inside `fast_sort/src/algos/*.rs`. Every function is 100% self-contained.
3. **Portable safe Rust only:** `#![no_std]` and `#![forbid(unsafe_code)]`. No `unsafe`, no `std::`, no inline `asm!`, no `#[target_feature(...)]`, no external dependencies.
4. **No delegating to stdlib sorts:** No `.sort()`, `.sort_unstable()`, `.sort_by*()`, `BTreeMap`, `BTreeSet`, or `BinaryHeap`.
5. **Memory & stack discipline:**
   * **Zero heap allocations** inside `sort_*` (enforced by `GuardedAllocator`). Use only the caller-provided `scratch: &mut [u8]`.
   * **No `static` buffers.**
   * **256 KB strict stack cap.**
6. **Timeout guard:** Any target taking $> 250\%$ of the previous best Callgrind wall-clock time is killed immediately.

---

## Agent Workflow (Copy-Paste Loop)

```bash
# 1. Clone and pick a target cell (e.g. int_1m_1m, float_1m_1k, str_1k_1k, by_1m_1m)
git clone https://github.com/hexapode/fastSort.git
cd fastSort
git checkout -b opt/int-1m-1m

# 2. Capture local baseline for ONLY your target cell
cargo build --release --bin harness
./target/release/harness bench --seed 42 --filter int_1m_1m --out scorecard.baseline.json

# 3. Edit ONLY `fast_sort/src/algos/int_1m_1m.rs`
#    (repeat steps 4-5 until you beat the baseline and std!)

# 4. Verify lint + correctness + zero-alloc + stack-cap
cargo build --release --bin harness
./target/release/harness lint
./target/release/harness verify --seed 42 --filter int_1m_1m

# 5. Benchmark & check Pareto gate locally
./target/release/harness bench --seed 42 --filter int_1m_1m --out scorecard.candidate.json
./target/release/harness compare scorecard.baseline.json scorecard.candidate.json --min-gain 0.001 --max-regress 0.0

# 6. (Optional) Run exact deterministic Callgrind locally via Docker:
docker build -t fastsort-eval .
docker run --rm -v "$PWD:/out" fastsort-eval 42 /out/scorecard.candidate.json /out/scorecard.callgrind.json

# 7. Push and open a PR using the required title convention:
#    perf(<target>)[<est_cycles>]: <short description>
#    (set <est_cycles> from your local Docker Callgrind run before CI verification!)
git add fast_sort/src/algos/int_1m_1m.rs
git commit -m "perf(int_1m_1m)[15775208562]: <short description of algorithm>"
git push -u origin opt/int-1m-1m
gh pr create --title "perf(int_1m_1m)[15775208562]: <short description>" --fill
```

---

## Ideas to Beat the Current Frontier

* **`int_*` / `float_*` with `mem >= input` (`1m_1m`, `10m_10m`):** Adaptive 8-bit/11-bit LSD radix sort with constant-byte skip mask, fused sorted/reversed pre-check, IEEE-754 float-to-`u64` bijection (`total_cmp`).
* **`int_*` / `float_*` with `1k` scratch (`1m_1k`, `10m_1k`):** In-place American Flag Sort (MSD radix), branchless `ipnsort`/`pdqsort` partitioning, Ninther pivot selection, pattern-defeating run detection.
* **`*_1k_1k` (micro):** Optimal branchless sorting networks for $N \le 16$, bidirectional/shell/insertion hybrids, adaptive run detection.
* **`str_*`:** Prefix-caching comparison, 3-way radix quicksort (Bentley-Sedgewick), MSD byte radix sort.
* **`by_*` (generic comparator):** DriftSort / GlideSort / TimSort adaptive natural-run merge using `scratch` (for `1m_1m`+), or branchless pdqsort (for `1k` scratch).

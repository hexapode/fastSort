# Native optimization checklist

Scope: all 64 `type_input_scratch` triples in the README frontier. Snapshot: 2026-11-29 (America/Los_Angeles).

**30/64 have measured native wins: 12 merged and 18 candidate implementations awaiting publication/validation gates. 34 remain unvalidated.**

A native win means repeated paired measurements beat Rust std on aggregate batch time and the geometric mean across distributions, using multiple seeds on ARM64 macOS with Rust 1.95.0. It does not mean every distribution wins. These are local measurements, not yet a claim of equivalent performance on CI or other CPUs. Candidate status does not imply the implementation is on main.

Each target must be measured independently at its configured representative input size. Copied scores across scratch budgets, extrapolated timings, and smaller-input tests do not establish a win. The largest targets require suitable high-memory validation.

| Triple | Native result | Delivery |
| --- | --- | --- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | Measured win | [Merged PR #10](https://github.com/hexapode/fastSort/pull/10) |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | Measured win | [Merged PR #9](https://github.com/hexapode/fastSort/pull/9) |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | Measured win | [Merged PR #8](https://github.com/hexapode/fastSort/pull/8) |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | Measured win | Candidate: `codex/frontier-int_10m_1k`; publication pending |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | Measured win | Candidate: `codex/frontier-int_10m_1m`; publication pending |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | Measured win | Candidate: `codex/frontier-int_10m_10m`; publication pending |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | Measured win | Candidate: `codex/frontier-int_100m_1m`; publication pending |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | Not yet validated | Pending |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | Measured win | Candidate: `codex/frontier-int_100m_100m`; publication pending |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | Not yet validated | Pending |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | Not yet validated | Pending |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | Not yet validated | Pending |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | Not yet validated | Pending |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | Not yet validated | Pending |
| [`int_100g_1g`](fast_sort/src/algos/int_100g_1g.rs) | Not yet validated | Pending |
| [`int_100g_10g`](fast_sort/src/algos/int_100g_10g.rs) | Not yet validated | Pending |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | Measured win | [Merged PR #4](https://github.com/hexapode/fastSort/pull/4) |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | Measured win | [Merged PR #15](https://github.com/hexapode/fastSort/pull/15) |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | Measured win | [Merged PR #7](https://github.com/hexapode/fastSort/pull/7) |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | Measured win | Candidate: `codex/frontier-float_10m_1k`; publication pending |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | Measured win | Candidate: `codex/frontier-float_10m_1m`; publication pending |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | Measured win | Candidate: `codex/frontier-float_10m_10m`; publication pending |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | Not yet validated | Pending |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | Not yet validated | Pending |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | Measured win | Candidate: `codex/frontier-float_100m_100m`; publication pending |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | Not yet validated | Pending |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | Not yet validated | Pending |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | Not yet validated | Pending |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | Not yet validated | Pending |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | Not yet validated | Pending |
| [`float_100g_1g`](fast_sort/src/algos/float_100g_1g.rs) | Not yet validated | Pending |
| [`float_100g_10g`](fast_sort/src/algos/float_100g_10g.rs) | Not yet validated | Pending |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | Measured win | [Merged PR #5](https://github.com/hexapode/fastSort/pull/5) |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | Measured win | [Merged PR #12](https://github.com/hexapode/fastSort/pull/12) |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | Measured win | [Merged PR #13](https://github.com/hexapode/fastSort/pull/13) |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | Measured win | Candidate: `codex/frontier-str_10m_1k`; publication pending |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | Measured win | Candidate: `codex/frontier-str_10m_1m`; publication pending |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | Measured win | Candidate: `codex/frontier-str_10m_10m`; publication pending |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | Not yet validated | Pending |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | Not yet validated | Pending |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | Measured win | Candidate: `codex/frontier-str_100m_100m`; publication pending |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | Not yet validated | Pending |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | Not yet validated | Pending |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | Not yet validated | Pending |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | Not yet validated | Pending |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | Not yet validated | Pending |
| [`str_100g_1g`](fast_sort/src/algos/str_100g_1g.rs) | Not yet validated | Pending |
| [`str_100g_10g`](fast_sort/src/algos/str_100g_10g.rs) | Not yet validated | Pending |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | Measured win | [Merged PR #14](https://github.com/hexapode/fastSort/pull/14) |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | Measured win | [Merged PR #16](https://github.com/hexapode/fastSort/pull/16) |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | Measured win | [Merged PR #11](https://github.com/hexapode/fastSort/pull/11) |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | Measured win | Candidate: `codex/frontier-by_10m_1k`; publication pending |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | Measured win | Candidate: `codex/frontier-by_10m_1m`; publication pending |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | Measured win | Candidate: `codex/frontier-by_10m_10m`; publication pending |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | Measured win | Candidate: `codex/frontier-by_100m_1m`; publication pending |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | Not yet validated | Pending |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | Measured win | Candidate: `codex/frontier-by_100m_100m`; publication pending |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | Not yet validated | Pending |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | Not yet validated | Pending |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | Not yet validated | Pending |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | Not yet validated | Pending |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | Not yet validated | Pending |
| [`by_100g_1g`](fast_sort/src/algos/by_100g_1g.rs) | Not yet validated | Pending |
| [`by_100g_10g`](fast_sort/src/algos/by_100g_10g.rs) | Not yet validated | Pending |

# Native optimization checklist

Scope: the original 64 frontier triples plus the 36 specialists added by commit `7b113d5`: **100 tracked triples**. The current README frontier lists 92; eight new 10 MiB targets with 10/100 KiB scratch are additionally tracked here. Snapshot: 2026-11-29 (America/Los_Angeles).

**39 measured native wins: 12 merged and 27 open algorithm PRs.** All original frontier targets through 100 MiB have measured wins. Two additional 1 GiB candidates have passed correctness and await completed performance measurements; other new candidates remain under validation.

A native win means repeated paired measurements beat Rust std on aggregate batch time and geometric mean across distributions, using multiple seeds on ARM64 macOS with Rust 1.95.0. It does not mean every distribution wins. These are local results, not claims of equivalent performance on CI or other CPUs. Open PRs are not merged implementations.

Each target is measured independently at its configured representative input size. Copied scores across scratch budgets, extrapolated timings and smaller-input tests do not establish a win. Larger tiers use the harness representative sizes, not an implicit claim of full nominal-size measurement. The largest targets require suitable high-memory validation.

The existing CI gate does not automatically validate all scale targets. PR descriptions separate native evidence from measured Callgrind counts and disclose individual distribution regressions. No workflow changes are included in these algorithm PRs.

| Triple | Native result | Delivery |
| --- | --- | --- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | Measured win | [Merged PR #10](https://github.com/hexapode/fastSort/pull/10) |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | Measured win | [Merged PR #9](https://github.com/hexapode/fastSort/pull/9) |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | Measured win | [Merged PR #8](https://github.com/hexapode/fastSort/pull/8) |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | Measured win | [Open PR #20](https://github.com/hexapode/fastSort/pull/20) |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | Measured win | [Open PR #19](https://github.com/hexapode/fastSort/pull/19) |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | Measured win | [Open PR #18](https://github.com/hexapode/fastSort/pull/18) |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | Measured win | [Open PR #28](https://github.com/hexapode/fastSort/pull/28) |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | Measured win | [Open PR #37](https://github.com/hexapode/fastSort/pull/37) |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | Measured win | [Open PR #27](https://github.com/hexapode/fastSort/pull/27) |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | Not yet validated | Pending |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | Validation pending | Candidate prepared; pipeline deferred for smaller targets |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | Measured win | [Open PR #42](https://github.com/hexapode/fastSort/pull/42) |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | Not yet validated | Pending |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | Not yet validated | Pending |
| [`int_100g_1g`](fast_sort/src/algos/int_100g_1g.rs) | Not yet validated | Pending |
| [`int_100g_10g`](fast_sort/src/algos/int_100g_10g.rs) | Not yet validated | Pending |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | Measured win | [Merged PR #4](https://github.com/hexapode/fastSort/pull/4) |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | Measured win | [Merged PR #15](https://github.com/hexapode/fastSort/pull/15) |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | Measured win | [Merged PR #7](https://github.com/hexapode/fastSort/pull/7) |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | Measured win | [Open PR #34](https://github.com/hexapode/fastSort/pull/34) |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | Measured win | [Open PR #26](https://github.com/hexapode/fastSort/pull/26) |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | Measured win | [Open PR #21](https://github.com/hexapode/fastSort/pull/21) |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | Measured win | [Open PR #38](https://github.com/hexapode/fastSort/pull/38) |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | Measured win | [Open PR #40](https://github.com/hexapode/fastSort/pull/40) |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | Measured win | [Open PR #31](https://github.com/hexapode/fastSort/pull/31) |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | Not yet validated | Pending |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | Validation pending | Candidate prepared; pipeline deferred for smaller targets |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | Measured win | [Open PR #44](https://github.com/hexapode/fastSort/pull/44) |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | Not yet validated | Pending |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | Not yet validated | Pending |
| [`float_100g_1g`](fast_sort/src/algos/float_100g_1g.rs) | Not yet validated | Pending |
| [`float_100g_10g`](fast_sort/src/algos/float_100g_10g.rs) | Not yet validated | Pending |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | Measured win | [Merged PR #5](https://github.com/hexapode/fastSort/pull/5) |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | Measured win | [Merged PR #12](https://github.com/hexapode/fastSort/pull/12) |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | Measured win | [Merged PR #13](https://github.com/hexapode/fastSort/pull/13) |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | Measured win | [Open PR #24](https://github.com/hexapode/fastSort/pull/24) |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | Measured win | [Open PR #35](https://github.com/hexapode/fastSort/pull/35) |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | Measured win | [Open PR #25](https://github.com/hexapode/fastSort/pull/25) |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | Measured win | [Open PR #43](https://github.com/hexapode/fastSort/pull/43) |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | Measured win | [Open PR #39](https://github.com/hexapode/fastSort/pull/39) |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | Measured win | [Open PR #32](https://github.com/hexapode/fastSort/pull/32) |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | Not yet validated | Pending |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | Not yet validated | Pending |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | Measurement pending | Full-size correctness passed; native run active |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | Not yet validated | Pending |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | Not yet validated | Pending |
| [`str_100g_1g`](fast_sort/src/algos/str_100g_1g.rs) | Not yet validated | Pending |
| [`str_100g_10g`](fast_sort/src/algos/str_100g_10g.rs) | Not yet validated | Pending |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | Measured win | [Merged PR #14](https://github.com/hexapode/fastSort/pull/14) |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | Measured win | [Merged PR #16](https://github.com/hexapode/fastSort/pull/16) |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | Measured win | [Merged PR #11](https://github.com/hexapode/fastSort/pull/11) |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | Measured win | [Open PR #33](https://github.com/hexapode/fastSort/pull/33) |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | Measured win | [Open PR #23](https://github.com/hexapode/fastSort/pull/23) |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | Measured win | [Open PR #22](https://github.com/hexapode/fastSort/pull/22) |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | Measured win | [Open PR #29](https://github.com/hexapode/fastSort/pull/29) |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | Measured win | [Open PR #41](https://github.com/hexapode/fastSort/pull/41) |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | Measured win | [Open PR #30](https://github.com/hexapode/fastSort/pull/30) |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | Not yet validated | Pending |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | Measured win | [Open PR #45](https://github.com/hexapode/fastSort/pull/45) |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | Not yet measured | Full-size correctness passed; timing deferred for smaller targets |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | Not yet validated | Pending |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | Not yet validated | Pending |
| [`by_100g_1g`](fast_sort/src/algos/by_100g_1g.rs) | Not yet validated | Pending |
| [`by_100g_10g`](fast_sort/src/algos/by_100g_10g.rs) | Not yet validated | Pending |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | Not yet validated | Candidate preparation in progress |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | Not yet validated | Pending |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | Not yet validated | Pending |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | Not yet validated | Candidate preparation in progress |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | Needs tuning | Initial candidate slower than std; tuning and validation queued |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | Not yet validated | Pending |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | Not yet validated | Pending |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | Not yet validated | Pending |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | Not yet validated | Pending |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | Not yet validated | Pending |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | Not yet validated | Pending |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | Not yet validated | Pending |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | Needs tuning | Initial candidate slower than std; tuning and validation queued |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | Not yet validated | Candidate preparation in progress |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | Not yet validated | Pending |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | Not yet validated | Pending |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | Not yet validated | Pending |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | Not yet validated | Pending |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | Not yet validated | Pending |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | Not yet validated | Pending |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | Not yet validated | Pending |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | Validation pending | Candidate prepared; checks and native timing queued |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | Not yet validated | Pending |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | Not yet validated | Pending |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | Not yet validated | Pending |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | Not yet validated | Pending |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | Not yet validated | Pending |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | Not yet validated | Pending |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | Not yet validated | Pending |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | Not yet validated | Pending |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | Not yet validated | Pending |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | Needs tuning | Initial candidate slower than std; tuning and validation queued |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | Not yet validated | Pending |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | Not yet validated | Pending |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | Not yet validated | Pending |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | Not yet validated | Pending |

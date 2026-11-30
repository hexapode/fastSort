# Native optimization checklist

Scope: **all 144 specialist triples exposed by the library**, including the 92 README frontier cells and 52 additional scratch-budget combinations. Snapshot: 2026-11-29 (America/Los_Angeles).

**85 distinct targets have measured native wins; 51 have merged improvements. 35 algorithm PRs are open.** All original frontier targets through 100 MiB have measured wins. New small-target optimizations are progressing independently; large-target pipelines are resuming alongside the small-target tuning round.

A native win means repeated paired measurements beat Rust std on aggregate batch time and geometric mean across distributions, using multiple seeds on ARM64 macOS with Rust 1.95.0. It does not mean every distribution wins. These are local results, not claims of equivalent performance on CI or other CPUs. Open PRs are not merged implementations.

Recent upstream native CI results identify cross-platform follow-ups despite local wins: `str_10m_1k` candidate/std 1.0261 ([run](https://github.com/hexapode/fastSort/actions/runs/46344078335)), `str_100m_1m` 1.0311 ([run](https://github.com/hexapode/fastSort/actions/runs/46352267514)). The merged main scale scorecard additionally records `str_100m_10m` at 1.173785 and `str_1g_1g` at 1.324285 ([scorecard](https://github.com/hexapode/fastSort/blob/145e1c1/scorecard.scale.json)). These four remaining targets improved the stored implementation baseline, but did not beat std on that CI host. They remain follow-up work; the local win count is not cross-platform completion.

The open `str_10m_1k` follow-up [PR #95](https://github.com/hexapode/fastSort/pull/95) has not resolved its Linux gap: [CI](https://github.com/hexapode/fastSort/actions/runs/46356302153) measured score 1.0492 and candidate/std 13.01/12.36 ms, worse than the stored 1.0261 score despite local gains. It remains under optimization.

The `by_10m_1m` follow-up in [PR #93](https://github.com/hexapode/fastSort/pull/93) merged after [Linux CI attempt 2](https://github.com/hexapode/fastSort/actions/runs/46355069733/attempts/2) measured score 0.802491 and candidate/std batch times 8.137/8.876 ms, improving the previous score of 1.0903. Both attempts beat std; the retry resolved the initial transient GitHub mergeability state `UNKNOWN`. This observed CI performance gap is resolved.

The `str_100m_1m` hybrid follow-up merged in [PR #85](https://github.com/hexapode/fastSort/pull/85): local candidate/std batch ratios 0.801957/0.820967/0.818483 and geometric ratios 0.798045/0.815051/0.814983, with improvements over the previous implementation on all three seeds. Linux CI improved from 1.1103 to 1.0311, but candidate/std batch times remain 350.88/339.67 ms. This target still needs optimization to beat std; the gap is not resolved.

The newly opened [PR #84](https://github.com/hexapode/fastSort/pull/84) for `str_10m_10k` also needs a cross-platform follow-up: [Linux CI](https://github.com/hexapode/fastSort/actions/runs/46351917532) measured score 1.0437 and candidate/std batch times 13.06/12.46 ms despite the local native win. This is an additional open-target performance gap, separate from its missing baseline entry.

The `str_10m_1m` follow-up resolved its observed CI gap: [PR #72](https://github.com/hexapode/fastSort/pull/72) merged after [Linux CI](https://github.com/hexapode/fastSort/actions/runs/46348836692) measured score 0.965905 versus std, with candidate/std batch times 11.974/12.356 ms. This also improved the previous merged score of 1.0845.

The `str_100m_100m` follow-up also resolved its observed CI gap: [PR #78](https://github.com/hexapode/fastSort/pull/78) merged after [Linux CI](https://github.com/hexapode/fastSort/actions/runs/46350951881) measured score 0.9091 versus std, with candidate/std batch times 289.30/317.54 ms, improving the previous score of 1.1336.

[PR #88](https://github.com/hexapode/fastSort/pull/88) for `float_1g_10m` merged after [Linux CI](https://github.com/hexapode/fastSort/actions/runs/46354094384) measured score 0.6894 and candidate/std batch times 2933.53/3519.64 ms. [PR #90](https://github.com/hexapode/fastSort/pull/90) also merged: all three local seeds beat std and the prior implementation, but [Linux CI](https://github.com/hexapode/fastSort/actions/runs/46354535170) still trails std (score 1.173785; candidate/std 330.456/280.353 ms), improved from 1.269592. Its cross-platform gap remains open.

[PR #94](https://github.com/hexapode/fastSort/pull/94) for `int_1g_1m` merged after [Linux CI](https://github.com/hexapode/fastSort/actions/runs/46356059108) measured score 0.675872 and candidate/std batch times 1699.877/2116.571 ms. Both aggregates beat std at the configured one-GiB input size.

Each target is measured independently at its configured representative input size. Copied scores across scratch budgets, extrapolated timings and smaller-input tests do not establish a win. Larger tiers use the harness representative sizes, not an implicit claim of full nominal-size measurement. The largest targets require suitable high-memory validation.

Upstream CI now routes 10 MiB through 10 GiB tiers to native scale checks; smaller tiers use Callgrind. The 100 GiB tier still requires separate validation. PR descriptions separate native evidence from measured Callgrind counts and disclose individual distribution regressions. No workflow changes are included in these algorithm PRs.

Earlier small-target CI had a confirmed bootstrap dependency: [PR #47 run](https://github.com/hexapode/fastSort/actions/runs/46344169843) completed the changed `int_10k_10k` measurement (635,922,068 estimated cycles), but failed after untouched `int_1m_10k`, `int_1m_100k`, `float_1m_10k`, and `float_1m_100k` each reached the 1,200-second limit. Their independently validated replacements are PRs #51, #52, #50, and #49.

Upstream [commit 7a58cff](https://github.com/hexapode/fastSort/commit/7a58cfff010066099dd261344bbe6610251e1cd2) now evaluates only PR-modified Callgrind targets and accepts new scorecard entries. PR #96 merged under this corrected gate with 656,738,254 estimated cycles. All 36 older validated PRs have now been refreshed onto current main with byte-identical measured algorithm sources and target-only diffs; fresh CI results are being reviewed and merges are reflected below. Active revisions #84 and #95 remain owned by their optimization agents. No workflow changes were authored in these algorithm PRs.

The following new targets beat std in both Linux CI aggregates, but their earlier acceptance runs lacked stored baseline entries. They have been refreshed using the upstream fix. The new runs for PRs #82, #83, #86, #91 and #92 passed performance acceptance but encountered transient GitHub mergeability `UNKNOWN`; sequential retries are underway. PR #87 has merged. PR #51 likewise passed Callgrind acceptance and is being retried after its head was confirmed unchanged and mergeable. These gate failures are distinct from algorithm regressions; no baseline scores are fabricated. The `by_10m_10k` batch margin is small.

| Target | PR | Linux score vs std | Candidate /std batch ms | Evidence |
| --- | --- | --- | --- | --- |
| `float_10m_10k` | [#70](https://github.com/hexapode/fastSort/pull/70) | 0.6417 | 15.83 /20.17 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46348620061) |
| `float_10m_100k` | [#77](https://github.com/hexapode/fastSort/pull/77) | 0.6463 | 15.46 /20.03 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46350597966) |
| `float_100m_1k` | [#82](https://github.com/hexapode/fastSort/pull/82) | 0.7248 | 202.72 /248.86 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46351696743) |
| `int_10m_10k` | [#83](https://github.com/hexapode/fastSort/pull/83) | 0.8050 | 12.69 /14.45 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46351781273) |
| `by_10m_10k` | [#86](https://github.com/hexapode/fastSort/pull/86) | 0.9311 | 10.29 /10.49 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46352409355) |
| `int_100m_1k` | [#87](https://github.com/hexapode/fastSort/pull/87) | 0.8225 | 184.04 /189.97 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46352986567) |
| `str_10m_100k` | [#89](https://github.com/hexapode/fastSort/pull/89) | 0.8258 | 12.03 /14.55 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46354182738) |
| `int_10m_100k` | [#91](https://github.com/hexapode/fastSort/pull/91) | 0.5455 | 8.10 /13.91 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46354684231) |
| `by_10m_100k` | [#92](https://github.com/hexapode/fastSort/pull/92) | 0.9418 | 8.59 /8.79 | [CI run](https://github.com/hexapode/fastSort/actions/runs/46354863893) |

The refreshed Callgrind results below exceed the stored std cycle references despite local native wins. New-target acceptance alone does not prove a std win. Merge retries are held while these targets are optimized; these are estimated-cycle gaps, not native timing measurements.

| Target | Callgrind /std | Evidence |
| --- | --- | --- |
| `by_10k_10k` | 1.097050 | [PR #71 CI](https://github.com/hexapode/fastSort/actions/runs/46357219787) |
| `by_10k_1k` | 1.119975 | [PR #69 CI](https://github.com/hexapode/fastSort/actions/runs/46357228649) |
| `str_100k_10k` | 1.544951 | [PR #62 CI](https://github.com/hexapode/fastSort/actions/runs/46357262975) |
| `str_100k_1k` | 1.208097 | [PR #60 CI](https://github.com/hexapode/fastSort/actions/runs/46357267942) |
| `str_100k_100k` | 1.579921 | [PR #58 CI](https://github.com/hexapode/fastSort/actions/runs/46357279344) |
| `int_10k_1k` | 1.026911 | [PR #57 CI](https://github.com/hexapode/fastSort/actions/runs/46357283234) |
| `str_10k_10k` | 1.148593 | [PR #55 CI](https://github.com/hexapode/fastSort/actions/runs/46357294563) |
| `str_10k_1k` | 1.149646 | [PR #53 CI](https://github.com/hexapode/fastSort/actions/runs/46357305074) |

| Triple | Native result | Delivery |
| --- | --- | --- |
| [`int_1k_1k`](fast_sort/src/algos/int_1k_1k.rs) | Measured win | [Merged PR #10](https://github.com/hexapode/fastSort/pull/10) |
| [`int_1m_1k`](fast_sort/src/algos/int_1m_1k.rs) | Measured win | [Merged PR #9](https://github.com/hexapode/fastSort/pull/9) |
| [`int_1m_1m`](fast_sort/src/algos/int_1m_1m.rs) | Measured win | [Merged PR #8](https://github.com/hexapode/fastSort/pull/8) |
| [`int_10m_1k`](fast_sort/src/algos/int_10m_1k.rs) | Measured win | [Merged PR #20](https://github.com/hexapode/fastSort/pull/20) |
| [`int_10m_1m`](fast_sort/src/algos/int_10m_1m.rs) | Measured win | [Merged PR #19](https://github.com/hexapode/fastSort/pull/19) |
| [`int_10m_10m`](fast_sort/src/algos/int_10m_10m.rs) | Measured win | [Merged PR #18](https://github.com/hexapode/fastSort/pull/18) |
| [`int_100m_1m`](fast_sort/src/algos/int_100m_1m.rs) | Measured win | [Merged PR #28](https://github.com/hexapode/fastSort/pull/28) |
| [`int_100m_10m`](fast_sort/src/algos/int_100m_10m.rs) | Measured win | [Merged PR #37](https://github.com/hexapode/fastSort/pull/37) |
| [`int_100m_100m`](fast_sort/src/algos/int_100m_100m.rs) | Measured win | [Merged PR #27](https://github.com/hexapode/fastSort/pull/27) |
| [`int_1g_10m`](fast_sort/src/algos/int_1g_10m.rs) | Measured win | [Merged PR #75](https://github.com/hexapode/fastSort/pull/75) |
| [`int_1g_100m`](fast_sort/src/algos/int_1g_100m.rs) | Measured win | [Merged PR #63](https://github.com/hexapode/fastSort/pull/63) |
| [`int_1g_1g`](fast_sort/src/algos/int_1g_1g.rs) | Measured win | [Merged PR #42](https://github.com/hexapode/fastSort/pull/42) |
| [`int_10g_1g`](fast_sort/src/algos/int_10g_1g.rs) | Not yet validated | Pending |
| [`int_10g_10g`](fast_sort/src/algos/int_10g_10g.rs) | Measured win (configured 2 GiB representative) | [Open PR #97](https://github.com/hexapode/fastSort/pull/97) |
| [`int_100g_1g`](fast_sort/src/algos/int_100g_1g.rs) | Not yet validated | Pending |
| [`int_100g_10g`](fast_sort/src/algos/int_100g_10g.rs) | Not yet validated | Pending |
| [`float_1k_1k`](fast_sort/src/algos/float_1k_1k.rs) | Measured win | [Merged PR #4](https://github.com/hexapode/fastSort/pull/4) |
| [`float_1m_1k`](fast_sort/src/algos/float_1m_1k.rs) | Measured win | [Merged PR #15](https://github.com/hexapode/fastSort/pull/15) |
| [`float_1m_1m`](fast_sort/src/algos/float_1m_1m.rs) | Measured win | [Merged PR #7](https://github.com/hexapode/fastSort/pull/7) |
| [`float_10m_1k`](fast_sort/src/algos/float_10m_1k.rs) | Measured win | [Merged PR #34](https://github.com/hexapode/fastSort/pull/34) |
| [`float_10m_1m`](fast_sort/src/algos/float_10m_1m.rs) | Measured win | [Merged PR #26](https://github.com/hexapode/fastSort/pull/26) |
| [`float_10m_10m`](fast_sort/src/algos/float_10m_10m.rs) | Measured win | [Merged PR #21](https://github.com/hexapode/fastSort/pull/21) |
| [`float_100m_1m`](fast_sort/src/algos/float_100m_1m.rs) | Measured win | [Merged PR #38](https://github.com/hexapode/fastSort/pull/38) |
| [`float_100m_10m`](fast_sort/src/algos/float_100m_10m.rs) | Measured win | [Merged PR #40](https://github.com/hexapode/fastSort/pull/40) |
| [`float_100m_100m`](fast_sort/src/algos/float_100m_100m.rs) | Measured win | [Merged PR #31](https://github.com/hexapode/fastSort/pull/31) |
| [`float_1g_10m`](fast_sort/src/algos/float_1g_10m.rs) | Measured win | [Merged PR #88](https://github.com/hexapode/fastSort/pull/88) |
| [`float_1g_100m`](fast_sort/src/algos/float_1g_100m.rs) | Measured win | [Merged PR #61](https://github.com/hexapode/fastSort/pull/61) |
| [`float_1g_1g`](fast_sort/src/algos/float_1g_1g.rs) | Measured win | [Merged PR #44](https://github.com/hexapode/fastSort/pull/44) |
| [`float_10g_1g`](fast_sort/src/algos/float_10g_1g.rs) | Not yet validated | Pending |
| [`float_10g_10g`](fast_sort/src/algos/float_10g_10g.rs) | Not yet validated | Pending |
| [`float_100g_1g`](fast_sort/src/algos/float_100g_1g.rs) | Not yet validated | Pending |
| [`float_100g_10g`](fast_sort/src/algos/float_100g_10g.rs) | Not yet validated | Pending |
| [`str_1k_1k`](fast_sort/src/algos/str_1k_1k.rs) | Measured win | [Merged PR #5](https://github.com/hexapode/fastSort/pull/5) |
| [`str_1m_1k`](fast_sort/src/algos/str_1m_1k.rs) | Measured win | [Merged PR #12](https://github.com/hexapode/fastSort/pull/12) |
| [`str_1m_1m`](fast_sort/src/algos/str_1m_1m.rs) | Measured win | [Merged PR #13](https://github.com/hexapode/fastSort/pull/13) |
| [`str_10m_1k`](fast_sort/src/algos/str_10m_1k.rs) | Measured win | [Merged PR #24](https://github.com/hexapode/fastSort/pull/24); [Open follow-up PR #95](https://github.com/hexapode/fastSort/pull/95) |
| [`str_10m_1m`](fast_sort/src/algos/str_10m_1m.rs) | Measured win; Linux CI also beats std | [Merged PR #72](https://github.com/hexapode/fastSort/pull/72), supersedes PR #35 |
| [`str_10m_10m`](fast_sort/src/algos/str_10m_10m.rs) | Measured win | [Merged PR #25](https://github.com/hexapode/fastSort/pull/25) |
| [`str_100m_1m`](fast_sort/src/algos/str_100m_1m.rs) | Measured win | [Merged PR #85](https://github.com/hexapode/fastSort/pull/85), supersedes PR #43 |
| [`str_100m_10m`](fast_sort/src/algos/str_100m_10m.rs) | Measured win | [Merged PR #90](https://github.com/hexapode/fastSort/pull/90), supersedes PR #39 |
| [`str_100m_100m`](fast_sort/src/algos/str_100m_100m.rs) | Measured win; Linux CI also beats std | [Merged PR #78](https://github.com/hexapode/fastSort/pull/78), supersedes PR #32 |
| [`str_1g_10m`](fast_sort/src/algos/str_1g_10m.rs) | Not yet validated | Pending |
| [`str_1g_100m`](fast_sort/src/algos/str_1g_100m.rs) | Not yet validated | Pending |
| [`str_1g_1g`](fast_sort/src/algos/str_1g_1g.rs) | Measured win | [Merged PR #46](https://github.com/hexapode/fastSort/pull/46) |
| [`str_10g_1g`](fast_sort/src/algos/str_10g_1g.rs) | Not yet validated | Pending |
| [`str_10g_10g`](fast_sort/src/algos/str_10g_10g.rs) | Not yet validated | Pending |
| [`str_100g_1g`](fast_sort/src/algos/str_100g_1g.rs) | Not yet validated | Pending |
| [`str_100g_10g`](fast_sort/src/algos/str_100g_10g.rs) | Not yet validated | Pending |
| [`by_1k_1k`](fast_sort/src/algos/by_1k_1k.rs) | Measured win | [Merged PR #14](https://github.com/hexapode/fastSort/pull/14) |
| [`by_1m_1k`](fast_sort/src/algos/by_1m_1k.rs) | Measured win | [Merged PR #16](https://github.com/hexapode/fastSort/pull/16) |
| [`by_1m_1m`](fast_sort/src/algos/by_1m_1m.rs) | Measured win | [Merged PR #11](https://github.com/hexapode/fastSort/pull/11) |
| [`by_10m_1k`](fast_sort/src/algos/by_10m_1k.rs) | Measured win | [Merged PR #33](https://github.com/hexapode/fastSort/pull/33) |
| [`by_10m_1m`](fast_sort/src/algos/by_10m_1m.rs) | Measured win | [Merged PR #93](https://github.com/hexapode/fastSort/pull/93), supersedes PR #23 |
| [`by_10m_10m`](fast_sort/src/algos/by_10m_10m.rs) | Measured win | [Merged PR #22](https://github.com/hexapode/fastSort/pull/22) |
| [`by_100m_1m`](fast_sort/src/algos/by_100m_1m.rs) | Measured win | [Merged PR #29](https://github.com/hexapode/fastSort/pull/29) |
| [`by_100m_10m`](fast_sort/src/algos/by_100m_10m.rs) | Measured win | [Merged PR #41](https://github.com/hexapode/fastSort/pull/41) |
| [`by_100m_100m`](fast_sort/src/algos/by_100m_100m.rs) | Measured win | [Merged PR #30](https://github.com/hexapode/fastSort/pull/30) |
| [`by_1g_10m`](fast_sort/src/algos/by_1g_10m.rs) | Not yet validated | Pending |
| [`by_1g_100m`](fast_sort/src/algos/by_1g_100m.rs) | Measured win | [Merged PR #45](https://github.com/hexapode/fastSort/pull/45) |
| [`by_1g_1g`](fast_sort/src/algos/by_1g_1g.rs) | Measured win; Linux CI also beats std | [Merged PR #73](https://github.com/hexapode/fastSort/pull/73) |
| [`by_10g_1g`](fast_sort/src/algos/by_10g_1g.rs) | Not yet validated | Pending |
| [`by_10g_10g`](fast_sort/src/algos/by_10g_10g.rs) | Not yet validated | Pending |
| [`by_100g_1g`](fast_sort/src/algos/by_100g_1g.rs) | Not yet validated | Pending |
| [`by_100g_10g`](fast_sort/src/algos/by_100g_10g.rs) | Not yet validated | Pending |
| [`by_100k_100k`](fast_sort/src/algos/by_100k_100k.rs) | Measured win | [Open PR #54](https://github.com/hexapode/fastSort/pull/54) |
| [`by_100k_10k`](fast_sort/src/algos/by_100k_10k.rs) | Measured win | [Open PR #67](https://github.com/hexapode/fastSort/pull/67) |
| [`by_100k_1k`](fast_sort/src/algos/by_100k_1k.rs) | Measured win | [Merged PR #96](https://github.com/hexapode/fastSort/pull/96) |
| [`by_10k_10k`](fast_sort/src/algos/by_10k_10k.rs) | Measured win | [Open PR #71](https://github.com/hexapode/fastSort/pull/71) |
| [`by_10k_1k`](fast_sort/src/algos/by_10k_1k.rs) | Measured win | [Open PR #69](https://github.com/hexapode/fastSort/pull/69) |
| [`by_10m_100k`](fast_sort/src/algos/by_10m_100k.rs) | Measured win | [Merged PR #92](https://github.com/hexapode/fastSort/pull/92) |
| [`by_10m_10k`](fast_sort/src/algos/by_10m_10k.rs) | Measured win | [Open PR #86](https://github.com/hexapode/fastSort/pull/86) |
| [`by_1m_100k`](fast_sort/src/algos/by_1m_100k.rs) | Measured win | [Open PR #81](https://github.com/hexapode/fastSort/pull/81) |
| [`by_1m_10k`](fast_sort/src/algos/by_1m_10k.rs) | Measured win | [Open PR #80](https://github.com/hexapode/fastSort/pull/80) |
| [`float_100k_100k`](fast_sort/src/algos/float_100k_100k.rs) | Measured win | [Open PR #56](https://github.com/hexapode/fastSort/pull/56) |
| [`float_100k_10k`](fast_sort/src/algos/float_100k_10k.rs) | Measured win | [Open PR #59](https://github.com/hexapode/fastSort/pull/59) |
| [`float_100k_1k`](fast_sort/src/algos/float_100k_1k.rs) | Measured win | [Open PR #66](https://github.com/hexapode/fastSort/pull/66) |
| [`float_10k_10k`](fast_sort/src/algos/float_10k_10k.rs) | Measured win | [Open PR #48](https://github.com/hexapode/fastSort/pull/48) |
| [`float_10k_1k`](fast_sort/src/algos/float_10k_1k.rs) | Measured win | [Open PR #74](https://github.com/hexapode/fastSort/pull/74) |
| [`float_10m_100k`](fast_sort/src/algos/float_10m_100k.rs) | Measured win | [Open PR #77](https://github.com/hexapode/fastSort/pull/77) |
| [`float_10m_10k`](fast_sort/src/algos/float_10m_10k.rs) | Measured win | [Open PR #70](https://github.com/hexapode/fastSort/pull/70) |
| [`float_1m_100k`](fast_sort/src/algos/float_1m_100k.rs) | Measured win | [Open PR #49](https://github.com/hexapode/fastSort/pull/49) |
| [`float_1m_10k`](fast_sort/src/algos/float_1m_10k.rs) | Measured win | [Open PR #50](https://github.com/hexapode/fastSort/pull/50) |
| [`int_100k_100k`](fast_sort/src/algos/int_100k_100k.rs) | Measured win | [Open PR #65](https://github.com/hexapode/fastSort/pull/65) |
| [`int_100k_10k`](fast_sort/src/algos/int_100k_10k.rs) | Measured win | [Open PR #68](https://github.com/hexapode/fastSort/pull/68) |
| [`int_100k_1k`](fast_sort/src/algos/int_100k_1k.rs) | Measured win | [Open PR #76](https://github.com/hexapode/fastSort/pull/76) |
| [`int_10k_10k`](fast_sort/src/algos/int_10k_10k.rs) | Measured win | [Merged PR #47](https://github.com/hexapode/fastSort/pull/47) |
| [`int_10k_1k`](fast_sort/src/algos/int_10k_1k.rs) | Measured win | [Open PR #57](https://github.com/hexapode/fastSort/pull/57) |
| [`int_10m_100k`](fast_sort/src/algos/int_10m_100k.rs) | Measured win | [Open PR #91](https://github.com/hexapode/fastSort/pull/91) |
| [`int_10m_10k`](fast_sort/src/algos/int_10m_10k.rs) | Measured win | [Open PR #83](https://github.com/hexapode/fastSort/pull/83) |
| [`int_1m_100k`](fast_sort/src/algos/int_1m_100k.rs) | Measured win | [Open PR #52](https://github.com/hexapode/fastSort/pull/52) |
| [`int_1m_10k`](fast_sort/src/algos/int_1m_10k.rs) | Measured win | [Merged PR #51](https://github.com/hexapode/fastSort/pull/51) |
| [`str_100k_100k`](fast_sort/src/algos/str_100k_100k.rs) | Measured win | [Open PR #58](https://github.com/hexapode/fastSort/pull/58) |
| [`str_100k_10k`](fast_sort/src/algos/str_100k_10k.rs) | Measured win | [Open PR #62](https://github.com/hexapode/fastSort/pull/62) |
| [`str_100k_1k`](fast_sort/src/algos/str_100k_1k.rs) | Measured win | [Open PR #60](https://github.com/hexapode/fastSort/pull/60) |
| [`str_10k_10k`](fast_sort/src/algos/str_10k_10k.rs) | Measured win | [Open PR #55](https://github.com/hexapode/fastSort/pull/55) |
| [`str_10k_1k`](fast_sort/src/algos/str_10k_1k.rs) | Measured win | [Open PR #53](https://github.com/hexapode/fastSort/pull/53) |
| [`str_10m_100k`](fast_sort/src/algos/str_10m_100k.rs) | Measured win | [Open PR #89](https://github.com/hexapode/fastSort/pull/89) |
| [`str_10m_10k`](fast_sort/src/algos/str_10m_10k.rs) | Measured win | [Open PR #84](https://github.com/hexapode/fastSort/pull/84) |
| [`str_1m_100k`](fast_sort/src/algos/str_1m_100k.rs) | Measured win | [Open PR #79](https://github.com/hexapode/fastSort/pull/79) |
| [`str_1m_10k`](fast_sort/src/algos/str_1m_10k.rs) | Measured win | [Open PR #64](https://github.com/hexapode/fastSort/pull/64) |
| [`by_100g_100m`](fast_sort/src/algos/by_100g_100m.rs) | Not yet validated | Pending |
| [`by_100g_10m`](fast_sort/src/algos/by_100g_10m.rs) | Not yet validated | Pending |
| [`by_100g_1k`](fast_sort/src/algos/by_100g_1k.rs) | Not yet validated | Pending |
| [`by_100g_1m`](fast_sort/src/algos/by_100g_1m.rs) | Not yet validated | Pending |
| [`by_100m_1k`](fast_sort/src/algos/by_100m_1k.rs) | Not yet validated | Pending |
| [`by_10g_100m`](fast_sort/src/algos/by_10g_100m.rs) | Not yet validated | Pending |
| [`by_10g_10m`](fast_sort/src/algos/by_10g_10m.rs) | Not yet validated | Pending |
| [`by_10g_1k`](fast_sort/src/algos/by_10g_1k.rs) | Not yet validated | Pending |
| [`by_10g_1m`](fast_sort/src/algos/by_10g_1m.rs) | Not yet validated | Pending |
| [`by_1g_1k`](fast_sort/src/algos/by_1g_1k.rs) | Not yet validated | Pending |
| [`by_1g_1m`](fast_sort/src/algos/by_1g_1m.rs) | Not yet validated | Pending |
| [`float_100g_100m`](fast_sort/src/algos/float_100g_100m.rs) | Not yet validated | Pending |
| [`float_100g_10m`](fast_sort/src/algos/float_100g_10m.rs) | Not yet validated | Pending |
| [`float_100g_1k`](fast_sort/src/algos/float_100g_1k.rs) | Not yet validated | Pending |
| [`float_100g_1m`](fast_sort/src/algos/float_100g_1m.rs) | Not yet validated | Pending |
| [`float_100m_1k`](fast_sort/src/algos/float_100m_1k.rs) | Measured win | [Open PR #82](https://github.com/hexapode/fastSort/pull/82) |
| [`float_10g_100m`](fast_sort/src/algos/float_10g_100m.rs) | Not yet validated | Pending |
| [`float_10g_10m`](fast_sort/src/algos/float_10g_10m.rs) | Not yet validated | Pending |
| [`float_10g_1k`](fast_sort/src/algos/float_10g_1k.rs) | Not yet validated | Pending |
| [`float_10g_1m`](fast_sort/src/algos/float_10g_1m.rs) | Not yet validated | Pending |
| [`float_1g_1k`](fast_sort/src/algos/float_1g_1k.rs) | Not yet validated | Pending |
| [`float_1g_1m`](fast_sort/src/algos/float_1g_1m.rs) | Not yet validated | Pending |
| [`int_100g_100m`](fast_sort/src/algos/int_100g_100m.rs) | Not yet validated | Pending |
| [`int_100g_10m`](fast_sort/src/algos/int_100g_10m.rs) | Not yet validated | Pending |
| [`int_100g_1k`](fast_sort/src/algos/int_100g_1k.rs) | Not yet validated | Pending |
| [`int_100g_1m`](fast_sort/src/algos/int_100g_1m.rs) | Not yet validated | Pending |
| [`int_100m_1k`](fast_sort/src/algos/int_100m_1k.rs) | Measured win | [Merged PR #87](https://github.com/hexapode/fastSort/pull/87) |
| [`int_10g_100m`](fast_sort/src/algos/int_10g_100m.rs) | Not yet validated | Pending |
| [`int_10g_10m`](fast_sort/src/algos/int_10g_10m.rs) | Not yet validated | Pending |
| [`int_10g_1k`](fast_sort/src/algos/int_10g_1k.rs) | Not yet validated | Pending |
| [`int_10g_1m`](fast_sort/src/algos/int_10g_1m.rs) | Not yet validated | Pending |
| [`int_1g_1k`](fast_sort/src/algos/int_1g_1k.rs) | Not yet validated | Pending |
| [`int_1g_1m`](fast_sort/src/algos/int_1g_1m.rs) | Measured win | [Merged PR #94](https://github.com/hexapode/fastSort/pull/94) |
| [`str_100g_100m`](fast_sort/src/algos/str_100g_100m.rs) | Not yet validated | Pending |
| [`str_100g_10m`](fast_sort/src/algos/str_100g_10m.rs) | Not yet validated | Pending |
| [`str_100g_1k`](fast_sort/src/algos/str_100g_1k.rs) | Not yet validated | Pending |
| [`str_100g_1m`](fast_sort/src/algos/str_100g_1m.rs) | Not yet validated | Pending |
| [`str_100m_1k`](fast_sort/src/algos/str_100m_1k.rs) | Not yet validated | Pending |
| [`str_10g_100m`](fast_sort/src/algos/str_10g_100m.rs) | Not yet validated | Pending |
| [`str_10g_10m`](fast_sort/src/algos/str_10g_10m.rs) | Not yet validated | Pending |
| [`str_10g_1k`](fast_sort/src/algos/str_10g_1k.rs) | Not yet validated | Pending |
| [`str_10g_1m`](fast_sort/src/algos/str_10g_1m.rs) | Not yet validated | Pending |
| [`str_1g_1k`](fast_sort/src/algos/str_1g_1k.rs) | Not yet validated | Pending |
| [`str_1g_1m`](fast_sort/src/algos/str_1g_1m.rs) | Not yet validated | Pending |

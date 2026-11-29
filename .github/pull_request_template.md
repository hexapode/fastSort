<!--
REQUIRED PR TITLE FORMAT:
  perf(<target>)[<est_cycles>]: <short description>

Example:
  perf(float_1m_1m)[28081338884]: adaptive 8-bit LSD radix with IEEE-754 bijection
  perf(int_1k_1k)[728M]: branchless sorting network

Set [<est_cycles>] from your local Docker Callgrind measurement before CI verification.
-->

### Target Triplet
- Target: `fast_sort/src/algos/<target>.rs`
- Self-reported Callgrind Est. Cycles: `<est_cycles>`

### Summary of Algorithmic Change
- 

### Local Verification Checklist
- [ ] Only modified file(s) inside `fast_sort/src/algos/*.rs`
- [ ] `./target/release/harness lint` passed
- [ ] `./target/release/harness verify --seed 42 --filter <target>` passed
- [ ] Local Callgrind / bench improved over `scorecard.callgrind.json`

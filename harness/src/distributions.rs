//! Benchmark input generators (suite v2, anti-overfitting).
//!
//! Every distribution draws its *shape parameters* (strides, run counts, periods, cardinalities,
//! value ranges, float families, string vocabularies, ...) from the sample seed, so a sort cannot
//! key off one fixed instance (e.g. "values are exactly 0..n", "floats sit on a fixed grid",
//! "the period is exactly n/8", "strings use one of 6 known prefixes").
//!
//! The suite has three groups (see `Distribution::ALL`):
//! - 12 public families (the v1 names, now parameterised),
//! - 4 near-miss families that look like a common shortcut's trigger but break it late
//!   (a detector must be cheap *and* correct to pay off),
//! - 4 holdout composites whose recipe (segments, primitives, transforms) is derived from the
//!   seed. CI runs with a secret seed, so the exact holdout mixtures it scores are never public.
//!
//! All generation is deterministic (SplitMix64) and allocation is O(n): nothing is stored on disk.

/// Deterministic SplitMix64 PRNG so every platform generates bit-identical datasets
/// with ZERO disk storage (reproducible from 1 KB up to 100 GB).
#[derive(Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    #[inline]
    pub fn next_i64(&mut self) -> i64 {
        self.next_u64() as i64
    }

    #[inline]
    pub fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }

    /// Uniform integer in `[lo, hi]` (inclusive).
    #[inline]
    pub fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.next_usize(hi - lo + 1)
    }

    /// Returns a uniform f64 in (0, 1).
    #[inline]
    pub fn next_f64_unit(&mut self) -> f64 {
        let bits = (self.next_u64() >> 11) | 1;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    /// Uniform f64 in `[lo, hi)`.
    #[inline]
    pub fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64_unit()
    }

    /// Log-uniform f64 in `[lo, hi)` (both > 0).
    #[inline]
    pub fn log_uniform(&mut self, lo: f64, hi: f64) -> f64 {
        det_exp(self.uniform(det_ln(lo), det_ln(hi)))
    }

    /// Standard normal sample (Marsaglia polar method: only `ln` and `sqrt`, both bit-exact here).
    #[inline]
    pub fn normal(&mut self) -> f64 {
        loop {
            let a = 2.0 * self.next_f64_unit() - 1.0;
            let b = 2.0 * self.next_f64_unit() - 1.0;
            let q = a * a + b * b;
            if q > 0.0 && q < 1.0 {
                return a * (-2.0 * det_ln(q) / q).sqrt();
            }
        }
    }

    #[inline]
    pub fn chance(&mut self, p: f64) -> bool {
        self.next_f64_unit() < p
    }
}

// ---------------------------------------------------------------------------------------------
// Bit-exact math. Platform `ln`/`exp`/`powf`/`cos` come from the system libm and may differ by an
// ulp between macOS, glibc and musl, which would make float inputs (and therefore Callgrind
// counts) platform-dependent. These use only IEEE-754 `+ - * /` and `sqrt` (correctly rounded
// everywhere; Rust never contracts to FMA implicitly), so a seed yields identical bits on every
// machine. Accuracy (~1e-12 relative) is far beyond what input generation needs.
// ---------------------------------------------------------------------------------------------

const LN2: f64 = 0.693_147_180_559_945_3;

/// Natural log for finite x > 0.
pub fn det_ln(x: f64) -> f64 {
    let bits = x.to_bits();
    let mut e = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000); // [1, 2)
    if m > 1.414_213_562_373_095 {
        m *= 0.5;
        e += 1;
    }
    // ln(m) = 2 atanh(s), s = (m - 1) / (m + 1), |s| <= 0.1716.
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let mut term = s;
    let mut sum = 0.0;
    let mut k = 1.0;
    while k < 40.0 {
        sum += term / k;
        term *= s2;
        k += 2.0;
    }
    2.0 * sum + (e as f64) * LN2
}

/// e^x, saturating to 0 / +inf outside the finite range.
pub fn det_exp(x: f64) -> f64 {
    if x < -745.0 {
        return 0.0;
    }
    if x > 709.0 {
        return f64::INFINITY;
    }
    let k = (x / LN2 + if x >= 0.0 { 0.5 } else { -0.5 }) as i64;
    let r = x - (k as f64) * LN2; // |r| <= ~0.35
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut i = 1.0;
    while i < 24.0 {
        term = term * r / i;
        sum += term;
        i += 1.0;
    }
    // Scale by 2^k in two steps so subnormal results stay representable.
    let k1 = k / 2;
    let k2 = k - k1;
    sum * f64::from_bits(((1023 + k1) as u64) << 52) * f64::from_bits(((1023 + k2) as u64) << 52)
}

/// x^y for x > 0.
pub fn det_powf(x: f64, y: f64) -> f64 {
    det_exp(y * det_ln(x))
}

#[inline]
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

/// Public, non-reversible fingerprint of an evaluation seed. Scorecards store this instead of
/// the seed itself so a secret CI seed never leaks through committed files.
pub fn seed_fingerprint(seed: u64) -> u64 {
    mix64(seed ^ 0x5eed_f1a9_e2b1_7c3d) >> 32
}

/// 20-distribution suite (v2): 12 parameterised public families, 4 near-miss families and
/// 4 seed-derived holdout composites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distribution {
    UniformRandom,
    ZipfPowerLaw,
    Sorted,
    Reversed,
    NearlySorted1Pct,
    NearlySorted5Pct,
    AppendTail,
    SortedRuns,
    FewUnique16,
    FewUniqueSqrt,
    OrganPipe,
    Sawtooth,
    NearDensePerm,
    NearGrid,
    NearBlockRepeat,
    NearFewUnique,
    Holdout0,
    Holdout1,
    Holdout2,
    Holdout3,
}

/// Per-distribution speedup cap used by the score: gains beyond `SPEEDUP_CAP`x vs `std` on a
/// single distribution earn no extra credit.
pub const SPEEDUP_CAP: f64 = 4.0;

impl Distribution {
    pub const ALL: &'static [Distribution] = &[
        Distribution::UniformRandom,
        Distribution::ZipfPowerLaw,
        Distribution::Sorted,
        Distribution::Reversed,
        Distribution::NearlySorted1Pct,
        Distribution::NearlySorted5Pct,
        Distribution::AppendTail,
        Distribution::SortedRuns,
        Distribution::FewUnique16,
        Distribution::FewUniqueSqrt,
        Distribution::OrganPipe,
        Distribution::Sawtooth,
        Distribution::NearDensePerm,
        Distribution::NearGrid,
        Distribution::NearBlockRepeat,
        Distribution::NearFewUnique,
        Distribution::Holdout0,
        Distribution::Holdout1,
        Distribution::Holdout2,
        Distribution::Holdout3,
    ];

    /// Building blocks the holdout composites draw from (everything except the holdouts).
    const PRIMITIVES: &'static [Distribution] = &[
        Distribution::UniformRandom,
        Distribution::ZipfPowerLaw,
        Distribution::Sorted,
        Distribution::Reversed,
        Distribution::NearlySorted1Pct,
        Distribution::NearlySorted5Pct,
        Distribution::AppendTail,
        Distribution::SortedRuns,
        Distribution::FewUnique16,
        Distribution::FewUniqueSqrt,
        Distribution::OrganPipe,
        Distribution::Sawtooth,
        Distribution::NearDensePerm,
        Distribution::NearGrid,
        Distribution::NearBlockRepeat,
        Distribution::NearFewUnique,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Distribution::UniformRandom => "uniform_random",
            Distribution::ZipfPowerLaw => "zipf_power_law",
            Distribution::Sorted => "sorted",
            Distribution::Reversed => "reversed",
            Distribution::NearlySorted1Pct => "nearly_sorted_local",
            Distribution::NearlySorted5Pct => "nearly_sorted_global",
            Distribution::AppendTail => "append_tail",
            Distribution::SortedRuns => "sorted_runs",
            Distribution::FewUnique16 => "few_unique_small",
            Distribution::FewUniqueSqrt => "few_unique_pow",
            Distribution::OrganPipe => "organ_pipe",
            Distribution::Sawtooth => "sawtooth",
            Distribution::NearDensePerm => "near_dense_perm",
            Distribution::NearGrid => "near_grid",
            Distribution::NearBlockRepeat => "near_block_repeat",
            Distribution::NearFewUnique => "near_few_unique",
            Distribution::Holdout0 => "holdout_0",
            Distribution::Holdout1 => "holdout_1",
            Distribution::Holdout2 => "holdout_2",
            Distribution::Holdout3 => "holdout_3",
        }
    }

    pub fn from_name(name: &str) -> Option<Distribution> {
        Self::ALL.iter().copied().find(|d| d.name() == name)
    }

    /// Score weight: unstructured real-world data counts more than any single structured pattern.
    pub fn weight(&self) -> f64 {
        match self {
            Distribution::UniformRandom => 3.0,
            Distribution::ZipfPowerLaw => 2.0,
            _ => 1.0,
        }
    }

    fn salt(&self) -> u64 {
        (*self as u64 + 1).wrapping_mul(0xa076_1d64_78bd_642f)
    }
}

/// Weighted geometric mean of per-distribution `candidate / std` cost ratios (lower is better),
/// with each ratio floored at `1 / SPEEDUP_CAP`. Shared by the native and Callgrind tiers.
pub fn capped_weighted_score(ratios: &[(Distribution, f64)]) -> f64 {
    let mut num = 0.0;
    let mut den = 0.0;
    for &(d, r) in ratios {
        let capped = r.max(1.0 / SPEEDUP_CAP);
        num += d.weight() * capped.ln();
        den += d.weight();
    }
    if den == 0.0 {
        1.0
    } else {
        (num / den).exp()
    }
}

// ---------------------------------------------------------------------------------------------
// Integer generators
// ---------------------------------------------------------------------------------------------

/// Non-decreasing sequence with a random start and random (non-constant) steps.
fn push_sorted_steps(v: &mut Vec<i64>, len: usize, p: &mut Rng, rng: &mut Rng) {
    let start = p.next_i64() >> p.range(20, 30);
    let max_step = match p.next_usize(4) {
        0 => p.range(1, 4),
        1 => p.range(5, 64),
        2 => p.range(65, 4096),
        _ => p.range(4097, 1 << 20),
    } as u64;
    let mut cur = start;
    for _ in 0..len {
        v.push(cur);
        cur = cur.wrapping_add(rng.next_u64().wrapping_rem(max_step + 1) as i64);
    }
}

fn gen_ints_inner(n: usize, dist: Distribution, seed: u64, depth: u32) -> Vec<i64> {
    let base = seed ^ (n as u64).wrapping_mul(0x517cc1b727220a95) ^ dist.salt();
    // `p` draws the shape parameters, `rng` the values.
    let mut p = Rng::new(mix64(base ^ 0x9a8a_3e7e_5e7f_0001));
    let mut rng = Rng::new(base);
    let mut v: Vec<i64> = Vec::with_capacity(n);
    if n == 0 {
        return v;
    }
    match dist {
        Distribution::UniformRandom => {
            // Key width varies (24..=64 significant bits) with a random offset.
            let bits = p.range(24, 64) as u32;
            let offset = if bits < 64 { p.next_i64() >> (bits.min(62) + 1) } else { 0 };
            for _ in 0..n {
                let x = if bits == 64 { rng.next_i64() } else { (rng.next_u64() >> (64 - bits)) as i64 };
                v.push(x.wrapping_add(offset));
            }
        }
        Distribution::ZipfPowerLaw => {
            // Pareto ranks with a random tail exponent and cap, scattered by an odd multiplier so
            // hot keys are not small consecutive integers.
            let alpha = p.uniform(0.6, 2.0);
            let cap = p.log_uniform(1e3, 1e12);
            let mult = p.next_u64() | 1;
            let xor = p.next_u64();
            for _ in 0..n {
                let u = rng.next_f64_unit();
                let rank = det_powf(u, -1.0 / alpha).min(cap) as u64;
                v.push((rank.wrapping_mul(mult) ^ xor) as i64);
            }
        }
        Distribution::Sorted => push_sorted_steps(&mut v, n, &mut p, &mut rng),
        Distribution::Reversed => {
            push_sorted_steps(&mut v, n, &mut p, &mut rng);
            v.reverse();
        }
        Distribution::NearlySorted1Pct => {
            push_sorted_steps(&mut v, n, &mut p, &mut rng);
            let frac = p.uniform(0.005, 0.02);
            let radius = p.range(2, 64);
            let swaps = ((n as f64 * frac) as usize).max(1);
            if n > 1 {
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = (a + 1 + rng.next_usize(radius)) % n;
                    v.swap(a, b);
                }
            }
        }
        Distribution::NearlySorted5Pct => {
            push_sorted_steps(&mut v, n, &mut p, &mut rng);
            let frac = p.uniform(0.03, 0.08);
            let swaps = ((n as f64 * frac) as usize).max(1);
            if n > 1 {
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = rng.next_usize(n);
                    v.swap(a, b);
                }
            }
        }
        Distribution::AppendTail => {
            let frac = p.uniform(0.80, 0.97);
            let sorted_len = ((n as f64) * frac) as usize;
            push_sorted_steps(&mut v, sorted_len, &mut p, &mut rng);
            let (lo, hi) = if sorted_len > 0 { (v[0], v[sorted_len - 1]) } else { (0, 1 << 20) };
            let span = (hi.wrapping_sub(lo) as u64).max(1);
            // Tail values fall inside and a little beyond the sorted prefix's range.
            let reach = span.saturating_add(span / 4).max(1);
            for _ in sorted_len..n {
                v.push(lo.wrapping_add((rng.next_u64() % reach) as i64));
            }
        }
        Distribution::SortedRuns => {
            let runs = p.range(2, 64).min(n);
            // Random run boundaries (unequal lengths).
            let mut cuts: Vec<usize> = (0..runs - 1).map(|_| rng.next_usize(n + 1)).collect();
            cuts.push(0);
            cuts.push(n);
            cuts.sort_unstable();
            for w in cuts.windows(2) {
                let mut rp = Rng::new(p.next_u64());
                push_sorted_steps(&mut v, w[1] - w[0], &mut rp, &mut rng);
            }
        }
        Distribution::FewUnique16 => {
            let card = p.range(2, 64) as u64;
            let salt = p.next_u64();
            let shift = p.range(0, 40) as u32;
            for _ in 0..n {
                let k = rng.next_u64() % card;
                v.push((mix64(k ^ salt) as i64) >> shift);
            }
        }
        Distribution::FewUniqueSqrt => {
            let e = p.uniform(0.35, 0.65);
            let card = (det_powf(n as f64, e) as u64).max(2);
            let salt = p.next_u64();
            let shift = p.range(0, 24) as u32;
            for _ in 0..n {
                let k = rng.next_u64() % card;
                v.push((mix64(k ^ salt) as i64) >> shift);
            }
        }
        Distribution::OrganPipe => {
            let peak = ((n as f64) * p.uniform(0.2, 0.8)) as usize;
            push_sorted_steps(&mut v, peak, &mut p, &mut rng);
            let mut down = Vec::with_capacity(n - peak);
            let mut p2 = Rng::new(p.next_u64());
            push_sorted_steps(&mut down, n - peak, &mut p2, &mut rng);
            down.reverse();
            v.extend_from_slice(&down);
        }
        Distribution::Sawtooth => {
            // Teeth of jittered length, each with its own base offset and steps: never exact copies.
            let teeth = p.range(3, 40);
            let nominal = (n / teeth).max(1);
            let mut filled = 0;
            while filled < n {
                let jitter = rng.uniform(0.8, 1.2);
                let len = (((nominal as f64) * jitter) as usize).max(1).min(n - filled);
                let mut tp = Rng::new(p.next_u64());
                push_sorted_steps(&mut v, len, &mut tp, &mut rng);
                filled += len;
            }
        }
        Distribution::NearDensePerm => {
            // A dense permutation of `offset..offset+n` (nearly sorted), except one late element
            // duplicates another value: in-place cycle placement must detect it and back out.
            let offset = p.next_i64() >> p.range(8, 40);
            for i in 0..n {
                v.push(offset.wrapping_add(i as i64));
            }
            if n > 1 {
                let swaps = ((n as f64 * p.uniform(0.01, 0.05)) as usize).max(1);
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = rng.next_usize(n);
                    v.swap(a, b);
                }
                let late = n - 1 - rng.next_usize((n / 10).max(1));
                let src = rng.next_usize(n);
                if src != late {
                    v[late] = v[src];
                } else {
                    v[late] = v[(late + 1) % n];
                }
            }
        }
        Distribution::NearGrid => {
            // Evenly spaced keys (random stride/offset, lightly shuffled) with a few late values
            // knocked off the grid: interpolated placement must verify and back out.
            let stride = p.range(2, 100) as i64;
            let offset = p.next_i64() >> p.range(12, 40);
            for i in 0..n {
                v.push(offset.wrapping_add((i as i64).wrapping_mul(stride)));
            }
            if n > 1 {
                let swaps = ((n as f64 * p.uniform(0.0, 0.02)) as usize).max(1);
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = (a + 1 + rng.next_usize(16)) % n;
                    v.swap(a, b);
                }
                let knocks = p.range(1, 8);
                for _ in 0..knocks {
                    let i = n - 1 - rng.next_usize((n / 8).max(1));
                    v[i] = v[i].wrapping_add(1 + rng.next_usize((stride - 1) as usize) as i64);
                }
            }
        }
        Distribution::NearBlockRepeat => {
            // One random block repeated r times, then a single element of the last copy changed.
            let r = p.range(2, 16).min(n.max(1));
            let block = (n / r).max(1);
            for _ in 0..block {
                v.push(rng.next_i64() >> p.range(0, 32));
            }
            while v.len() < n {
                let take = block.min(n - v.len());
                v.extend_from_within(0..take);
            }
            if n > block {
                let i = n - 1 - rng.next_usize(block.min(n - block));
                v[i] = v[i].wrapping_add(1);
            }
        }
        Distribution::NearFewUnique => {
            // Few distinct keys for most of the input, then a late tail of fresh distinct values
            // that overflows any small counting table near the end.
            let card = p.range(4, 32) as u64;
            let salt = p.next_u64();
            let tail = ((n as f64) * p.uniform(0.005, 0.02)) as usize;
            let tail = tail.max((n / 64).min(16_384)).min(n);
            for _ in 0..(n - tail) {
                v.push(mix64((rng.next_u64() % card) ^ salt) as i64);
            }
            for _ in 0..tail {
                v.push(rng.next_i64());
            }
        }
        Distribution::Holdout0 | Distribution::Holdout1 | Distribution::Holdout2 | Distribution::Holdout3 => {
            if depth > 0 {
                // Never nest composites; fall back to a random primitive.
                let d = Distribution::PRIMITIVES[p.next_usize(Distribution::PRIMITIVES.len())];
                return gen_ints_inner(n, d, mix64(base), depth + 1);
            }
            gen_holdout(&mut v, n, &mut p, &mut rng, depth);
        }
    }
    debug_assert_eq!(v.len(), n);
    v
}

/// Seed-derived composite: 2..=6 segments, each a random primitive with a random value offset,
/// followed by a random global transform. With a secret seed the recipe is unknown in advance.
fn gen_holdout(v: &mut Vec<i64>, n: usize, p: &mut Rng, rng: &mut Rng, depth: u32) {
    let segs = p.range(2, 6).min(n);
    let mut cuts: Vec<usize> = (0..segs - 1).map(|_| p.next_usize(n + 1)).collect();
    cuts.push(0);
    cuts.push(n);
    cuts.sort_unstable();
    let overlap = p.chance(0.5);
    for w in cuts.windows(2) {
        let len = w[1] - w[0];
        let d = Distribution::PRIMITIVES[p.next_usize(Distribution::PRIMITIVES.len())];
        let seg = gen_ints_inner(len, d, p.next_u64(), depth + 1);
        let shift = if overlap { 0 } else { p.next_i64() >> 2 };
        v.extend(seg.into_iter().map(|x| x.wrapping_add(shift)));
    }
    match p.next_usize(4) {
        0 => {}
        1 => v.reverse(),
        2 => {
            // Riffle the two halves together.
            let half = n / 2;
            let tmp: Vec<i64> = v.clone();
            for i in 0..n {
                let src = if i % 2 == 0 { i / 2 } else { half + i / 2 };
                v[i] = tmp[src.min(n - 1)];
            }
        }
        _ => {
            // Light global noise: a few random swaps.
            let swaps = (n / 200).max(1);
            if n > 1 {
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = rng.next_usize(n);
                    v.swap(a, b);
                }
            }
        }
    }
}

pub fn gen_ints(n: usize, dist: Distribution, seed: u64) -> Vec<i64> {
    gen_ints_inner(n, dist, seed, 0)
}

// ---------------------------------------------------------------------------------------------
// Float generators
// ---------------------------------------------------------------------------------------------

pub fn gen_floats(n: usize, dist: Distribution, seed: u64, include_specials: bool) -> Vec<f64> {
    let fseed = seed ^ 0xf10a_75eed;
    let mut p = Rng::new(mix64(fseed ^ dist.salt() ^ (n as u64)));
    let mut v: Vec<f64> = match dist {
        Distribution::UniformRandom => {
            // A real-valued family rather than scaled integers.
            let mut rng = Rng::new(mix64(fseed ^ 0x0f10a7));
            match p.next_usize(3) {
                0 => {
                    let mu = p.uniform(-1e3, 1e3);
                    let sigma = p.log_uniform(1e-3, 1e6);
                    (0..n).map(|_| mu + sigma * rng.normal()).collect()
                }
                1 => {
                    let a = p.uniform(-1e6, 1e6);
                    let w = p.log_uniform(1e-6, 1e9);
                    (0..n).map(|_| rng.uniform(a, a + w)).collect()
                }
                _ => {
                    let mu = p.uniform(-5.0, 5.0);
                    let sigma = p.uniform(0.2, 3.0);
                    (0..n)
                        .map(|_| {
                            let x = det_exp(mu + sigma * rng.normal());
                            if rng.chance(0.3) { -x } else { x }
                        })
                        .collect()
                }
            }
        }
        Distribution::ZipfPowerLaw => {
            let mut rng = Rng::new(mix64(fseed ^ 0x2f1f));
            let alpha = p.uniform(0.6, 2.0);
            let scale = p.log_uniform(1e-6, 1e6);
            let neg = p.uniform(0.0, 0.5);
            (0..n)
                .map(|_| {
                    let x = scale * det_powf(rng.next_f64_unit(), -1.0 / alpha);
                    if rng.chance(neg) { -x } else { x }
                })
                .collect()
        }
        _ => {
            // Structured families: random affine image of the integer generator. Ties stay ties,
            // orderings are preserved (or mirrored), and spacing is never a fixed public grid.
            let ints = gen_ints(n, dist, fseed);
            let scale = p.log_uniform(1e-9, 1e3) * if p.chance(0.2) { -1.0 } else { 1.0 };
            let offset = p.uniform(-1e6, 1e6);
            ints.into_iter().map(|x| (x as f64) * scale + offset).collect()
        }
    };

    if include_specials && n >= 8 {
        v[0] = f64::NAN;
        v[1] = -0.0;
        v[2] = 0.0;
        v[3] = f64::NEG_INFINITY;
        v[4] = f64::INFINITY;
        v[5] = -f64::NAN;
        v[6] = f64::MIN_POSITIVE;
        v[7] = -f64::MIN_POSITIVE;
    }
    v
}

// ---------------------------------------------------------------------------------------------
// String generators
// ---------------------------------------------------------------------------------------------

const ALPHABET: &[&str] = &[
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "k", "l", "m", "n", "o", "p", "r", "s", "t", "u", "w",
    "x", "y", "z", "A", "B", "C", "Q", "X", "0", "1", "7", "9", "/", ".", "_", "-", ":", "é", "ü", "ß",
    "日", "本", "€",
];

/// Random prefix-free, sorted vocabulary of 1..=48 prefixes (lengths 0..=32).
fn vocabulary(p: &mut Rng) -> Vec<String> {
    let count = p.range(1, 48);
    let mut words: Vec<String> = (0..count)
        .map(|_| {
            let len = if p.chance(0.1) { 0 } else { p.range(1, 32) };
            let mut s = String::new();
            // Shared stems make prefixes overlap, like real paths / URLs / identifiers.
            for _ in 0..len {
                s.push_str(ALPHABET[p.next_usize(ALPHABET.len())]);
            }
            s
        })
        .collect();
    if p.chance(0.5) && words.len() > 1 {
        let stem_len = p.range(4, 24);
        let stem: String = (0..stem_len).map(|_| ALPHABET[p.next_usize(ALPHABET.len())]).collect();
        for w in words.iter_mut() {
            *w = format!("{}{}", stem, w);
        }
    }
    words.sort();
    words.dedup();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for w in words {
        if out.last().map_or(true, |last: &String| !w.starts_with(last.as_str())) {
            out.push(w);
        }
    }
    out
}

/// Generates realistic strings (paths / URLs / identifiers) whose order matches the integer
/// generator's order, so sorted / run / few-unique structure carries over to the string domain.
pub fn gen_strings(n: usize, dist: Distribution, seed: u64) -> Vec<String> {
    let ints = gen_ints(n, dist, seed ^ 0x5712_165e);
    let mut p = Rng::new(mix64(seed ^ 0x57_0ca6 ^ dist.salt() ^ (n as u64)));
    let vocab = vocabulary(&mut p);
    let (lo, hi) = ints.iter().fold((i64::MAX, i64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    let span = if n == 0 { 0u64 } else { hi.wrapping_sub(lo) as u64 };
    let radix: u64 = [10, 16, 36][p.next_usize(3)];
    let mut width = 1usize;
    let mut cap = radix;
    // Fixed width per input (wide enough for the whole span) keeps digit order == numeric order.
    while cap <= span && cap != u64::MAX {
        width += 1;
        cap = cap.saturating_mul(radix);
    }
    if cap == u64::MAX {
        width += 1;
    }
    let tail_max = p.range(0, 12);
    let sep = ["", "/", "_", "-", ":", "#"][p.next_usize(6)];
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    ints.into_iter()
        .map(|x| {
            let off = x.wrapping_sub(lo) as u64;
            // Monotone bucket -> prefix keeps string order == integer order.
            let bucket = ((off as u128 * vocab.len() as u128) / (span as u128 + 1)) as usize;
            let mut s = String::with_capacity(vocab[bucket].len() + width + tail_max + 2);
            s.push_str(&vocab[bucket]);
            s.push_str(sep);
            let mut digits = [0u8; 64];
            let mut d = off;
            debug_assert!(width <= 64);
            for k in (0..width).rev() {
                digits[k] = DIGITS[(d % radix) as usize];
                d /= radix;
            }
            s.push_str(core::str::from_utf8(&digits[..width]).unwrap());
            // Variable-length tail that depends only on the value (equal keys stay equal).
            let h = mix64(x as u64 ^ 0x7a11);
            let tl = if tail_max == 0 { 0 } else { (h % (tail_max as u64 + 1)) as usize };
            for k in 0..tl {
                s.push(DIGITS[((h >> (k * 5)) % 36) as usize] as char);
            }
            s
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Record generators
// ---------------------------------------------------------------------------------------------

/// Generic record type for testing `sort_by_*` with a custom comparator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub key: i64,
    pub id: u64,
    pub payload: [u64; 2],
}

pub fn gen_records(n: usize, dist: Distribution, seed: u64) -> Vec<Record> {
    let ints = gen_ints(n, dist, seed ^ 0x9ec0_1d55);
    ints.into_iter()
        .enumerate()
        .map(|(i, key)| Record {
            key,
            id: i as u64,
            payload: [key as u64, (i as u64).wrapping_mul(31)],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn det_math_matches_libm_closely() {
        for &x in &[1e-300, 1e-9, 0.1, 0.5, 1.0, 1.5, 2.0, 10.0, 12345.678, 1e300] {
            assert!((det_ln(x) - x.ln()).abs() <= 1e-12 * x.ln().abs().max(1.0), "ln {}", x);
        }
        for &x in &[-700.0, -20.0, -1.0, -1e-3, 0.0, 1e-3, 1.0, 5.5, 100.0, 700.0] {
            let (a, b) = (det_exp(x), f64::exp(x));
            assert!((a - b).abs() <= 1e-12 * b, "exp {} {} {}", x, a, b);
        }
    }

    #[test]
    fn every_distribution_has_exact_length_and_is_deterministic() {
        for &d in Distribution::ALL {
            for &n in &[0usize, 1, 2, 3, 7, 16, 33, 129, 1024, 5000] {
                for seed in [42u64, 7, 0xdead_beef] {
                    let a = gen_ints(n, d, seed);
                    assert_eq!(a.len(), n, "{} n={}", d.name(), n);
                    assert_eq!(a, gen_ints(n, d, seed));
                    let f = gen_floats(n, d, seed, false);
                    assert_eq!(f.len(), n);
                    assert!(f.iter().all(|x| x.is_finite()), "{} produced non-finite floats", d.name());
                    let s = gen_strings(n, d, seed);
                    assert_eq!(s.len(), n);
                    assert_eq!(gen_records(n, d, seed).len(), n);
                }
            }
        }
    }

    #[test]
    fn string_order_follows_integer_order() {
        for &d in Distribution::ALL {
            for seed in 0..40u64 {
                let n = 300;
                let ints = gen_ints(n, d, seed ^ 0x5712_165e);
                let strs = gen_strings(n, d, seed);
                for i in 0..n {
                    for j in (i + 1)..n.min(i + 8) {
                        assert_eq!(ints[i].cmp(&ints[j]), strs[i].cmp(&strs[j]), "{} seed {}", d.name(), seed);
                    }
                }
            }
        }
    }

    #[test]
    fn parameters_vary_with_seed() {
        // The v1 generators produced the same `sorted` input for every seed.
        assert_ne!(gen_ints(1000, Distribution::Sorted, 1), gen_ints(1000, Distribution::Sorted, 2));
        assert_ne!(gen_ints(1000, Distribution::Sawtooth, 1), gen_ints(1000, Distribution::Sawtooth, 2));
    }

    #[test]
    fn near_misses_actually_miss() {
        for seed in 0..50u64 {
            let n = 4096;
            // near_dense_perm: n values in a span of n, but not a permutation.
            let mut v = gen_ints(n, Distribution::NearDensePerm, seed);
            v.sort_unstable();
            assert!(v.windows(2).any(|w| w[0] == w[1]), "seed {}", seed);
            // near_block_repeat: not an exact repetition of its first block.
            let b = gen_ints(n, Distribution::NearBlockRepeat, seed);
            assert!((2..=16).all(|r| { let blk = n / r; blk == 0 || n % blk != 0 || b.chunks(blk).any(|c| c != &b[..blk]) }));
        }
    }
}

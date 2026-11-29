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

    /// Returns a uniform f64 in (0, 1).
    #[inline]
    pub fn next_f64_unit(&mut self) -> f64 {
        let bits = (self.next_u64() >> 11) | 1;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

/// 12-distribution suite covering fully random, power-law (Zipf), presorted/partially sorted,
/// real-world DB append patterns, heavy duplicates, and structural patterns.
#[derive(Clone, Copy, Debug)]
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
}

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
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Distribution::UniformRandom => "uniform_random",
            Distribution::ZipfPowerLaw => "zipf_power_law",
            Distribution::Sorted => "sorted",
            Distribution::Reversed => "reversed",
            Distribution::NearlySorted1Pct => "nearly_sorted_1pct",
            Distribution::NearlySorted5Pct => "nearly_sorted_5pct",
            Distribution::AppendTail => "append_tail",
            Distribution::SortedRuns => "sorted_runs",
            Distribution::FewUnique16 => "few_unique_16",
            Distribution::FewUniqueSqrt => "few_unique_sqrt",
            Distribution::OrganPipe => "organ_pipe",
            Distribution::Sawtooth => "sawtooth",
        }
    }
}

pub fn gen_ints(n: usize, dist: Distribution, seed: u64) -> Vec<i64> {
    let mut rng = Rng::new(seed ^ (n as u64).wrapping_mul(0x517cc1b727220a95));
    let mut v = Vec::with_capacity(n);
    match dist {
        Distribution::UniformRandom => {
            for _ in 0..n {
                v.push(rng.next_i64());
            }
        }
        Distribution::ZipfPowerLaw => {
            // Fast power-law approximation: u^(-1.1) scaled to realistic integer keys.
            let max_key = (n.max(16) as f64).min(1_000_000.0);
            for _ in 0..n {
                let u = rng.next_f64_unit();
                let val = (max_key * u.powf(3.0)) as i64;
                v.push(val);
            }
        }
        Distribution::Sorted => {
            for i in 0..n {
                v.push(i as i64 - (n as i64 / 2));
            }
        }
        Distribution::Reversed => {
            for i in 0..n {
                v.push((n - i) as i64 - (n as i64 / 2));
            }
        }
        Distribution::NearlySorted1Pct => {
            for i in 0..n {
                v.push(i as i64);
            }
            if n > 1 {
                let swaps = (n / 100).max(1);
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = (a + 1 + rng.next_usize(16.min(n - 1))) % n;
                    v.swap(a, b);
                }
            }
        }
        Distribution::NearlySorted5Pct => {
            for i in 0..n {
                v.push(i as i64);
            }
            if n > 1 {
                let swaps = (n / 20).max(1);
                for _ in 0..swaps {
                    let a = rng.next_usize(n);
                    let b = rng.next_usize(n);
                    v.swap(a, b);
                }
            }
        }
        Distribution::AppendTail => {
            // 90% sorted prefix + 10% unsorted random tail (database/log append pattern).
            let sorted_len = (n * 9) / 10;
            for i in 0..sorted_len {
                v.push((i as i64) * 2);
            }
            for _ in sorted_len..n {
                v.push(rng.next_usize((n * 2).max(1)) as i64);
            }
        }
        Distribution::SortedRuns => {
            // Concatenation of ~8 independent sorted runs of random values.
            let runs = 8usize.min(n.max(1));
            let run_len = (n / runs).max(1);
            let mut cur = 0i64;
            for i in 0..n {
                if i % run_len == 0 {
                    cur = (rng.next_usize(1000) as i64) - 500;
                } else {
                    cur = cur.wrapping_add((rng.next_usize(16) as i64) + 1);
                }
                v.push(cur);
            }
        }
        Distribution::FewUnique16 => {
            for _ in 0..n {
                v.push((rng.next_usize(16) as i64) - 8);
            }
        }
        Distribution::FewUniqueSqrt => {
            let card = ((n as f64).sqrt() as usize).max(2);
            for _ in 0..n {
                v.push(rng.next_usize(card) as i64);
            }
        }
        Distribution::OrganPipe => {
            let half = n / 2;
            for i in 0..half {
                v.push(i as i64);
            }
            for i in half..n {
                v.push((n - i) as i64);
            }
        }
        Distribution::Sawtooth => {
            let period = (n / 8).max(4);
            for i in 0..n {
                v.push((i % period) as i64);
            }
        }
    }
    v
}

pub fn gen_floats(n: usize, dist: Distribution, seed: u64, include_specials: bool) -> Vec<f64> {
    let ints = gen_ints(n, dist, seed ^ 0xf10a_75eed);
    let mut v: Vec<f64> = ints
        .into_iter()
        .map(|x| (x as f64) * 0.000_123_456_789)
        .collect();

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

/// Generates realistic strings with shared prefixes (URLs / paths / identifiers).
pub fn gen_strings(n: usize, dist: Distribution, seed: u64) -> Vec<String> {
    const PREFIXES: &[&str] = &[
        "https://github.com/hexapode/fastSort/",
        "https://github.com/hexapode/benchcoding/",
        "usr/local/share/fast_sort/item_",
        "com.example.service.worker.",
        "alpha_beta_gamma_delta_",
        "00000000_shared_prefix_",
    ];
    let ints = gen_ints(n, dist, seed ^ 0x5712_165e);
    ints.into_iter()
        .enumerate()
        .map(|(i, x)| {
            let p = PREFIXES[(x.unsigned_abs() as usize) % PREFIXES.len()];
            let suffix = (x as u64).wrapping_add(i as u64 & 0xff);
            format!("{}{:016x}", p, suffix)
        })
        .collect()
}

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

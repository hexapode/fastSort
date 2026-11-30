use crate::distributions::{gen_floats, gen_ints, gen_records, gen_strings, Distribution, Record};
use crate::scorecard::{hash_algo_file, ScoreEntry, Scorecard};
use crate::verify::{dispatch_float, dispatch_generic, dispatch_int, dispatch_str};
use fast_sort::sizes::{B_100K, B_100M, B_10K, B_10M, B_1G, B_1K, B_1M};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct TargetSpec {
    pub name: &'static str,
    pub elem_count: usize,
    pub scratch_bytes: usize,
    pub trials: usize,
    /// Distinct seeded arrays per distribution (100 × 12 dists = 1,200 arrays for `1k`).
    pub samples_per_dist: usize,
}

/// Core 3D matrix (`1k`, `10k`, `100k`, `1m`, `10m` inputs × 4 types = 60 cells).
/// Sample counts per distribution (× 12 distributions):
/// - `1k`:   8,334 × 12 = 100,008 distinct arrays (~100 MB total sorted)
/// - `10k`:    834 × 12 =  10,008 distinct arrays (~100 MB total sorted)
/// - `100k`:    84 × 12 =   1,008 distinct arrays (~100 MB total sorted)
/// - `1m`:      84 × 12 =   1,008 distinct arrays (~1 GB total sorted)
/// - `10m`:     10 × 12 =     120 distinct arrays (~1.2 GB total sorted)
pub const CORE_TARGETS: &[TargetSpec] = &[
    // Int (`i64` = 8 bytes/elem)
    TargetSpec { name: "int_1k_1k", elem_count: 128, scratch_bytes: B_1K, trials: 3, samples_per_dist: 8_334 },
    TargetSpec { name: "int_10k_1k", elem_count: 1_280, scratch_bytes: B_1K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "int_10k_10k", elem_count: 1_280, scratch_bytes: B_10K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "int_100k_1k", elem_count: 12_800, scratch_bytes: B_1K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "int_100k_10k", elem_count: 12_800, scratch_bytes: B_10K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "int_100k_100k", elem_count: 12_800, scratch_bytes: B_100K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "int_1m_1k", elem_count: 131_072, scratch_bytes: B_1K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "int_1m_10k", elem_count: 131_072, scratch_bytes: B_10K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "int_1m_100k", elem_count: 131_072, scratch_bytes: B_100K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "int_1m_1m", elem_count: 131_072, scratch_bytes: B_1M, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "int_10m_1k", elem_count: 1_310_720, scratch_bytes: B_1K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "int_10m_10k", elem_count: 1_310_720, scratch_bytes: B_10K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "int_10m_100k", elem_count: 1_310_720, scratch_bytes: B_100K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "int_10m_1m", elem_count: 1_310_720, scratch_bytes: B_1M, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "int_10m_10m", elem_count: 1_310_720, scratch_bytes: B_10M, trials: 2, samples_per_dist: 10 },
    // Float (`f64` = 8 bytes/elem)
    TargetSpec { name: "float_1k_1k", elem_count: 128, scratch_bytes: B_1K, trials: 3, samples_per_dist: 8_334 },
    TargetSpec { name: "float_10k_1k", elem_count: 1_280, scratch_bytes: B_1K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "float_10k_10k", elem_count: 1_280, scratch_bytes: B_10K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "float_100k_1k", elem_count: 12_800, scratch_bytes: B_1K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "float_100k_10k", elem_count: 12_800, scratch_bytes: B_10K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "float_100k_100k", elem_count: 12_800, scratch_bytes: B_100K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "float_1m_1k", elem_count: 131_072, scratch_bytes: B_1K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "float_1m_10k", elem_count: 131_072, scratch_bytes: B_10K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "float_1m_100k", elem_count: 131_072, scratch_bytes: B_100K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "float_1m_1m", elem_count: 131_072, scratch_bytes: B_1M, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "float_10m_1k", elem_count: 1_310_720, scratch_bytes: B_1K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "float_10m_10k", elem_count: 1_310_720, scratch_bytes: B_10K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "float_10m_100k", elem_count: 1_310_720, scratch_bytes: B_100K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "float_10m_1m", elem_count: 1_310_720, scratch_bytes: B_1M, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "float_10m_10m", elem_count: 1_310_720, scratch_bytes: B_10M, trials: 2, samples_per_dist: 10 },
    // String (`&str` ~64 bytes/elem)
    TargetSpec { name: "str_1k_1k", elem_count: 16, scratch_bytes: B_1K, trials: 3, samples_per_dist: 8_334 },
    TargetSpec { name: "str_10k_1k", elem_count: 160, scratch_bytes: B_1K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "str_10k_10k", elem_count: 160, scratch_bytes: B_10K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "str_100k_1k", elem_count: 1_600, scratch_bytes: B_1K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "str_100k_10k", elem_count: 1_600, scratch_bytes: B_10K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "str_100k_100k", elem_count: 1_600, scratch_bytes: B_100K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "str_1m_1k", elem_count: 16_384, scratch_bytes: B_1K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "str_1m_10k", elem_count: 16_384, scratch_bytes: B_10K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "str_1m_100k", elem_count: 16_384, scratch_bytes: B_100K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "str_1m_1m", elem_count: 16_384, scratch_bytes: B_1M, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "str_10m_1k", elem_count: 163_840, scratch_bytes: B_1K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "str_10m_10k", elem_count: 163_840, scratch_bytes: B_10K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "str_10m_100k", elem_count: 163_840, scratch_bytes: B_100K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "str_10m_1m", elem_count: 163_840, scratch_bytes: B_1M, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "str_10m_10m", elem_count: 163_840, scratch_bytes: B_10M, trials: 2, samples_per_dist: 10 },
    // Generic (`Record` = 32 bytes/elem)
    TargetSpec { name: "by_1k_1k", elem_count: 32, scratch_bytes: B_1K, trials: 3, samples_per_dist: 8_334 },
    TargetSpec { name: "by_10k_1k", elem_count: 320, scratch_bytes: B_1K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "by_10k_10k", elem_count: 320, scratch_bytes: B_10K, trials: 3, samples_per_dist: 834 },
    TargetSpec { name: "by_100k_1k", elem_count: 3_200, scratch_bytes: B_1K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "by_100k_10k", elem_count: 3_200, scratch_bytes: B_10K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "by_100k_100k", elem_count: 3_200, scratch_bytes: B_100K, trials: 3, samples_per_dist: 84 },
    TargetSpec { name: "by_1m_1k", elem_count: 32_768, scratch_bytes: B_1K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "by_1m_10k", elem_count: 32_768, scratch_bytes: B_10K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "by_1m_100k", elem_count: 32_768, scratch_bytes: B_100K, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "by_1m_1m", elem_count: 32_768, scratch_bytes: B_1M, trials: 2, samples_per_dist: 84 },
    TargetSpec { name: "by_10m_1k", elem_count: 327_680, scratch_bytes: B_1K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "by_10m_10k", elem_count: 327_680, scratch_bytes: B_10K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "by_10m_100k", elem_count: 327_680, scratch_bytes: B_100K, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "by_10m_1m", elem_count: 327_680, scratch_bytes: B_1M, trials: 2, samples_per_dist: 10 },
    TargetSpec { name: "by_10m_10m", elem_count: 327_680, scratch_bytes: B_10M, trials: 2, samples_per_dist: 10 },
];

pub const TARGETS_100M: &[TargetSpec] = &[
    TargetSpec { name: "int_100m_1k", elem_count: 13_107_200, scratch_bytes: B_1K, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "int_100m_1m", elem_count: 13_107_200, scratch_bytes: B_1M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "int_100m_10m", elem_count: 13_107_200, scratch_bytes: B_10M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "int_100m_100m", elem_count: 13_107_200, scratch_bytes: B_100M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "float_100m_1k", elem_count: 13_107_200, scratch_bytes: B_1K, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "float_100m_1m", elem_count: 13_107_200, scratch_bytes: B_1M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "float_100m_10m", elem_count: 13_107_200, scratch_bytes: B_10M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "float_100m_100m", elem_count: 13_107_200, scratch_bytes: B_100M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "str_100m_1k", elem_count: 1_638_400, scratch_bytes: B_1K, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "str_100m_1m", elem_count: 1_638_400, scratch_bytes: B_1M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "str_100m_10m", elem_count: 1_638_400, scratch_bytes: B_10M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "str_100m_100m", elem_count: 1_638_400, scratch_bytes: B_100M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "by_100m_1k", elem_count: 3_276_800, scratch_bytes: B_1K, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "by_100m_1m", elem_count: 3_276_800, scratch_bytes: B_1M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "by_100m_10m", elem_count: 3_276_800, scratch_bytes: B_10M, trials: 2, samples_per_dist: 1 },
    TargetSpec { name: "by_100m_100m", elem_count: 3_276_800, scratch_bytes: B_100M, trials: 2, samples_per_dist: 1 },
];

pub const TARGETS_1G: &[TargetSpec] = &[
    TargetSpec { name: "int_1g_1k", elem_count: 134_217_728, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_1g_1m", elem_count: 134_217_728, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_1g_10m", elem_count: 134_217_728, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_1g_100m", elem_count: 134_217_728, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_1g_1g", elem_count: 134_217_728, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_1g_1k", elem_count: 134_217_728, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_1g_1m", elem_count: 134_217_728, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_1g_10m", elem_count: 134_217_728, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_1g_100m", elem_count: 134_217_728, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_1g_1g", elem_count: 134_217_728, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_1g_1k", elem_count: 16_777_216, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_1g_1m", elem_count: 16_777_216, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_1g_10m", elem_count: 16_777_216, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_1g_100m", elem_count: 16_777_216, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_1g_1g", elem_count: 16_777_216, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_1g_1k", elem_count: 33_554_432, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_1g_1m", elem_count: 33_554_432, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_1g_10m", elem_count: 33_554_432, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_1g_100m", elem_count: 33_554_432, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_1g_1g", elem_count: 33_554_432, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
];

/// 1-10 GB input tier (enabled via `--include-10g`; uses 2 GB representative sample to fit 16 GB CI runners).
pub const TARGETS_10G: &[TargetSpec] = &[
    TargetSpec { name: "int_10g_1k", elem_count: 268_435_456, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_10g_1m", elem_count: 268_435_456, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_10g_10m", elem_count: 268_435_456, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_10g_100m", elem_count: 268_435_456, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_10g_1g", elem_count: 268_435_456, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_10g_10g", elem_count: 268_435_456, scratch_bytes: 2 * B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_10g_1k", elem_count: 268_435_456, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_10g_1m", elem_count: 268_435_456, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_10g_10m", elem_count: 268_435_456, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_10g_100m", elem_count: 268_435_456, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_10g_1g", elem_count: 268_435_456, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_10g_10g", elem_count: 268_435_456, scratch_bytes: 2 * B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_10g_1k", elem_count: 33_554_432, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_10g_1m", elem_count: 33_554_432, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_10g_10m", elem_count: 33_554_432, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_10g_100m", elem_count: 33_554_432, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_10g_1g", elem_count: 33_554_432, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_10g_10g", elem_count: 33_554_432, scratch_bytes: 2 * B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_10g_1k", elem_count: 67_108_864, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_10g_1m", elem_count: 67_108_864, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_10g_10m", elem_count: 67_108_864, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_10g_100m", elem_count: 67_108_864, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_10g_1g", elem_count: 67_108_864, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_10g_10g", elem_count: 67_108_864, scratch_bytes: 2 * B_1G, trials: 1, samples_per_dist: 1 },
];

/// 10-100 GB input tier (max 10 GB RAM budget, enabled via `--include-100g`; uses 16 GB sample).
pub const TARGETS_100G: &[TargetSpec] = &[
    TargetSpec { name: "int_100g_1k", elem_count: 2_147_483_648, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_100g_1m", elem_count: 2_147_483_648, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_100g_10m", elem_count: 2_147_483_648, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_100g_100m", elem_count: 2_147_483_648, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_100g_1g", elem_count: 2_147_483_648, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "int_100g_10g", elem_count: 2_147_483_648, scratch_bytes: 10 * B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_100g_1k", elem_count: 2_147_483_648, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_100g_1m", elem_count: 2_147_483_648, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_100g_10m", elem_count: 2_147_483_648, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_100g_100m", elem_count: 2_147_483_648, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_100g_1g", elem_count: 2_147_483_648, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "float_100g_10g", elem_count: 2_147_483_648, scratch_bytes: 10 * B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_100g_1k", elem_count: 268_435_456, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_100g_1m", elem_count: 268_435_456, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_100g_10m", elem_count: 268_435_456, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_100g_100m", elem_count: 268_435_456, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_100g_1g", elem_count: 268_435_456, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "str_100g_10g", elem_count: 268_435_456, scratch_bytes: 10 * B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_100g_1k", elem_count: 536_870_912, scratch_bytes: B_1K, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_100g_1m", elem_count: 536_870_912, scratch_bytes: B_1M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_100g_10m", elem_count: 536_870_912, scratch_bytes: B_10M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_100g_100m", elem_count: 536_870_912, scratch_bytes: B_100M, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_100g_1g", elem_count: 536_870_912, scratch_bytes: B_1G, trials: 1, samples_per_dist: 1 },
    TargetSpec { name: "by_100g_10g", elem_count: 536_870_912, scratch_bytes: 10 * B_1G, trials: 1, samples_per_dist: 1 },
];

pub fn find_target(name: &str) -> Option<TargetSpec> {
    CORE_TARGETS
        .iter()
        .chain(TARGETS_100M.iter())
        .chain(TARGETS_1G.iter())
        .chain(TARGETS_10G.iter())
        .chain(TARGETS_100G.iter())
        .copied()
        .find(|t| t.name == name)
}

pub struct BenchOptions<'a> {
    pub repo_root: &'a Path,
    pub seed: u64,
    pub include_100m: bool,
    pub include_1g: bool,
    pub include_10g: bool,
    pub include_100g: bool,
    pub filter: Option<&'a str>,
    pub baseline: Option<&'a Scorecard>,
}

/// Runs interleaved native A/B benchmarks with **smart incremental skipping**:
/// any target whose isolated `algos/<target>.rs` content hash matches `baseline` is skipped
/// in 0ms and its baseline score is carried forward.
pub fn run_native_bench(opts: BenchOptions<'_>) -> Result<Scorecard, String> {
    let mut entries = BTreeMap::new();
    let targets: Vec<TargetSpec> = CORE_TARGETS
        .iter()
        .chain(if opts.include_100m { TARGETS_100M.iter() } else { [].iter() })
        .chain(if opts.include_1g { TARGETS_1G.iter() } else { [].iter() })
        .chain(if opts.include_10g { TARGETS_10G.iter() } else { [].iter() })
        .chain(if opts.include_100g { TARGETS_100G.iter() } else { [].iter() })
        .copied()
        .filter(|t| opts.filter.map_or(true, |f| t.name.contains(f)))
        .collect();

    println!("| Target `(type_input_mem)` | Ratio vs std | Mode |");
    println!("| :--- | ---: | :--- |");

    let mut ran = 0usize;
    let mut cached = 0usize;

    for spec in targets {
        let cur_hash = hash_algo_file(opts.repo_root, spec.name)?;

        if let Some(base) = opts.baseline {
            if let Some(base_entry) = base.entries.get(spec.name) {
                if base_entry.hash == cur_hash {
                    println!("| `{}` | {:.4}x | CACHED (unchanged) |", spec.name, base_entry.score);
                    entries.insert(spec.name.to_string(), base_entry.clone());
                    cached += 1;
                    continue;
                }
            }
        }

        let mut log_sum = 0.0f64;
        let mut total_cand_ms = 0.0f64;
        let mut total_std_ms = 0.0f64;
        let mut count = 0usize;
        for &dist in Distribution::ALL {
            for s in 0..spec.samples_per_dist.min(16) {
                let sample_seed = opts.seed.wrapping_add((s as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                let (ratio, c_ms, s_ms) = bench_target_dist(spec, dist, sample_seed);
                log_sum += ratio.ln();
                total_cand_ms += c_ms;
                total_std_ms += s_ms;
                count += 1;
            }
        }
        let geo_mean = (log_sum / count as f64).exp();
        let avg_cand_ms = total_cand_ms / count as f64;
        let avg_std_ms = total_std_ms / count as f64;
        println!(
            "| `{}` | {:.4}x ({:.2}ms vs {:.2}ms) | EVALUATED |",
            spec.name, geo_mean, avg_cand_ms, avg_std_ms
        );
        entries.insert(
            spec.name.to_string(),
            ScoreEntry {
                score: geo_mean,
                hash: cur_hash,
                cand_ms: Some(avg_cand_ms),
                std_ms: Some(avg_std_ms),
            },
        );
        ran += 1;
    }

    println!("\nSummary: {} evaluated, {} skipped (unchanged hash).", ran, cached);

    Ok(Scorecard {
        mode: "native_interleaved_min".to_string(),
        seed: opts.seed,
        entries,
    })
}

fn bench_target_dist(spec: TargetSpec, dist: Distribution, seed: u64) -> (f64, f64, f64) {
    let mut scratch = vec![0u8; spec.scratch_bytes];
    let mut best_cand_ns = u128::MAX;
    let mut best_std_ns = u128::MAX;

    if spec.name.starts_with("int_") {
        let base = gen_ints(spec.elem_count, dist, seed);
        let mut buf_a = base.clone();
        let mut buf_b = base.clone();
        for t in 0..spec.trials {
            if (t % 2) == 0 {
                buf_a.copy_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| dispatch_int(spec.name, black_box(&mut buf_a), &mut scratch)));
                buf_b.copy_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| black_box(&mut buf_b).sort_unstable()));
            } else {
                buf_b.copy_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| black_box(&mut buf_b).sort_unstable()));
                buf_a.copy_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| dispatch_int(spec.name, black_box(&mut buf_a), &mut scratch)));
            }
        }
    } else if spec.name.starts_with("float_") {
        let base = gen_floats(spec.elem_count, dist, seed, false);
        let mut buf_a = base.clone();
        let mut buf_b = base.clone();
        for t in 0..spec.trials {
            if (t % 2) == 0 {
                buf_a.copy_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| dispatch_float(spec.name, black_box(&mut buf_a), &mut scratch)));
                buf_b.copy_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| black_box(&mut buf_b).sort_unstable_by(|a, b| a.total_cmp(b))));
            } else {
                buf_b.copy_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| black_box(&mut buf_b).sort_unstable_by(|a, b| a.total_cmp(b))));
                buf_a.copy_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| dispatch_float(spec.name, black_box(&mut buf_a), &mut scratch)));
            }
        }
    } else if spec.name.starts_with("str_") {
        let backing = gen_strings(spec.elem_count, dist, seed);
        let base: Vec<&str> = backing.iter().map(|s| s.as_str()).collect();
        let mut buf_a = base.clone();
        let mut buf_b = base.clone();
        for t in 0..spec.trials {
            if (t % 2) == 0 {
                buf_a.copy_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| dispatch_str(spec.name, black_box(&mut buf_a), &mut scratch)));
                buf_b.copy_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| black_box(&mut buf_b).sort_unstable()));
            } else {
                buf_b.copy_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| black_box(&mut buf_b).sort_unstable()));
                buf_a.copy_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| dispatch_str(spec.name, black_box(&mut buf_a), &mut scratch)));
            }
        }
    } else if spec.name.starts_with("by_") {
        let base = gen_records(spec.elem_count, dist, seed);
        let mut buf_a = base.clone();
        let mut buf_b = base.clone();
        for t in 0..spec.trials {
            if (t % 2) == 0 {
                buf_a.clone_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| run_generic(spec.name, black_box(&mut buf_a), &mut scratch)));
                buf_b.clone_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| {
                    black_box(&mut buf_b).sort_unstable_by(|a, b| a.key.cmp(&b.key).then_with(|| a.id.cmp(&b.id)))
                }));
            } else {
                buf_b.clone_from_slice(&base);
                best_std_ns = best_std_ns.min(time_ns(|| {
                    black_box(&mut buf_b).sort_unstable_by(|a, b| a.key.cmp(&b.key).then_with(|| a.id.cmp(&b.id)))
                }));
                buf_a.clone_from_slice(&base);
                best_cand_ns = best_cand_ns.min(time_ns(|| run_generic(spec.name, black_box(&mut buf_a), &mut scratch)));
            }
        }
    }

    let cand_ms = (best_cand_ns.max(1) as f64) / 1_000_000.0;
    let std_ms = (best_std_ns.max(1) as f64) / 1_000_000.0;
    (cand_ms / std_ms, cand_ms, std_ms)
}

pub fn run_exec_single(target_name: &str, seed: u64, std_mode: bool) -> Result<(), String> {
    let spec = find_target(target_name)
        .ok_or_else(|| format!("Unknown target `{}`", target_name))?;
    let mut scratch = vec![0u8; spec.scratch_bytes];

    for &dist in Distribution::ALL {
        for s in 0..spec.samples_per_dist {
            let sample_seed = seed.wrapping_add((s as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            if spec.name.starts_with("int_") {
                let mut data = gen_ints(spec.elem_count, dist, sample_seed);
                if std_mode {
                    std_sort_int_ref(black_box(&mut data));
                } else {
                    dispatch_int(spec.name, black_box(&mut data), &mut scratch);
                }
            } else if spec.name.starts_with("float_") {
                let mut data = gen_floats(spec.elem_count, dist, sample_seed, false);
                if std_mode {
                    std_sort_float_ref(black_box(&mut data));
                } else {
                    dispatch_float(spec.name, black_box(&mut data), &mut scratch);
                }
            } else if spec.name.starts_with("str_") {
                let backing = gen_strings(spec.elem_count, dist, sample_seed);
                let mut data: Vec<&str> = backing.iter().map(|x| x.as_str()).collect();
                if std_mode {
                    std_sort_str_ref(black_box(&mut data));
                } else {
                    dispatch_str(spec.name, black_box(&mut data), &mut scratch);
                }
            } else if spec.name.starts_with("by_") {
                let mut data = gen_records(spec.elem_count, dist, sample_seed);
                if std_mode {
                    std_sort_generic_ref(black_box(&mut data));
                } else {
                    run_generic(spec.name, black_box(&mut data), &mut scratch);
                }
            }
        }
    }
    Ok(())
}

#[inline(never)]
fn std_sort_int_ref(data: &mut [i64]) {
    data.sort_unstable();
}

#[inline(never)]
fn std_sort_float_ref(data: &mut [f64]) {
    data.sort_unstable_by(|a, b| a.total_cmp(b));
}

#[inline(never)]
fn std_sort_str_ref(data: &mut [&str]) {
    data.sort_unstable();
}

#[inline(never)]
fn std_sort_generic_ref(data: &mut [Record]) {
    data.sort_unstable_by(|a, b| a.key.cmp(&b.key).then_with(|| a.id.cmp(&b.id)));
}

#[inline]
fn time_ns<F: FnOnce()>(f: F) -> u128 {
    let start = Instant::now();
    f();
    start.elapsed().as_nanos()
}

fn run_generic(name: &str, data: &mut [Record], scratch: &mut [u8]) {
    let mut cmp = |a: &Record, b: &Record| a.key.cmp(&b.key).then_with(|| a.id.cmp(&b.id));
    dispatch_generic(name, data, scratch, &mut cmp);
}

#![no_std]
#![forbid(unsafe_code)]

//! `fast_sort` — A benchcoded, zero-dependency, memory-budget-aware sorting library.
//!
//! Organized as a strictly isolated 3D matrix of `(DataType, InputSize, MemBudget)` triplets:
//! - Data types: `int` (`i64`), `float` (`f64`, `total_cmp`), `str` (`&str`), `by` (generic `T` + comparator)
//! - Input sizes: `1k`, `10k`, `100k`, `1m`, `10m`, `100m`, `1g`, `10g` (1-10 GB), `100g` (10-100 GB)
//! - Memory budgets (capped at `10g`): `1k`, `10k`, `100k`, `1m`, `10m`, `100m`, `1g`, `10g`
//!
//! Every single one of the 144 triplets lives in its own isolated file under `src/algos/` with
//! zero shared code, enabling incremental evaluation of only the modified function(s).

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

pub mod algos;
pub use algos::*;

#[cfg(feature = "std")]
pub mod external;
#[cfg(feature = "std")]
pub use external::{
    sort_external_by, sort_external_float, sort_external_int, sort_external_string, ExternalCodec,
};

use core::cmp::Ordering;

#[cfg(feature = "alloc")]
use alloc::string::String;

/// Canonical byte sizes for input-size and memory-budget axes.
pub mod sizes {
    pub const B_1K: usize = 1024;
    pub const B_10K: usize = 10 * 1024;
    pub const B_100K: usize = 100 * 1024;
    pub const B_1M: usize = 1024 * 1024;
    pub const B_10M: usize = 10 * 1024 * 1024;
    pub const B_100M: usize = 100 * 1024 * 1024;
    pub const B_1G: usize = 1024 * 1024 * 1024;
    pub const B_10G: u64 = 10 * 1024 * 1024 * 1024;
    pub const B_100G: u64 = 100 * 1024 * 1024 * 1024;
}

use sizes::{B_100K, B_100M, B_10G, B_10K, B_10M, B_1G, B_1K, B_1M};

macro_rules! dispatch_matrix {
    ($in_b:expr, $mem_b:expr, $prefix:ident, ($($args:expr),+)) => {{
        let in_b = $in_b as u64;
        let mem_b = $mem_b as u64;
        if in_b <= (2 * B_1K) as u64 {
            paste_call!($prefix, 1k, 1k, ($($args),+));
        } else if in_b <= (20 * B_1K) as u64 {
            if mem_b >= B_10K as u64 { paste_call!($prefix, 10k, 10k, ($($args),+)); }
            else { paste_call!($prefix, 10k, 1k, ($($args),+)); }
        } else if in_b <= (200 * B_1K) as u64 {
            if mem_b >= B_100K as u64 { paste_call!($prefix, 100k, 100k, ($($args),+)); }
            else if mem_b >= B_10K as u64 { paste_call!($prefix, 100k, 10k, ($($args),+)); }
            else { paste_call!($prefix, 100k, 1k, ($($args),+)); }
        } else if in_b <= (2 * B_1M) as u64 {
            if mem_b >= B_1M as u64 { paste_call!($prefix, 1m, 1m, ($($args),+)); }
            else if mem_b >= B_100K as u64 { paste_call!($prefix, 1m, 100k, ($($args),+)); }
            else if mem_b >= B_10K as u64 { paste_call!($prefix, 1m, 10k, ($($args),+)); }
            else { paste_call!($prefix, 1m, 1k, ($($args),+)); }
        } else if in_b <= (20 * B_1M) as u64 {
            if mem_b >= B_10M as u64 { paste_call!($prefix, 10m, 10m, ($($args),+)); }
            else if mem_b >= B_1M as u64 { paste_call!($prefix, 10m, 1m, ($($args),+)); }
            else if mem_b >= B_100K as u64 { paste_call!($prefix, 10m, 100k, ($($args),+)); }
            else if mem_b >= B_10K as u64 { paste_call!($prefix, 10m, 10k, ($($args),+)); }
            else { paste_call!($prefix, 10m, 1k, ($($args),+)); }
        } else if in_b <= (200 * B_1M) as u64 {
            if mem_b >= B_100M as u64 { paste_call!($prefix, 100m, 100m, ($($args),+)); }
            else if mem_b >= B_10M as u64 { paste_call!($prefix, 100m, 10m, ($($args),+)); }
            else if mem_b >= B_1M as u64 { paste_call!($prefix, 100m, 1m, ($($args),+)); }
            else { paste_call!($prefix, 100m, 1k, ($($args),+)); }
        } else if in_b <= (2 * B_1G) as u64 {
            if mem_b >= B_1G as u64 { paste_call!($prefix, 1g, 1g, ($($args),+)); }
            else if mem_b >= B_100M as u64 { paste_call!($prefix, 1g, 100m, ($($args),+)); }
            else if mem_b >= B_10M as u64 { paste_call!($prefix, 1g, 10m, ($($args),+)); }
            else if mem_b >= B_1M as u64 { paste_call!($prefix, 1g, 1m, ($($args),+)); }
            else { paste_call!($prefix, 1g, 1k, ($($args),+)); }
        } else if in_b <= B_10G {
            if mem_b >= B_10G { paste_call!($prefix, 10g, 10g, ($($args),+)); }
            else if mem_b >= B_1G as u64 { paste_call!($prefix, 10g, 1g, ($($args),+)); }
            else if mem_b >= B_100M as u64 { paste_call!($prefix, 10g, 100m, ($($args),+)); }
            else if mem_b >= B_10M as u64 { paste_call!($prefix, 10g, 10m, ($($args),+)); }
            else if mem_b >= B_1M as u64 { paste_call!($prefix, 10g, 1m, ($($args),+)); }
            else { paste_call!($prefix, 10g, 1k, ($($args),+)); }
        } else {
            if mem_b >= B_10G { paste_call!($prefix, 100g, 10g, ($($args),+)); }
            else if mem_b >= B_1G as u64 { paste_call!($prefix, 100g, 1g, ($($args),+)); }
            else if mem_b >= B_100M as u64 { paste_call!($prefix, 100g, 100m, ($($args),+)); }
            else if mem_b >= B_10M as u64 { paste_call!($prefix, 100g, 10m, ($($args),+)); }
            else if mem_b >= B_1M as u64 { paste_call!($prefix, 100g, 1m, ($($args),+)); }
            else { paste_call!($prefix, 100g, 1k, ($($args),+)); }
        }
    }};
}

macro_rules! paste_call {
    (int, 1k, 1k, ($d:expr, $s:expr)) => { sort_int_1k_1k($d, $s) };
    (int, 10k, 1k, ($d:expr, $s:expr)) => { sort_int_10k_1k($d, $s) };
    (int, 10k, 10k, ($d:expr, $s:expr)) => { sort_int_10k_10k($d, $s) };
    (int, 100k, 1k, ($d:expr, $s:expr)) => { sort_int_100k_1k($d, $s) };
    (int, 100k, 10k, ($d:expr, $s:expr)) => { sort_int_100k_10k($d, $s) };
    (int, 100k, 100k, ($d:expr, $s:expr)) => { sort_int_100k_100k($d, $s) };
    (int, 1m, 1k, ($d:expr, $s:expr)) => { sort_int_1m_1k($d, $s) };
    (int, 1m, 10k, ($d:expr, $s:expr)) => { sort_int_1m_10k($d, $s) };
    (int, 1m, 100k, ($d:expr, $s:expr)) => { sort_int_1m_100k($d, $s) };
    (int, 1m, 1m, ($d:expr, $s:expr)) => { sort_int_1m_1m($d, $s) };
    (int, 10m, 1k, ($d:expr, $s:expr)) => { sort_int_10m_1k($d, $s) };
    (int, 10m, 10k, ($d:expr, $s:expr)) => { sort_int_10m_10k($d, $s) };
    (int, 10m, 100k, ($d:expr, $s:expr)) => { sort_int_10m_100k($d, $s) };
    (int, 10m, 1m, ($d:expr, $s:expr)) => { sort_int_10m_1m($d, $s) };
    (int, 10m, 10m, ($d:expr, $s:expr)) => { sort_int_10m_10m($d, $s) };
    (int, 100m, 1k, ($d:expr, $s:expr)) => { sort_int_100m_1k($d, $s) };
    (int, 100m, 1m, ($d:expr, $s:expr)) => { sort_int_100m_1m($d, $s) };
    (int, 100m, 10m, ($d:expr, $s:expr)) => { sort_int_100m_10m($d, $s) };
    (int, 100m, 100m, ($d:expr, $s:expr)) => { sort_int_100m_100m($d, $s) };
    (int, 1g, 1k, ($d:expr, $s:expr)) => { sort_int_1g_1k($d, $s) };
    (int, 1g, 1m, ($d:expr, $s:expr)) => { sort_int_1g_1m($d, $s) };
    (int, 1g, 10m, ($d:expr, $s:expr)) => { sort_int_1g_10m($d, $s) };
    (int, 1g, 100m, ($d:expr, $s:expr)) => { sort_int_1g_100m($d, $s) };
    (int, 1g, 1g, ($d:expr, $s:expr)) => { sort_int_1g_1g($d, $s) };
    (int, 10g, 1k, ($d:expr, $s:expr)) => { sort_int_10g_1k($d, $s) };
    (int, 10g, 1m, ($d:expr, $s:expr)) => { sort_int_10g_1m($d, $s) };
    (int, 10g, 10m, ($d:expr, $s:expr)) => { sort_int_10g_10m($d, $s) };
    (int, 10g, 100m, ($d:expr, $s:expr)) => { sort_int_10g_100m($d, $s) };
    (int, 10g, 1g, ($d:expr, $s:expr)) => { sort_int_10g_1g($d, $s) };
    (int, 10g, 10g, ($d:expr, $s:expr)) => { sort_int_10g_10g($d, $s) };
    (int, 100g, 1k, ($d:expr, $s:expr)) => { sort_int_100g_1k($d, $s) };
    (int, 100g, 1m, ($d:expr, $s:expr)) => { sort_int_100g_1m($d, $s) };
    (int, 100g, 10m, ($d:expr, $s:expr)) => { sort_int_100g_10m($d, $s) };
    (int, 100g, 100m, ($d:expr, $s:expr)) => { sort_int_100g_100m($d, $s) };
    (int, 100g, 1g, ($d:expr, $s:expr)) => { sort_int_100g_1g($d, $s) };
    (int, 100g, 10g, ($d:expr, $s:expr)) => { sort_int_100g_10g($d, $s) };

    (float, 1k, 1k, ($d:expr, $s:expr)) => { sort_float_1k_1k($d, $s) };
    (float, 10k, 1k, ($d:expr, $s:expr)) => { sort_float_10k_1k($d, $s) };
    (float, 10k, 10k, ($d:expr, $s:expr)) => { sort_float_10k_10k($d, $s) };
    (float, 100k, 1k, ($d:expr, $s:expr)) => { sort_float_100k_1k($d, $s) };
    (float, 100k, 10k, ($d:expr, $s:expr)) => { sort_float_100k_10k($d, $s) };
    (float, 100k, 100k, ($d:expr, $s:expr)) => { sort_float_100k_100k($d, $s) };
    (float, 1m, 1k, ($d:expr, $s:expr)) => { sort_float_1m_1k($d, $s) };
    (float, 1m, 10k, ($d:expr, $s:expr)) => { sort_float_1m_10k($d, $s) };
    (float, 1m, 100k, ($d:expr, $s:expr)) => { sort_float_1m_100k($d, $s) };
    (float, 1m, 1m, ($d:expr, $s:expr)) => { sort_float_1m_1m($d, $s) };
    (float, 10m, 1k, ($d:expr, $s:expr)) => { sort_float_10m_1k($d, $s) };
    (float, 10m, 10k, ($d:expr, $s:expr)) => { sort_float_10m_10k($d, $s) };
    (float, 10m, 100k, ($d:expr, $s:expr)) => { sort_float_10m_100k($d, $s) };
    (float, 10m, 1m, ($d:expr, $s:expr)) => { sort_float_10m_1m($d, $s) };
    (float, 10m, 10m, ($d:expr, $s:expr)) => { sort_float_10m_10m($d, $s) };
    (float, 100m, 1k, ($d:expr, $s:expr)) => { sort_float_100m_1k($d, $s) };
    (float, 100m, 1m, ($d:expr, $s:expr)) => { sort_float_100m_1m($d, $s) };
    (float, 100m, 10m, ($d:expr, $s:expr)) => { sort_float_100m_10m($d, $s) };
    (float, 100m, 100m, ($d:expr, $s:expr)) => { sort_float_100m_100m($d, $s) };
    (float, 1g, 1k, ($d:expr, $s:expr)) => { sort_float_1g_1k($d, $s) };
    (float, 1g, 1m, ($d:expr, $s:expr)) => { sort_float_1g_1m($d, $s) };
    (float, 1g, 10m, ($d:expr, $s:expr)) => { sort_float_1g_10m($d, $s) };
    (float, 1g, 100m, ($d:expr, $s:expr)) => { sort_float_1g_100m($d, $s) };
    (float, 1g, 1g, ($d:expr, $s:expr)) => { sort_float_1g_1g($d, $s) };
    (float, 10g, 1k, ($d:expr, $s:expr)) => { sort_float_10g_1k($d, $s) };
    (float, 10g, 1m, ($d:expr, $s:expr)) => { sort_float_10g_1m($d, $s) };
    (float, 10g, 10m, ($d:expr, $s:expr)) => { sort_float_10g_10m($d, $s) };
    (float, 10g, 100m, ($d:expr, $s:expr)) => { sort_float_10g_100m($d, $s) };
    (float, 10g, 1g, ($d:expr, $s:expr)) => { sort_float_10g_1g($d, $s) };
    (float, 10g, 10g, ($d:expr, $s:expr)) => { sort_float_10g_10g($d, $s) };
    (float, 100g, 1k, ($d:expr, $s:expr)) => { sort_float_100g_1k($d, $s) };
    (float, 100g, 1m, ($d:expr, $s:expr)) => { sort_float_100g_1m($d, $s) };
    (float, 100g, 10m, ($d:expr, $s:expr)) => { sort_float_100g_10m($d, $s) };
    (float, 100g, 100m, ($d:expr, $s:expr)) => { sort_float_100g_100m($d, $s) };
    (float, 100g, 1g, ($d:expr, $s:expr)) => { sort_float_100g_1g($d, $s) };
    (float, 100g, 10g, ($d:expr, $s:expr)) => { sort_float_100g_10g($d, $s) };

    (str, 1k, 1k, ($d:expr, $s:expr)) => { sort_str_1k_1k($d, $s) };
    (str, 10k, 1k, ($d:expr, $s:expr)) => { sort_str_10k_1k($d, $s) };
    (str, 10k, 10k, ($d:expr, $s:expr)) => { sort_str_10k_10k($d, $s) };
    (str, 100k, 1k, ($d:expr, $s:expr)) => { sort_str_100k_1k($d, $s) };
    (str, 100k, 10k, ($d:expr, $s:expr)) => { sort_str_100k_10k($d, $s) };
    (str, 100k, 100k, ($d:expr, $s:expr)) => { sort_str_100k_100k($d, $s) };
    (str, 1m, 1k, ($d:expr, $s:expr)) => { sort_str_1m_1k($d, $s) };
    (str, 1m, 10k, ($d:expr, $s:expr)) => { sort_str_1m_10k($d, $s) };
    (str, 1m, 100k, ($d:expr, $s:expr)) => { sort_str_1m_100k($d, $s) };
    (str, 1m, 1m, ($d:expr, $s:expr)) => { sort_str_1m_1m($d, $s) };
    (str, 10m, 1k, ($d:expr, $s:expr)) => { sort_str_10m_1k($d, $s) };
    (str, 10m, 10k, ($d:expr, $s:expr)) => { sort_str_10m_10k($d, $s) };
    (str, 10m, 100k, ($d:expr, $s:expr)) => { sort_str_10m_100k($d, $s) };
    (str, 10m, 1m, ($d:expr, $s:expr)) => { sort_str_10m_1m($d, $s) };
    (str, 10m, 10m, ($d:expr, $s:expr)) => { sort_str_10m_10m($d, $s) };
    (str, 100m, 1k, ($d:expr, $s:expr)) => { sort_str_100m_1k($d, $s) };
    (str, 100m, 1m, ($d:expr, $s:expr)) => { sort_str_100m_1m($d, $s) };
    (str, 100m, 10m, ($d:expr, $s:expr)) => { sort_str_100m_10m($d, $s) };
    (str, 100m, 100m, ($d:expr, $s:expr)) => { sort_str_100m_100m($d, $s) };
    (str, 1g, 1k, ($d:expr, $s:expr)) => { sort_str_1g_1k($d, $s) };
    (str, 1g, 1m, ($d:expr, $s:expr)) => { sort_str_1g_1m($d, $s) };
    (str, 1g, 10m, ($d:expr, $s:expr)) => { sort_str_1g_10m($d, $s) };
    (str, 1g, 100m, ($d:expr, $s:expr)) => { sort_str_1g_100m($d, $s) };
    (str, 1g, 1g, ($d:expr, $s:expr)) => { sort_str_1g_1g($d, $s) };
    (str, 10g, 1k, ($d:expr, $s:expr)) => { sort_str_10g_1k($d, $s) };
    (str, 10g, 1m, ($d:expr, $s:expr)) => { sort_str_10g_1m($d, $s) };
    (str, 10g, 10m, ($d:expr, $s:expr)) => { sort_str_10g_10m($d, $s) };
    (str, 10g, 100m, ($d:expr, $s:expr)) => { sort_str_10g_100m($d, $s) };
    (str, 10g, 1g, ($d:expr, $s:expr)) => { sort_str_10g_1g($d, $s) };
    (str, 10g, 10g, ($d:expr, $s:expr)) => { sort_str_10g_10g($d, $s) };
    (str, 100g, 1k, ($d:expr, $s:expr)) => { sort_str_100g_1k($d, $s) };
    (str, 100g, 1m, ($d:expr, $s:expr)) => { sort_str_100g_1m($d, $s) };
    (str, 100g, 10m, ($d:expr, $s:expr)) => { sort_str_100g_10m($d, $s) };
    (str, 100g, 100m, ($d:expr, $s:expr)) => { sort_str_100g_100m($d, $s) };
    (str, 100g, 1g, ($d:expr, $s:expr)) => { sort_str_100g_1g($d, $s) };
    (str, 100g, 10g, ($d:expr, $s:expr)) => { sort_str_100g_10g($d, $s) };

    (by, 1k, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_1k_1k($d, $s, $c) };
    (by, 10k, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_10k_1k($d, $s, $c) };
    (by, 10k, 10k, ($d:expr, $s:expr, $c:expr)) => { sort_by_10k_10k($d, $s, $c) };
    (by, 100k, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_100k_1k($d, $s, $c) };
    (by, 100k, 10k, ($d:expr, $s:expr, $c:expr)) => { sort_by_100k_10k($d, $s, $c) };
    (by, 100k, 100k, ($d:expr, $s:expr, $c:expr)) => { sort_by_100k_100k($d, $s, $c) };
    (by, 1m, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_1m_1k($d, $s, $c) };
    (by, 1m, 10k, ($d:expr, $s:expr, $c:expr)) => { sort_by_1m_10k($d, $s, $c) };
    (by, 1m, 100k, ($d:expr, $s:expr, $c:expr)) => { sort_by_1m_100k($d, $s, $c) };
    (by, 1m, 1m, ($d:expr, $s:expr, $c:expr)) => { sort_by_1m_1m($d, $s, $c) };
    (by, 10m, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_10m_1k($d, $s, $c) };
    (by, 10m, 10k, ($d:expr, $s:expr, $c:expr)) => { sort_by_10m_10k($d, $s, $c) };
    (by, 10m, 100k, ($d:expr, $s:expr, $c:expr)) => { sort_by_10m_100k($d, $s, $c) };
    (by, 10m, 1m, ($d:expr, $s:expr, $c:expr)) => { sort_by_10m_1m($d, $s, $c) };
    (by, 10m, 10m, ($d:expr, $s:expr, $c:expr)) => { sort_by_10m_10m($d, $s, $c) };
    (by, 100m, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_100m_1k($d, $s, $c) };
    (by, 100m, 1m, ($d:expr, $s:expr, $c:expr)) => { sort_by_100m_1m($d, $s, $c) };
    (by, 100m, 10m, ($d:expr, $s:expr, $c:expr)) => { sort_by_100m_10m($d, $s, $c) };
    (by, 100m, 100m, ($d:expr, $s:expr, $c:expr)) => { sort_by_100m_100m($d, $s, $c) };
    (by, 1g, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_1g_1k($d, $s, $c) };
    (by, 1g, 1m, ($d:expr, $s:expr, $c:expr)) => { sort_by_1g_1m($d, $s, $c) };
    (by, 1g, 10m, ($d:expr, $s:expr, $c:expr)) => { sort_by_1g_10m($d, $s, $c) };
    (by, 1g, 100m, ($d:expr, $s:expr, $c:expr)) => { sort_by_1g_100m($d, $s, $c) };
    (by, 1g, 1g, ($d:expr, $s:expr, $c:expr)) => { sort_by_1g_1g($d, $s, $c) };
    (by, 10g, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_10g_1k($d, $s, $c) };
    (by, 10g, 1m, ($d:expr, $s:expr, $c:expr)) => { sort_by_10g_1m($d, $s, $c) };
    (by, 10g, 10m, ($d:expr, $s:expr, $c:expr)) => { sort_by_10g_10m($d, $s, $c) };
    (by, 10g, 100m, ($d:expr, $s:expr, $c:expr)) => { sort_by_10g_100m($d, $s, $c) };
    (by, 10g, 1g, ($d:expr, $s:expr, $c:expr)) => { sort_by_10g_1g($d, $s, $c) };
    (by, 10g, 10g, ($d:expr, $s:expr, $c:expr)) => { sort_by_10g_10g($d, $s, $c) };
    (by, 100g, 1k, ($d:expr, $s:expr, $c:expr)) => { sort_by_100g_1k($d, $s, $c) };
    (by, 100g, 1m, ($d:expr, $s:expr, $c:expr)) => { sort_by_100g_1m($d, $s, $c) };
    (by, 100g, 10m, ($d:expr, $s:expr, $c:expr)) => { sort_by_100g_10m($d, $s, $c) };
    (by, 100g, 100m, ($d:expr, $s:expr, $c:expr)) => { sort_by_100g_100m($d, $s, $c) };
    (by, 100g, 1g, ($d:expr, $s:expr, $c:expr)) => { sort_by_100g_1g($d, $s, $c) };
    (by, 100g, 10g, ($d:expr, $s:expr, $c:expr)) => { sort_by_100g_10g($d, $s, $c) };
}

/// Auto-dispatching `i64` sort.
pub fn sort_int(data: &mut [i64], scratch: &mut [u8]) {
    dispatch_matrix!(core::mem::size_of_val(data), scratch.len(), int, (data, scratch));
}

/// Auto-dispatching `f64` (`total_cmp`) sort.
pub fn sort_float(data: &mut [f64], scratch: &mut [u8]) {
    dispatch_matrix!(core::mem::size_of_val(data), scratch.len(), float, (data, scratch));
}

/// Auto-dispatching `&str` sort.
pub fn sort_str<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    dispatch_matrix!(core::mem::size_of_val(data), scratch.len(), str, (data, scratch));
}

/// Auto-dispatching generic comparator sort.
pub fn sort_by<T, F>(data: &mut [T], scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    dispatch_matrix!(core::mem::size_of_val(data), scratch.len(), by, (data, scratch, compare));
}

/// Convenience dispatcher for owned `String` slices (`alloc` feature).
#[cfg(feature = "alloc")]
pub fn sort_string(data: &mut [String], scratch: &mut [u8]) {
    sort_by(data, scratch, &mut |a, b| a.cmp(b));
}

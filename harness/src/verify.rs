use crate::allocator::run_zero_alloc;
use crate::distributions::{gen_floats, gen_ints, gen_records, gen_strings, Distribution, Record};
use crate::scorecard::{hash_algo_file, Scorecard};
use std::cmp::Ordering;
use std::path::Path;
use std::thread;

const STACK_CAP_BYTES: usize = 256 * 1024;

pub const ALL_SIZE_PAIRS: &[(&str, &str)] = &[
    ("1k", "1k"),
    ("10k", "1k"), ("10k", "10k"),
    ("100k", "1k"), ("100k", "10k"), ("100k", "100k"),
    ("1m", "1k"), ("1m", "10k"), ("1m", "100k"), ("1m", "1m"),
    ("10m", "1k"), ("10m", "10k"), ("10m", "100k"), ("10m", "1m"), ("10m", "10m"),
    ("100m", "1k"), ("100m", "1m"), ("100m", "10m"), ("100m", "100m"),
    ("1g", "1k"), ("1g", "1m"), ("1g", "10m"), ("1g", "100m"), ("1g", "1g"),
    ("10g", "1k"), ("10g", "1m"), ("10g", "10m"), ("10g", "100m"), ("10g", "1g"), ("10g", "10g"),
    ("100g", "1k"), ("100g", "1m"), ("100g", "10m"), ("100g", "100m"), ("100g", "1g"), ("100g", "10g"),
];

pub fn dispatch_int(name: &str, data: &mut [i64], scratch: &mut [u8]) {
    match name {
        "int_1k_1k" => fast_sort::sort_int_1k_1k(data, scratch),
        "int_10k_1k" => fast_sort::sort_int_10k_1k(data, scratch),
        "int_10k_10k" => fast_sort::sort_int_10k_10k(data, scratch),
        "int_100k_1k" => fast_sort::sort_int_100k_1k(data, scratch),
        "int_100k_10k" => fast_sort::sort_int_100k_10k(data, scratch),
        "int_100k_100k" => fast_sort::sort_int_100k_100k(data, scratch),
        "int_1m_1k" => fast_sort::sort_int_1m_1k(data, scratch),
        "int_1m_10k" => fast_sort::sort_int_1m_10k(data, scratch),
        "int_1m_100k" => fast_sort::sort_int_1m_100k(data, scratch),
        "int_1m_1m" => fast_sort::sort_int_1m_1m(data, scratch),
        "int_10m_1k" => fast_sort::sort_int_10m_1k(data, scratch),
        "int_10m_10k" => fast_sort::sort_int_10m_10k(data, scratch),
        "int_10m_100k" => fast_sort::sort_int_10m_100k(data, scratch),
        "int_10m_1m" => fast_sort::sort_int_10m_1m(data, scratch),
        "int_10m_10m" => fast_sort::sort_int_10m_10m(data, scratch),
        "int_100m_1k" => fast_sort::sort_int_100m_1k(data, scratch),
        "int_100m_1m" => fast_sort::sort_int_100m_1m(data, scratch),
        "int_100m_10m" => fast_sort::sort_int_100m_10m(data, scratch),
        "int_100m_100m" => fast_sort::sort_int_100m_100m(data, scratch),
        "int_1g_1k" => fast_sort::sort_int_1g_1k(data, scratch),
        "int_1g_1m" => fast_sort::sort_int_1g_1m(data, scratch),
        "int_1g_10m" => fast_sort::sort_int_1g_10m(data, scratch),
        "int_1g_100m" => fast_sort::sort_int_1g_100m(data, scratch),
        "int_1g_1g" => fast_sort::sort_int_1g_1g(data, scratch),
        "int_10g_1k" => fast_sort::sort_int_10g_1k(data, scratch),
        "int_10g_1m" => fast_sort::sort_int_10g_1m(data, scratch),
        "int_10g_10m" => fast_sort::sort_int_10g_10m(data, scratch),
        "int_10g_100m" => fast_sort::sort_int_10g_100m(data, scratch),
        "int_10g_1g" => fast_sort::sort_int_10g_1g(data, scratch),
        "int_10g_10g" => fast_sort::sort_int_10g_10g(data, scratch),
        "int_100g_1k" => fast_sort::sort_int_100g_1k(data, scratch),
        "int_100g_1m" => fast_sort::sort_int_100g_1m(data, scratch),
        "int_100g_10m" => fast_sort::sort_int_100g_10m(data, scratch),
        "int_100g_100m" => fast_sort::sort_int_100g_100m(data, scratch),
        "int_100g_1g" => fast_sort::sort_int_100g_1g(data, scratch),
        "int_100g_10g" => fast_sort::sort_int_100g_10g(data, scratch),
        _ => unreachable!("unknown int target {}", name),
    }
}

pub fn dispatch_float(name: &str, data: &mut [f64], scratch: &mut [u8]) {
    match name {
        "float_1k_1k" => fast_sort::sort_float_1k_1k(data, scratch),
        "float_10k_1k" => fast_sort::sort_float_10k_1k(data, scratch),
        "float_10k_10k" => fast_sort::sort_float_10k_10k(data, scratch),
        "float_100k_1k" => fast_sort::sort_float_100k_1k(data, scratch),
        "float_100k_10k" => fast_sort::sort_float_100k_10k(data, scratch),
        "float_100k_100k" => fast_sort::sort_float_100k_100k(data, scratch),
        "float_1m_1k" => fast_sort::sort_float_1m_1k(data, scratch),
        "float_1m_10k" => fast_sort::sort_float_1m_10k(data, scratch),
        "float_1m_100k" => fast_sort::sort_float_1m_100k(data, scratch),
        "float_1m_1m" => fast_sort::sort_float_1m_1m(data, scratch),
        "float_10m_1k" => fast_sort::sort_float_10m_1k(data, scratch),
        "float_10m_10k" => fast_sort::sort_float_10m_10k(data, scratch),
        "float_10m_100k" => fast_sort::sort_float_10m_100k(data, scratch),
        "float_10m_1m" => fast_sort::sort_float_10m_1m(data, scratch),
        "float_10m_10m" => fast_sort::sort_float_10m_10m(data, scratch),
        "float_100m_1k" => fast_sort::sort_float_100m_1k(data, scratch),
        "float_100m_1m" => fast_sort::sort_float_100m_1m(data, scratch),
        "float_100m_10m" => fast_sort::sort_float_100m_10m(data, scratch),
        "float_100m_100m" => fast_sort::sort_float_100m_100m(data, scratch),
        "float_1g_1k" => fast_sort::sort_float_1g_1k(data, scratch),
        "float_1g_1m" => fast_sort::sort_float_1g_1m(data, scratch),
        "float_1g_10m" => fast_sort::sort_float_1g_10m(data, scratch),
        "float_1g_100m" => fast_sort::sort_float_1g_100m(data, scratch),
        "float_1g_1g" => fast_sort::sort_float_1g_1g(data, scratch),
        "float_10g_1k" => fast_sort::sort_float_10g_1k(data, scratch),
        "float_10g_1m" => fast_sort::sort_float_10g_1m(data, scratch),
        "float_10g_10m" => fast_sort::sort_float_10g_10m(data, scratch),
        "float_10g_100m" => fast_sort::sort_float_10g_100m(data, scratch),
        "float_10g_1g" => fast_sort::sort_float_10g_1g(data, scratch),
        "float_10g_10g" => fast_sort::sort_float_10g_10g(data, scratch),
        "float_100g_1k" => fast_sort::sort_float_100g_1k(data, scratch),
        "float_100g_1m" => fast_sort::sort_float_100g_1m(data, scratch),
        "float_100g_10m" => fast_sort::sort_float_100g_10m(data, scratch),
        "float_100g_100m" => fast_sort::sort_float_100g_100m(data, scratch),
        "float_100g_1g" => fast_sort::sort_float_100g_1g(data, scratch),
        "float_100g_10g" => fast_sort::sort_float_100g_10g(data, scratch),
        _ => unreachable!("unknown float target {}", name),
    }
}

pub fn dispatch_str<'a>(name: &str, data: &mut [&'a str], scratch: &mut [u8]) {
    match name {
        "str_1k_1k" => fast_sort::sort_str_1k_1k(data, scratch),
        "str_10k_1k" => fast_sort::sort_str_10k_1k(data, scratch),
        "str_10k_10k" => fast_sort::sort_str_10k_10k(data, scratch),
        "str_100k_1k" => fast_sort::sort_str_100k_1k(data, scratch),
        "str_100k_10k" => fast_sort::sort_str_100k_10k(data, scratch),
        "str_100k_100k" => fast_sort::sort_str_100k_100k(data, scratch),
        "str_1m_1k" => fast_sort::sort_str_1m_1k(data, scratch),
        "str_1m_10k" => fast_sort::sort_str_1m_10k(data, scratch),
        "str_1m_100k" => fast_sort::sort_str_1m_100k(data, scratch),
        "str_1m_1m" => fast_sort::sort_str_1m_1m(data, scratch),
        "str_10m_1k" => fast_sort::sort_str_10m_1k(data, scratch),
        "str_10m_10k" => fast_sort::sort_str_10m_10k(data, scratch),
        "str_10m_100k" => fast_sort::sort_str_10m_100k(data, scratch),
        "str_10m_1m" => fast_sort::sort_str_10m_1m(data, scratch),
        "str_10m_10m" => fast_sort::sort_str_10m_10m(data, scratch),
        "str_100m_1k" => fast_sort::sort_str_100m_1k(data, scratch),
        "str_100m_1m" => fast_sort::sort_str_100m_1m(data, scratch),
        "str_100m_10m" => fast_sort::sort_str_100m_10m(data, scratch),
        "str_100m_100m" => fast_sort::sort_str_100m_100m(data, scratch),
        "str_1g_1k" => fast_sort::sort_str_1g_1k(data, scratch),
        "str_1g_1m" => fast_sort::sort_str_1g_1m(data, scratch),
        "str_1g_10m" => fast_sort::sort_str_1g_10m(data, scratch),
        "str_1g_100m" => fast_sort::sort_str_1g_100m(data, scratch),
        "str_1g_1g" => fast_sort::sort_str_1g_1g(data, scratch),
        "str_10g_1k" => fast_sort::sort_str_10g_1k(data, scratch),
        "str_10g_1m" => fast_sort::sort_str_10g_1m(data, scratch),
        "str_10g_10m" => fast_sort::sort_str_10g_10m(data, scratch),
        "str_10g_100m" => fast_sort::sort_str_10g_100m(data, scratch),
        "str_10g_1g" => fast_sort::sort_str_10g_1g(data, scratch),
        "str_10g_10g" => fast_sort::sort_str_10g_10g(data, scratch),
        "str_100g_1k" => fast_sort::sort_str_100g_1k(data, scratch),
        "str_100g_1m" => fast_sort::sort_str_100g_1m(data, scratch),
        "str_100g_10m" => fast_sort::sort_str_100g_10m(data, scratch),
        "str_100g_100m" => fast_sort::sort_str_100g_100m(data, scratch),
        "str_100g_1g" => fast_sort::sort_str_100g_1g(data, scratch),
        "str_100g_10g" => fast_sort::sort_str_100g_10g(data, scratch),
        _ => unreachable!("unknown str target {}", name),
    }
}

pub fn dispatch_generic<F>(name: &str, data: &mut [Record], scratch: &mut [u8], cmp: &mut F)
where
    F: FnMut(&Record, &Record) -> Ordering,
{
    match name {
        "by_1k_1k" => fast_sort::sort_by_1k_1k(data, scratch, cmp),
        "by_10k_1k" => fast_sort::sort_by_10k_1k(data, scratch, cmp),
        "by_10k_10k" => fast_sort::sort_by_10k_10k(data, scratch, cmp),
        "by_100k_1k" => fast_sort::sort_by_100k_1k(data, scratch, cmp),
        "by_100k_10k" => fast_sort::sort_by_100k_10k(data, scratch, cmp),
        "by_100k_100k" => fast_sort::sort_by_100k_100k(data, scratch, cmp),
        "by_1m_1k" => fast_sort::sort_by_1m_1k(data, scratch, cmp),
        "by_1m_10k" => fast_sort::sort_by_1m_10k(data, scratch, cmp),
        "by_1m_100k" => fast_sort::sort_by_1m_100k(data, scratch, cmp),
        "by_1m_1m" => fast_sort::sort_by_1m_1m(data, scratch, cmp),
        "by_10m_1k" => fast_sort::sort_by_10m_1k(data, scratch, cmp),
        "by_10m_10k" => fast_sort::sort_by_10m_10k(data, scratch, cmp),
        "by_10m_100k" => fast_sort::sort_by_10m_100k(data, scratch, cmp),
        "by_10m_1m" => fast_sort::sort_by_10m_1m(data, scratch, cmp),
        "by_10m_10m" => fast_sort::sort_by_10m_10m(data, scratch, cmp),
        "by_100m_1k" => fast_sort::sort_by_100m_1k(data, scratch, cmp),
        "by_100m_1m" => fast_sort::sort_by_100m_1m(data, scratch, cmp),
        "by_100m_10m" => fast_sort::sort_by_100m_10m(data, scratch, cmp),
        "by_100m_100m" => fast_sort::sort_by_100m_100m(data, scratch, cmp),
        "by_1g_1k" => fast_sort::sort_by_1g_1k(data, scratch, cmp),
        "by_1g_1m" => fast_sort::sort_by_1g_1m(data, scratch, cmp),
        "by_1g_10m" => fast_sort::sort_by_1g_10m(data, scratch, cmp),
        "by_1g_100m" => fast_sort::sort_by_1g_100m(data, scratch, cmp),
        "by_1g_1g" => fast_sort::sort_by_1g_1g(data, scratch, cmp),
        "by_10g_1k" => fast_sort::sort_by_10g_1k(data, scratch, cmp),
        "by_10g_1m" => fast_sort::sort_by_10g_1m(data, scratch, cmp),
        "by_10g_10m" => fast_sort::sort_by_10g_10m(data, scratch, cmp),
        "by_10g_100m" => fast_sort::sort_by_10g_100m(data, scratch, cmp),
        "by_10g_1g" => fast_sort::sort_by_10g_1g(data, scratch, cmp),
        "by_10g_10g" => fast_sort::sort_by_10g_10g(data, scratch, cmp),
        "by_100g_1k" => fast_sort::sort_by_100g_1k(data, scratch, cmp),
        "by_100g_1m" => fast_sort::sort_by_100g_1m(data, scratch, cmp),
        "by_100g_10m" => fast_sort::sort_by_100g_10m(data, scratch, cmp),
        "by_100g_100m" => fast_sort::sort_by_100g_100m(data, scratch, cmp),
        "by_100g_1g" => fast_sort::sort_by_100g_1g(data, scratch, cmp),
        "by_100g_10g" => fast_sort::sort_by_100g_10g(data, scratch, cmp),
        _ => unreachable!("unknown generic target {}", name),
    }
}

fn run_capped<F>(name: &str, f: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
{
    let handle = thread::Builder::new()
        .name(name.to_string())
        .stack_size(STACK_CAP_BYTES)
        .spawn(f)
        .map_err(|e| format!("{}: failed to spawn capped thread: {}", name, e))?;

    match handle.join() {
        Ok(res) => res,
        Err(_) => Err(format!(
            "{}: panicked (possible stack overflow > {} KB or runtime panic)",
            name,
            STACK_CAP_BYTES / 1024
        )),
    }
}

/// Verifies all (or only modified, when `baseline` is provided) isolated triplet functions.
/// Returns `(verified_count, skipped_count)` on success.
pub fn run_verify(
    repo_root: &Path,
    seed: u64,
    baseline: Option<&Scorecard>,
    filter: Option<&str>,
) -> Result<(usize, usize), Vec<String>> {
    let mut errors = Vec::new();
    let mut verified = 0usize;
    let mut skipped = 0usize;
    let edge_sizes = [0usize, 1, 2, 3, 7, 16, 31, 32, 33, 129, 1024, 4099, 20011];

    for dtype in ["int", "float", "str", "by"] {
        for &(in_s, mem_s) in ALL_SIZE_PAIRS {
            let name = format!("{}_{}_{}", dtype, in_s, mem_s);
            if let Some(f) = filter {
                if !name.contains(f) {
                    continue;
                }
            }

            // Smart incremental skip: if isolated file hash matches baseline, skip re-verifying.
            if let Some(base) = baseline {
                if let (Ok(cur_hash), Some(base_entry)) =
                    (hash_algo_file(repo_root, &name), base.entries.get(&name))
                {
                    if cur_hash == base_entry.hash {
                        skipped += 1;
                        continue;
                    }
                }
            }

            let scratch_len = if mem_s == "1k" { 1024 } else { 64 * 1024 };
            let target_name = name.clone();
            let res = run_capped(&name, move || {
                let mut scratch = vec![0u8; scratch_len];
                for &n in &edge_sizes {
                    for &dist in Distribution::ALL {
                        match dtype {
                            "int" => {
                                let mut got = gen_ints(n, dist, seed);
                                let mut exp = got.clone();
                                exp.sort_unstable();
                                let allocs = run_zero_alloc(|| dispatch_int(&target_name, &mut got, &mut scratch));
                                if allocs > 0 { return Err(format!("{}(n={}, {}): {} heap allocs", target_name, n, dist.name(), allocs)); }
                                if got != exp { return Err(format!("{}(n={}, {}): mismatch", target_name, n, dist.name())); }
                            }
                            "float" => {
                                let mut got = gen_floats(n, dist, seed, true);
                                let mut exp = got.clone();
                                exp.sort_unstable_by(|a, b| a.total_cmp(b));
                                let allocs = run_zero_alloc(|| dispatch_float(&target_name, &mut got, &mut scratch));
                                if allocs > 0 { return Err(format!("{}(n={}, {}): {} heap allocs", target_name, n, dist.name(), allocs)); }
                                let g_bits: Vec<u64> = got.iter().map(|x| x.to_bits()).collect();
                                let e_bits: Vec<u64> = exp.iter().map(|x| x.to_bits()).collect();
                                if g_bits != e_bits { return Err(format!("{}(n={}, {}): float total_cmp mismatch", target_name, n, dist.name())); }
                            }
                            "str" => {
                                let backing = gen_strings(n, dist, seed);
                                let mut got: Vec<&str> = backing.iter().map(|s| s.as_str()).collect();
                                let mut exp = got.clone();
                                exp.sort_unstable();
                                let allocs = run_zero_alloc(|| dispatch_str(&target_name, &mut got, &mut scratch));
                                if allocs > 0 { return Err(format!("{}(n={}, {}): {} heap allocs", target_name, n, dist.name(), allocs)); }
                                if got != exp { return Err(format!("{}(n={}, {}): &str mismatch", target_name, n, dist.name())); }
                            }
                            "by" => {
                                let mut got = gen_records(n, dist, seed);
                                let mut exp = got.clone();
                                exp.sort_unstable_by(|a, b| a.key.cmp(&b.key).then_with(|| a.id.cmp(&b.id)));
                                let mut cmp = |a: &Record, b: &Record| a.key.cmp(&b.key).then_with(|| a.id.cmp(&b.id));
                                let allocs = run_zero_alloc(|| dispatch_generic(&target_name, &mut got, &mut scratch, &mut cmp));
                                if allocs > 0 { return Err(format!("{}(n={}, {}): {} heap allocs", target_name, n, dist.name(), allocs)); }
                                if got != exp { return Err(format!("{}(n={}, {}): generic sort_by mismatch", target_name, n, dist.name())); }
                            }
                            _ => unreachable!(),
                        }
                    }
                }
                Ok(())
            });

            match res {
                Ok(()) => verified += 1,
                Err(e) => errors.push(e),
            }
        }
    }

    if errors.is_empty() {
        Ok((verified, skipped))
    } else {
        Err(errors)
    }
}

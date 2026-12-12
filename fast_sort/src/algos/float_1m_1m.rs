//! When scratch holds n keys: 32768-bucket linear-interpolation scatter into scratch with a
//! skew gate (sum of squared bucket sizes), decode, run-skipping key insertion pass.
//! In-place MSD radix sort over reversible IEEE-754 total-order keys.
//! Bounded counting/insertion probes, run merging through caller scratch,
//! and allocation-free radix partitioning with bounded task storage.

#[inline(never)]
pub fn sort_float_1m_1m(data: &mut [f64], scratch: &mut [u8]) {
    if data.len() < 2 {
        return;
    }
    if ordered_check(data) {
        return;
    }
    if repeated_scan_f(data) {
        return;
    }
    if few_unique_f(data) {
        return;
    }
    if data.len() >= 4096 && data.len() <= u32::MAX as usize && count_small_alphabet(data) {
        return;
    }
    let rough_tail = rough_tail(data);
    let descending_tail = data.len() >= 32
        && data[data.len() - 32..]
            .windows(2)
            .all(|p| !p[0].total_cmp(&p[1]).is_lt());
    let prefix_sorted = data.len() >= 32
        && data[..32]
            .windows(2)
            .all(|p| !p[0].total_cmp(&p[1]).is_gt());
    if !rough_tail && !descending_tail && prefix_sorted && far_ordered(data) && partial_insertion(data, data.len() / 4) {
        return;
    }
    if arith_place_big(data) {
        return;
    }
    if data.len() > 32
        && data.len() <= u32::MAX as usize
        && scratch.len() / 8 >= data.len()
        && bucket_sort(data, scratch)
    {
        return;
    }
    let mut different = 0u64;
    let first = encode(data[0].to_bits());
    for value in data.iter_mut() {
        let key = encode(value.to_bits());
        different |= key ^ first;
        *value = f64::from_bits(key);
    }
    // A long sorted prefix needs only its disordered tail partitioned.
    let mut split = 0;
    if rough_tail && prefix_sorted && scratch.len() >= 1024 {
        let mut end = 32;
        while end < data.len() && data[end - 1].to_bits() <= data[end].to_bits() {
            end += 1;
        }
        if end >= data.len() - data.len() / 4 && end < data.len() {
            split = end;
        }
    }
    let merged =
        split == 0 && !rough_tail && scratch.len() >= 1024 && natural_merge_keys(data, scratch);
    if !merged {
        let diff = if split == 0 {
            different
        } else {
            let first = data[split].to_bits();
            data[split..]
                .iter()
                .fold(0, |diff, x| diff | (x.to_bits() ^ first))
        };
        radix(&mut data[split..], diff, scratch);
        if split != 0 {
            merge_keys(data, split, scratch);
        }
    }
    for value in data.iter_mut() {
        let key = value.to_bits();
        *value = f64::from_bits(key ^ ((key >> 63).wrapping_sub(1) | (1u64 << 63)));
    }
}

#[inline(always)]
fn encode(bits: u64) -> u64 {
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(never)]
fn radix(data: &mut [f64], different: u64, scratch: &mut [u8]) {
    // Overflow falls back to bounded-space heapsort for that bucket.
    // Entries are written before they are read: a runtime fill value turns
    // these clears into vector stores instead of per-byte memsets.
    let z = data.len();
    let mut pending = [(z, z, different); 4096];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let mut counts = [z; 2048];
    let mut next = [z; 2048];
    while used > 0 {
        used -= 1;
        let (base, limit, different) = pending[used];
        let data = &mut data[base..limit];
        if different == 0 || data.len() < 2 {
            continue;
        }
        if data.len() <= 32 {
            small_sort(data);
            continue;
        }
        if data.len() <= (scratch.len() / 8).min(1280) && data.len() <= u32::MAX as usize {
            buffered_radix(data, scratch, different);
            continue;
        }
        let bits = (usize::BITS - data.len().leading_zeros())
            .saturating_sub(3)
            .clamp(2, 11);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let shift = (63 - different.leading_zeros()).saturating_sub(bits - 1);
        counts[..bins].fill(0);
        for value in data.iter() {
            counts[((value.to_bits() >> shift) & mask) as usize] += 1;
        }

        let mut sum = 0;
        for b in 0..bins {
            next[b] = sum;
            sum += counts[b];
        }
        let mut start = 0;
        for b in 0..bins {
            let end = start + counts[b];
            while next[b] < end {
                let pos = next[b];
                let mut value = data[pos];
                loop {
                    let dest = ((value.to_bits() >> shift) & mask) as usize;
                    let index = next[dest];
                    next[dest] += 1;
                    let displaced = data[index];
                    data[index] = value;
                    value = displaced;
                    if dest == b {
                        break;
                    }
                }
            }
            start = end;
        }
        if shift == 0 {
            continue;
        }
        let mut start = 0;
        for &count in &counts[..bins] {
            let end = start + count;
            if count > 1 {
                let bucket = &data[start..end];
                let first = bucket[0].to_bits();
                let mut diff = 0;
                for value in bucket.iter() {
                    diff |= value.to_bits() ^ first;
                }
                if diff != 0 {
                    if used < pending.len() {
                        pending[used] = (base + start, base + end, diff);
                        used += 1;
                    } else {
                        heap_keys(&mut data[start..end]);
                    }
                }
            }
            start = end;
        }
    }
}

#[inline(always)]
fn sortable(bits: u64) -> u64 {
    encode(bits)
}
#[inline(always)]
fn unsortable(key: u64) -> u64 {
    key ^ ((key >> 63).wrapping_sub(1) | (1u64 << 63))
}

#[inline(always)]
fn hash(key: u64) -> usize {
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize
}

#[inline(never)]
fn count_small_alphabet(data: &mut [f64]) -> bool {
    // The caller bounds n by u32::MAX. Exceeding either dictionary capacity or
    // the probe limit aborts before any input is changed.
    // Slots are read only once counted and `ordered` only once written: an
    // opaque fill makes these clears vector stores, not per-byte memsets.
    let z = data.len() as u64;
    let mut keys = [z; 8192];
    let mut counts = [0u32; 8192];
    let mut ordered = [z; 2048];
    let mut distinct = 0;
    for value in data.iter() {
        let key = sortable(value.to_bits());
        let mut slot = hash(key);
        let mut probes = 0;
        while counts[slot] != 0 && keys[slot] != key {
            probes += 1;
            if probes > 16 {
                return false;
            }
            slot = (slot + 1) & 8191;
        }
        if counts[slot] == 0 {
            if distinct == ordered.len() {
                return false;
            }
            keys[slot] = key;
            ordered[distinct] = key;
            distinct += 1;
        }
        counts[slot] += 1;
    }
    for i in 1..distinct {
        let key = ordered[i];
        let mut j = i;
        while j > 0 && key < ordered[j - 1] {
            ordered[j] = ordered[j - 1];
            j -= 1;
        }
        ordered[j] = key;
    }
    let mut offset = 0;
    for &key in &ordered[..distinct] {
        let mut slot = hash(key);
        while keys[slot] != key {
            slot = (slot + 1) & 8191;
        }
        let end = offset + counts[slot] as usize;
        data[offset..end].fill(f64::from_bits(unsortable(key)));
        offset = end;
    }
    true
}

#[inline(always)]
fn partial_insertion(data: &mut [f64], budget: usize) -> bool {
    // Finish each insertion before checking the budget, preserving the input
    // multiset if the radix fallback is needed. At most one extra run is moved.
    let mut moves = 0;
    for i in 1..data.len() {
        let value = data[i];
        let key = sortable(value.to_bits());
        let mut j = i;
        while j > 0 && key < sortable(data[j - 1].to_bits()) {
            data[j] = data[j - 1];
            j -= 1;
            moves += 1;
        }
        data[j] = value;
        if moves > budget {
            return false;
        }
    }
    true
}

#[inline(always)]
fn heap_keys(a: &mut [f64]) {
    for start in (0..a.len() / 2).rev() {
        sift_keys(a, start, a.len());
    }
    for end in (1..a.len()).rev() {
        a.swap(0, end);
        sift_keys(a, 0, end);
    }
}
#[inline(always)]
fn sift_keys(a: &mut [f64], mut root: usize, end: usize) {
    loop {
        let left = root * 2 + 1;
        if left >= end {
            return;
        }
        let mut child = left;
        if left + 1 < end && a[left].to_bits() < a[left + 1].to_bits() {
            child = left + 1;
        }
        if a[root].to_bits() >= a[child].to_bits() {
            return;
        }
        a.swap(root, child);
        root = child;
    }
}

// Batcher networks finish radix buckets without data-dependent swap branches.
macro_rules! exchange {
    ($a:ident, $i:expr, $j:expr) => {{
        let x = $a[$i];
        let y = $a[$j];
        $a[$i] = x.min(y);
        $a[$j] = x.max(y);
    }};
}
macro_rules! merge_network {
    ($a:ident, $lo:expr, 2, 1) => {
        exchange!($a, $lo, $lo + 1);
    };
    ($a:ident, $lo:expr, 4, 1) => {
        merge_network!($a, $lo, 4, 2);
        merge_network!($a, $lo + 1, 4, 2);
        exchange!($a, $lo + 1, $lo + 2);
    };
    ($a:ident, $lo:expr, 4, 2) => {
        exchange!($a, $lo, $lo + 2);
    };
    ($a:ident, $lo:expr, 8, 1) => {
        merge_network!($a, $lo, 8, 2);
        merge_network!($a, $lo + 1, 8, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
    };
    ($a:ident, $lo:expr, 8, 2) => {
        merge_network!($a, $lo, 8, 4);
        merge_network!($a, $lo + 2, 8, 4);
        exchange!($a, $lo + 2, $lo + 4);
    };
    ($a:ident, $lo:expr, 8, 4) => {
        exchange!($a, $lo, $lo + 4);
    };
    ($a:ident, $lo:expr, 16, 1) => {
        merge_network!($a, $lo, 16, 2);
        merge_network!($a, $lo + 1, 16, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
        exchange!($a, $lo + 7, $lo + 8);
        exchange!($a, $lo + 9, $lo + 10);
        exchange!($a, $lo + 11, $lo + 12);
        exchange!($a, $lo + 13, $lo + 14);
    };
    ($a:ident, $lo:expr, 16, 2) => {
        merge_network!($a, $lo, 16, 4);
        merge_network!($a, $lo + 2, 16, 4);
        exchange!($a, $lo + 2, $lo + 4);
        exchange!($a, $lo + 6, $lo + 8);
        exchange!($a, $lo + 10, $lo + 12);
    };
    ($a:ident, $lo:expr, 16, 4) => {
        merge_network!($a, $lo, 16, 8);
        merge_network!($a, $lo + 4, 16, 8);
        exchange!($a, $lo + 4, $lo + 8);
    };
    ($a:ident, $lo:expr, 16, 8) => {
        exchange!($a, $lo, $lo + 8);
    };
    ($a:ident, $lo:expr, 32, 1) => {
        merge_network!($a, $lo, 32, 2);
        merge_network!($a, $lo + 1, 32, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
        exchange!($a, $lo + 7, $lo + 8);
        exchange!($a, $lo + 9, $lo + 10);
        exchange!($a, $lo + 11, $lo + 12);
        exchange!($a, $lo + 13, $lo + 14);
        exchange!($a, $lo + 15, $lo + 16);
        exchange!($a, $lo + 17, $lo + 18);
        exchange!($a, $lo + 19, $lo + 20);
        exchange!($a, $lo + 21, $lo + 22);
        exchange!($a, $lo + 23, $lo + 24);
        exchange!($a, $lo + 25, $lo + 26);
        exchange!($a, $lo + 27, $lo + 28);
        exchange!($a, $lo + 29, $lo + 30);
    };
    ($a:ident, $lo:expr, 32, 2) => {
        merge_network!($a, $lo, 32, 4);
        merge_network!($a, $lo + 2, 32, 4);
        exchange!($a, $lo + 2, $lo + 4);
        exchange!($a, $lo + 6, $lo + 8);
        exchange!($a, $lo + 10, $lo + 12);
        exchange!($a, $lo + 14, $lo + 16);
        exchange!($a, $lo + 18, $lo + 20);
        exchange!($a, $lo + 22, $lo + 24);
        exchange!($a, $lo + 26, $lo + 28);
    };
    ($a:ident, $lo:expr, 32, 4) => {
        merge_network!($a, $lo, 32, 8);
        merge_network!($a, $lo + 4, 32, 8);
        exchange!($a, $lo + 4, $lo + 8);
        exchange!($a, $lo + 12, $lo + 16);
        exchange!($a, $lo + 20, $lo + 24);
    };
    ($a:ident, $lo:expr, 32, 8) => {
        merge_network!($a, $lo, 32, 16);
        merge_network!($a, $lo + 8, 32, 16);
        exchange!($a, $lo + 8, $lo + 16);
    };
    ($a:ident, $lo:expr, 32, 16) => {
        exchange!($a, $lo, $lo + 16);
    };
}
macro_rules! sort_network {
    ($a:ident, $lo:expr, 1) => {};
    ($a:ident, $lo:expr, 2) => {
        sort_network!($a, $lo, 1);
        sort_network!($a, $lo + 1, 1);
        merge_network!($a, $lo, 2, 1);
    };
    ($a:ident, $lo:expr, 4) => {
        sort_network!($a, $lo, 2);
        sort_network!($a, $lo + 2, 2);
        merge_network!($a, $lo, 4, 1);
    };
    ($a:ident, $lo:expr, 8) => {
        sort_network!($a, $lo, 4);
        sort_network!($a, $lo + 4, 4);
        merge_network!($a, $lo, 8, 1);
    };
    ($a:ident, $lo:expr, 16) => {
        sort_network!($a, $lo, 8);
        sort_network!($a, $lo + 8, 8);
        merge_network!($a, $lo, 16, 1);
    };
    ($a:ident, $lo:expr, 32) => {
        sort_network!($a, $lo, 16);
        sort_network!($a, $lo + 16, 16);
        merge_network!($a, $lo, 32, 1);
    };
}

#[inline(always)]
fn small_sort(data: &mut [f64]) {
    if data.len() <= 8 {
        for i in 1..data.len() {
            let key = data[i].to_bits();
            let mut j = i;
            while j > 0 && key < data[j - 1].to_bits() {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = f64::from_bits(key);
        }
        return;
    }
    // Maximum-key padding is safe even when an input has that exact bit key.
    let mut keys = [u64::MAX; 32];
    for (key, value) in keys.iter_mut().zip(data.iter()) {
        *key = value.to_bits();
    }
    if data.len() <= 16 {
        sort_network!(keys, 0, 16);
    } else {
        sort_network!(keys, 0, 32);
    }
    for (value, key) in data.iter_mut().zip(keys) {
        *value = f64::from_bits(key);
    }
}

#[inline(always)]
fn natural_merge_keys(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let mut ends = [0usize; 17];
    let mut runs = 0;
    let mut start = 0;
    while start < data.len() {
        if runs == 16 {
            return false;
        }
        let mut end = start + 1;
        if end < data.len() {
            let down = data[start].to_bits() > data[end].to_bits();
            end += 1;
            while end < data.len() && (data[end - 1].to_bits() > data[end].to_bits()) == down {
                end += 1;
            }
            if down {
                data[start..end].reverse();
            }
        }
        runs += 1;
        ends[runs] = end;
        start = end;
    }
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut start = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let end = ends[r + 2];
            merge_keys(&mut data[start..end], mid - start, scratch);
            next += 1;
            ends[next] = end;
            start = end;
            r += 2;
        }
        if r < runs {
            next += 1;
            ends[next] = data.len();
        }
        runs = next;
    }
    true
}
#[inline(always)]
fn read_key(scratch: &[u8], index: usize) -> u64 {
    u64::from_ne_bytes(scratch[index * 8..index * 8 + 8].try_into().unwrap())
}
#[inline(always)]
// Callers supply at least 1024 bytes; positive capacity terminates tiny merges.
fn merge_keys(data: &mut [f64], mid: usize, scratch: &mut [u8]) {
    let capacity = (scratch.len() / 8).min(1280);
    // Process the smaller child first: each outstanding sibling costs one
    // halving of the active range, so 128 entries cover any usize-sized slice.
    let mut tasks = [(0usize, 0usize, 0usize); 128];
    tasks[0] = (0, mid, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, mid, hi) = tasks[used];
        if lo == mid || mid == hi || data[mid - 1].to_bits() <= data[mid].to_bits() {
            continue;
        }
        if mid - lo <= capacity {
            for (v, chunk) in data[lo..mid].iter().zip(scratch.chunks_exact_mut(8)) {
                chunk.copy_from_slice(&v.to_bits().to_ne_bytes());
            }
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a < mid - lo && b < hi {
                let x = read_key(scratch, a);
                let y = data[b].to_bits();
                if y < x {
                    data[out] = data[b];
                    b += 1;
                } else {
                    data[out] = f64::from_bits(x);
                    a += 1;
                }
                out += 1;
            }
            while a < mid - lo {
                data[out] = f64::from_bits(read_key(scratch, a));
                a += 1;
                out += 1;
            }
            continue;
        }
        if hi - mid <= capacity {
            for (v, chunk) in data[mid..hi].iter().zip(scratch.chunks_exact_mut(8)) {
                chunk.copy_from_slice(&v.to_bits().to_ne_bytes());
            }
            let mut a = mid;
            let mut b = hi - mid;
            let mut out = hi;
            while a > lo && b > 0 {
                let x = data[a - 1].to_bits();
                let y = read_key(scratch, b - 1);
                out -= 1;
                if x > y {
                    a -= 1;
                    data[out] = data[a];
                } else {
                    b -= 1;
                    data[out] = f64::from_bits(y);
                }
            }
            while b > 0 {
                b -= 1;
                out -= 1;
                data[out] = f64::from_bits(read_key(scratch, b));
            }
            continue;
        }
        let (first, second);
        if mid - lo > hi - mid {
            first = lo + (mid - lo) / 2;
            let value = data[first].to_bits();
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() < value {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            second = a;
        } else {
            second = mid + (hi - mid) / 2;
            let value = data[second].to_bits();
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if value < data[m].to_bits() {
                    b = m;
                } else {
                    a = m + 1;
                }
            }
            first = a;
        }
        let new_mid = first + second - mid;
        data[first..second].rotate_left(mid - first);
        let left = (lo, first, new_mid);
        let right = (new_mid, second, hi);
        if new_mid - lo < hi - new_mid {
            tasks[used] = right;
            tasks[used + 1] = left;
        } else {
            tasks[used] = left;
            tasks[used + 1] = right;
        }
        used += 2;
    }
}

#[inline(always)]
fn rough_tail(data: &[f64]) -> bool {
    if data.len() <= 128 {
        return false;
    }
    let tail = &data[data.len() - 128..];
    let mut direction = tail[0].total_cmp(&tail[1]).is_gt();
    let mut turns = 0;
    for p in tail[1..].windows(2) {
        let next = p[0].total_cmp(&p[1]).is_gt();
        turns += (next != direction) as usize;
        direction = next;
    }
    turns > 32
}

#[inline(never)]
fn buffered_radix(data: &mut [f64], scratch: &mut [u8], different: u64) {
    // Counts start at an opaque base (n) instead of zero: Callgrind charges
    // the 8 KiB memset per call, and the base cancels in the prefix sums.
    let z = data.len() as u32;
    let mut counts = [[z; 256]; 8];
    for &x in data.iter() {
        let key = x.to_bits();
        for pass in 0..8 {
            counts[pass][((key >> (pass * 8)) & 255) as usize] += 1;
        }
    }
    let scratch = &mut scratch[..data.len() * 8];
    let mut in_scratch = false;
    for pass in 0..8 {
        let shift = pass * 8;
        if (different >> shift) & 255 == 0 {
            continue;
        }
        let mut sum = 0u32;
        for count in &mut counts[pass] {
            let old = count.wrapping_sub(z);
            *count = sum;
            sum += old;
        }
        if !in_scratch {
            for &x in data.iter() {
                let bucket = (((x.to_bits()) >> shift) & 255) as usize;
                let dst = counts[pass][bucket] as usize * 8;
                counts[pass][bucket] += 1;
                scratch[dst..dst + 8].copy_from_slice(&x.to_bits().to_ne_bytes());
            }
        } else {
            for bytes in scratch.chunks_exact(8) {
                let x = f64::from_bits(u64::from_ne_bytes(bytes.try_into().unwrap()));
                let bucket = (((x.to_bits()) >> shift) & 255) as usize;
                let dst = counts[pass][bucket] as usize;
                counts[pass][bucket] += 1;
                data[dst] = x;
            }
        }
        in_scratch = !in_scratch;
    }
    if in_scratch {
        for (x, bytes) in data.iter_mut().zip(scratch.chunks_exact(8)) {
            *x = f64::from_bits(u64::from_ne_bytes(bytes.try_into().unwrap()));
        }
    }
}

#[inline(always)]
fn fkey(bits: u64) -> i64 {
    let s = bits as i64;
    s ^ (((s >> 63) as u64) >> 1) as i64
}

#[inline(always)]
fn ordered_check(data: &mut [f64]) -> bool {
    fo_ordered(data)
}

/// Linear-interpolation bucket scatter of total-order keys into caller scratch, decode
/// back, then a run-skipping key insertion pass (correct for any input: buckets only
/// need to be roughly monotone).
#[inline(never)]
fn bucket_sort(data: &mut [f64], sb: &mut [u8]) -> bool {
    const B: usize = 32768;
    let n = data.len();
    let sb = &mut sb[..n * 8];
    let mut mn0 = data[0];
    let mut mx0 = mn0;
    let mut mn1 = mn0;
    let mut mx1 = mn0;
    let mut it = data.chunks_exact(2);
    for c in &mut it {
        let a = c[0];
        let b = c[1];
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
        if b < mn1 { mn1 = b; }
        if b > mx1 { mx1 = b; }
    }
    for &a in it.remainder() {
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
    }
    let mn = if mn1 < mn0 { mn1 } else { mn0 };
    let mx = if mx1 > mx0 { mx1 } else { mx0 };
    let mut scale = (B - 1) as f64 / (mx - mn);
    if !(scale < 1e300) {
        scale = 0.0;
    }
    let off = 4503599627370496.0 - mn * scale;
    let z = data[0].to_bits() as u32;
    let mut counts = [z; B];
    for &x in data.iter() {
        let k = (x * scale + off).to_bits() as usize & (B - 1);
        counts[k] = counts[k].wrapping_add(1);
    }
    let mut sum = 0u32;
    let mut sq = 0u64;
    for c in counts.iter_mut() {
        let cnt = c.wrapping_sub(z);
        *c = sum;
        sum = sum.wrapping_add(cnt);
        sq += cnt as u64 * cnt as u64;
    }
    // Skewed keys (clustered buckets) would make the insertion pass quadratic-ish.
    if sq > 8 * n as u64 {
        return false;
    }
    for &x in data.iter() {
        let k = (x * scale + off).to_bits() as usize & (B - 1);
        let d = counts[k] as usize * 8;
        counts[k] = counts[k].wrapping_add(1);
        sb[d..d + 8].copy_from_slice(&x.to_bits().to_le_bytes());
    }
    for (d, c) in data.iter_mut().zip(sb.chunks_exact(8)) {
        *d = f64::from_bits(u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]));
    }
    let mut lastk = i64::MIN;
    for i in 0..n {
        let x = data[i];
        let xk = fkey(x.to_bits());
        if xk >= lastk {
            lastk = xk;
        } else {
            let mut j = i;
            while j > 0 && xk < fkey(data[j - 1].to_bits()) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
        }
    }
    true
}

// Blocked plain-f64 comparisons vectorize; the sign-bit OR rejects the one
// pair plain comparison accepts but total order does not (+0.0 then -0.0
// ascending, or -0.0 then +0.0 descending). NaNs fail and take the slow path.
#[inline(always)]
fn fo_pair<const DESC: bool>(x: f64, y: f64) -> (bool, u64) {
    if DESC {
        (x >= y, x.to_bits() & !y.to_bits())
    } else {
        (x <= y, y.to_bits() & !x.to_bits())
    }
}

fn fo_run<const DESC: bool>(data: &[f64]) -> bool {
    let mut start = 0;
    while start + 64 < data.len() {
        let block = &data[start..start + 65];
        let mut ok = true;
        let mut sign = 0u64;
        for i in 0..64 {
            let (o, s) = fo_pair::<DESC>(block[i], block[i + 1]);
            ok &= o;
            sign |= s;
        }
        if !ok || sign >> 63 != 0 {
            return false;
        }
        start += 64;
    }
    data[start..].windows(2).all(|w| {
        let (o, s) = fo_pair::<DESC>(w[0], w[1]);
        o && s >> 63 == 0
    })
}

fn fo_ordered(data: &mut [f64]) -> bool {
    if fo_run::<false>(data) {
        return true;
    }
    if fo_run::<true>(data) {
        data.reverse();
        return true;
    }
    false
}

/// Nearly sorted inputs keep far-apart samples ordered; concatenated runs
/// (sawtooth, sorted runs) show descents across their boundaries.
#[inline(never)]
fn far_ordered(data: &[f64]) -> bool {
    let n = data.len();
    let gap = n / 64;
    if gap == 0 {
        return true;
    }
    let step = (n - gap) / 32;
    let mut ok = true;
    for q in 0..32 {
        let p = q * step;
        ok &= !data[p].total_cmp(&data[p + gap]).is_gt();
    }
    ok
}

/// Keys forming a permutation of evenly spaced values map to distinct integer slots.
/// Gate: the smallest gap among the first 64 keys (all distinct) as the step, sampled
/// keys at integer multiples of it spanning at least half the slots. Then one validating
/// pass (offset range, collision bitmap, min/max offset) that moves nothing, and an
/// in-place cycle placement. Monotone multiply-add + n distinct slots spanning exactly
/// n values = sorted.
#[inline(never)]
fn arith_place_big(data: &mut [f64]) -> bool {
    const M: f64 = 4503599627370496.0;
    const M15: f64 = 6755399441055744.0;
    let n = data.len();
    if n < 4096 || n > 131072 {
        return false;
    }
    let mut c = f64::INFINITY;
    for w in data[..64].windows(2) {
        let d = w[1] - w[0];
        if !(d != 0.0) {
            return false;
        }
        if d > 0.0 && d < c {
            c = d;
        }
    }
    if !(c < f64::INFINITY) {
        return false;
    }
    let inv = 1.0 / c;
    let b0 = data[0];
    let step = n / 16;
    let mut lo = 0.0f64;
    let mut hi = 0.0f64;
    let mut i = 1;
    while i < 16 {
        let t = (data[i * step] - b0) * inv;
        let d = t - ((t + M) - M);
        if !(d < 1e-3 && d > -1e-3) {
            return false;
        }
        if t < lo { lo = t; }
        if t > hi { hi = t; }
        i += 1;
    }
    if !(hi - lo > (n - n / 4) as f64) {
        return false;
    }
    let off = M15 + n as f64 - b0 * inv;
    let base = M15.to_bits();
    let lim = 2 * n as u64;
    let mut bits = [0u64; 4096];
    let mut kmin = u64::MAX;
    let mut kmax = 0u64;
    for &x in data.iter() {
        let k = (x * inv + off).to_bits().wrapping_sub(base);
        if k >= lim {
            return false;
        }
        let m = 1u64 << (k & 63);
        let w = &mut bits[(k >> 6) as usize];
        if *w & m != 0 {
            return false;
        }
        *w |= m;
        if k < kmin { kmin = k; }
        if k > kmax { kmax = k; }
    }
    if kmax - kmin != (n - 1) as u64 {
        return false;
    }
    let base = base + kmin;
    for i in 0..n {
        loop {
            let x = data[i];
            let k = (x * inv + off).to_bits().wrapping_sub(base) as usize;
            if k == i {
                break;
            }
            data[i] = data[k];
            data[k] = x;
        }
    }
    true
}

/// Ascending runs that all repeat the first run (the last may be a prefix of it):
/// the merge writes each first-run key once per run that contains it. Verified
/// bitwise, then expanded in place from the back (output start of key p is at least
/// p, so unread keys are never overwritten).
#[inline(never)]
fn repeated_runs_f(data: &mut [f64], bounds: &[usize]) -> bool {
    let runs = bounds.len() - 1;
    let n = data.len();
    let len = bounds[1];
    if runs < 2 || len == 0 {
        return false;
    }
    for r in 1..runs {
        if bounds[r] != r * len {
            return false;
        }
    }
    let last = n - bounds[runs - 1];
    if last > len {
        return false;
    }
    let (head, rest) = data.split_at(len);
    for c in rest.chunks(len) {
        if c.iter().zip(head.iter()).any(|(a, b)| a.to_bits() != b.to_bits()) {
            return false;
        }
    }
    // Keys p < last appear `runs` times, the rest `runs - 1` times.
    let full = runs;
    let mut p = len;
    while p > 0 {
        p -= 1;
        let v = data[p];
        let (start, cnt) = if p < last {
            (p * full, full)
        } else {
            (last * full + (p - last) * (full - 1), full - 1)
        };
        for o in data[start..start + cnt].iter_mut() {
            *o = v;
        }
    }
    true
}

/// Inputs made of r <= 16 copies of one ascending run (the last may be cut short):
/// probe the r candidate periods ceil(n / r) at their boundary (descent onto a copy
/// of the first key), check the first run ascends, then `repeated_runs_f` verifies
/// every copy and expands in place.
#[inline(never)]
fn repeated_scan_f(data: &mut [f64]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let first = data[0].to_bits();
    let mut len = 0;
    // Shortest candidate period first: a multiple of the true period also lands
    // on a copy of the first key but its first "run" does not ascend.
    for r in (2..=16).rev() {
        let l = (n + r - 1) / r;
        if data[l].to_bits() == first && data[l].total_cmp(&data[l - 1]).is_lt() {
            len = l;
            break;
        }
    }
    if len == 0 || data[..len].windows(2).any(|p| p[1].total_cmp(&p[0]).is_lt()) {
        return false;
    }
    let mut bounds = [0usize; 18];
    let mut runs = 0;
    let mut s = 0;
    while s < n {
        bounds[runs] = s;
        runs += 1;
        s = (s + len).min(n);
    }
    bounds[runs] = n;
    repeated_runs_f(data, &bounds[..runs + 1])
}

/// Inputs with at most FEW_MAX distinct bit patterns are counted in a stack
/// hash table, the distinct keys are ordered by `total_cmp`, and the slice is
/// rewritten from the counts. Equal keys are bitwise identical, so the result
/// is exactly the sorted input. Returns false (input untouched) as soon as
/// the table would exceed its load limit.
#[inline(never)]
fn few_unique_f(data: &mut [f64]) -> bool {
    const BITS: u32 = 10;
    const CAP: usize = 1 << BITS;
    const FEW_MAX: usize = CAP * 3 / 4;
    const FEW_DEFER: usize = 0;
    let n = data.len();
    if n < 4096 {
        return false;
    }
    if !few_prefix_f(&data[..512]) {
        return false;
    }
    let mut keys = [0u64; CAP];
    let mut counts = [0u32; CAP];
    let mut distinct = 0usize;
    let warm = 2048;
    for &x in data[..warm].iter() {
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = counts[h];
            if c == 0 {
                if distinct == FEW_MAX {
                    return false;
                }
                distinct += 1;
                keys[h] = b;
                counts[h] = 1;
                break;
            }
            if keys[h] == b {
                if c == u32::MAX {
                    return false;
                }
                counts[h] = c + 1;
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    if distinct <= FEW_DEFER {
        return false;
    }
    for &x in data[warm..].iter() {
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = counts[h];
            if c == 0 {
                if distinct == FEW_MAX {
                    return false;
                }
                distinct += 1;
                keys[h] = b;
                counts[h] = 1;
                break;
            }
            if keys[h] == b {
                if c == u32::MAX {
                    return false;
                }
                counts[h] = c + 1;
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    finish_few_f(data, &mut keys, &mut counts);
    true
}

/// Orders the distinct keys (unused slots have count 0 and are dropped) and
/// rewrites `data` from the counts.
fn finish_few_f(data: &mut [f64], keys: &mut [u64], counts: &mut [u32]) {
    let cap = keys.len();
    // Compact occupied slots to the front.
    let mut m = 0;
    for i in 0..cap {
        if counts[i] != 0 {
            keys[m] = keys[i];
            counts[m] = counts[i];
            m += 1;
        }
    }
    // Heapsort the m distinct keys (with their counts) by total order.
    #[inline(always)]
    fn ord(b: u64) -> u64 {
        // Monotone map of total_cmp order onto unsigned order.
        if b >> 63 == 1 { !b } else { b | (1 << 63) }
    }
    for i in 0..m {
        keys[i] = ord(keys[i]);
    }
    let (k, c) = (&mut keys[..m], &mut counts[..m]);
    let sift = |k: &mut [u64], c: &mut [u32], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && k[child] < k[child + 1] {
            child += 1;
        }
        if k[root] >= k[child] {
            break;
        }
        k.swap(root, child);
        c.swap(root, child);
        root = child;
    };
    for i in (0..m / 2).rev() {
        sift(k, c, i, m);
    }
    for end in (1..m).rev() {
        k.swap(0, end);
        c.swap(0, end);
        sift(k, c, 0, end);
    }
    let mut pos = 0;
    for i in 0..m {
        let o = k[i];
        let b = if o >> 63 == 1 { o & !(1 << 63) } else { !o };
        let v = f64::from_bits(b);
        let cnt = c[i] as usize;
        for slot in &mut data[pos..pos + cnt] {
            *slot = v;
        }
        pos += cnt;
    }
}

/// Cheap pre-check: a sample with almost no repeated keys cannot come from an
/// input with at most a few thousand distinct values.
#[inline(never)]
fn few_prefix_f(sample: &[f64]) -> bool {
    const PB: u32 = 10;
    const PC: usize = 1 << PB;
    let mut keys = [0u64; PC];
    let mut used = [false; PC];
    let mut distinct = 0usize;
    for &x in sample {
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - PB)) as usize;
        loop {
            if !used[h] {
                used[h] = true;
                keys[h] = b;
                distinct += 1;
                break;
            }
            if keys[h] == b {
                break;
            }
            h = (h + 1) & (PC - 1);
        }
    }
    distinct * 40 <= sample.len() * 39
}

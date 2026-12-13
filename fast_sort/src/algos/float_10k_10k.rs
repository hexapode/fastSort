//! n in 33..=1280 (after ordered and small-alphabet probes): 1024-bucket linear-interpolation
//! scatter of total-order keys into a stack buffer, SWAR u16 prefix sum, key insertion pass.
//! In-place MSD radix sort over reversible IEEE-754 total-order keys.
//! Bounded counting/insertion probes, run merging through caller scratch,
//! and allocation-free radix partitioning with bounded task storage.

#[inline(never)]
fn sort_float_10k_10k_nfu(data: &mut [f64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_float_10k_10k) {
        return;
    }
    if data.len() < 2 {
        return;
    }
    if ordered_check(data) {
        return;
    }
    if data.len() >= 256 && data.len() <= u32::MAX as usize && count_small_alphabet(data) {
        return;
    }
    if natural_runs_f::<1280, 4>(data) {
        return;
    }
    if data.len() > 32 && data.len() <= 1280 {
        bucket_sort(data);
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
    if !rough_tail && !descending_tail && prefix_sorted && partial_insertion(data, data.len() / 2) {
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
    let merged = split == 0
        && !rough_tail
        && scratch.len() >= 1024
        && natural_merge_keys(data, scratch);
    if !merged {
        let diff = if split == 0 {
            different
        } else {
            let first = data[split].to_bits();
            data[split..]
                .iter()
                .fold(0, |diff, x| diff | (x.to_bits() ^ first))
        };
        let tail = &mut data[split..];
        // Wide mixed-sign ranges benefit from sequential scratch passes;
        // clustered single-sign keys retain adaptive most-significant digits.
        if tail.len() >= 512 && tail.len() <= scratch.len() / 8
            && tail.len() <= u32::MAX as usize && diff >> 63 != 0
        {
            buffered_radix(tail, scratch, diff);
        } else {
            radix(tail, diff);
        }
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

#[inline(always)]
fn radix(data: &mut [f64], different: u64) {
    // Overflow falls back to bounded-space heapsort for that bucket.
    let mut pending = [(0usize, 0usize, 0u64); 512];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let mut counts = [0usize; 256];
    let mut next = [0usize; 256];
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
        let bits = (usize::BITS - data.len().leading_zeros())
            .saturating_sub(3)
            .clamp(2, 8);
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
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 56) as usize
}

#[inline(always)]
fn count_small_alphabet(data: &mut [f64]) -> bool {
    // The caller bounds n by u32::MAX. Exceeding either dictionary capacity or
    // the probe limit aborts before any input is changed.
    let mut keys = [0u64; 256];
    let mut counts = [0u32; 256];
    let mut ordered = [0u64; 64];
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
            slot = (slot + 1) & 255;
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
            slot = (slot + 1) & 255;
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
    let capacity = scratch.len() / 8;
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
    let mut counts = [[0u32; 256]; 8];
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
            let old = *count;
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

/// Linear-interpolation bucket scatter through a stack buffer, then a total_cmp-key
/// insertion pass (always correct: buckets only need to be roughly monotone).
#[inline(never)]
fn bucket_sort(data: &mut [f64]) {
    const B: usize = 1024;
    const CAP: usize = 1280;
    let n = data.len();
    debug_assert!(n <= CAP);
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
    if arith_place::<1280>(data, mn, mx) {
        return;
    }
    let mut scale = (B - 1) as f64 / (mx - mn);
    if !(scale < 1e300) {
        scale = 0.0;
    }
    let off = 4503599627370496.0 - mn * scale;
    let mut counts = [0u16; B];
    for &x in data.iter() {
        let k = (x * scale + off).to_bits() as usize & (B - 1);
        counts[k] += 1;
    }
    let mut base = 0u64;
    for c in counts.chunks_exact_mut(4) {
        let w = (c[0] as u64) | (c[1] as u64) << 16 | (c[2] as u64) << 32 | (c[3] as u64) << 48;
        let p = w.wrapping_mul(0x0001_0001_0001_0001);
        let ex = (p - w).wrapping_add(base.wrapping_mul(0x0001_0001_0001_0001));
        base += p >> 48;
        c[0] = ex as u16;
        c[1] = (ex >> 16) as u16;
        c[2] = (ex >> 32) as u16;
        c[3] = (ex >> 48) as u16;
    }
    let mut buf = [fkey(data[0].to_bits()); CAP];
    for &x in data.iter() {
        let k = (x * scale + off).to_bits() as usize & (B - 1);
        let d = counts[k];
        counts[k] = d.wrapping_add(1);
        buf[d as usize] = fkey(x.to_bits());
    }
    let buf = &mut buf[..n];
    // Crowded buckets (clustered inputs) would make the final insertion pass
    // quadratic: sort each of them first, the pass then only fixes tiny buckets.
    let mut start = 0usize;
    for &e in counts.iter() {
        let end = e as usize;
        if end > start + 24 {
            bq_quicksort(&mut buf[start..end]);
        }
        if end > start {
            start = end;
        }
    }
    let mut lastk = i64::MIN;
    for i in 0..n {
        let xk = buf[i];
        if xk >= lastk {
            lastk = xk;
        } else {
            let mut j = i;
            while j > 0 && xk < buf[j - 1] {
                buf[j] = buf[j - 1];
                j -= 1;
            }
            buf[j] = xk;
        }
    }
    for (d, &k) in data.iter_mut().zip(buf.iter()) {
        *d = f64::from_bits(fkey(k as u64) as u64);
    }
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
    while start + 16 < data.len() {
        let block = &data[start..start + 17];
        let mut ok = true;
        let mut sign = 0u64;
        for i in 0..16 {
            let (o, s) = fo_pair::<DESC>(block[i], block[i + 1]);
            ok &= o;
            sign |= s;
        }
        if !ok || sign >> 63 != 0 {
            return false;
        }
        start += 16;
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

#[inline(always)]
fn rkey(x: f64) -> u64 {
    let bits = x.to_bits();
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn rdec(k: u64) -> f64 {
    // Inverse of rkey: keys with the top bit set were non-negative.
    f64::from_bits(k ^ ((((k as i64) >> 63) as u64 ^ u64::MAX) | (1u64 << 63)))
}

/// Few natural runs (organ pipe, sawtooth, sorted runs) or a sorted prefix
/// with a short unsorted tail.
#[inline(never)]
fn natural_runs_f<const CAP: usize, const MAXR: usize>(data: &mut [f64]) -> bool {
    let n = data.len();
    if n > CAP || n < 64 {
        return false;
    }
    let mut bounds = [0usize; 17];
    let mut desc = 0u32;
    let mut runs = 0;
    let mut s = 0;
    while s < n {
        if runs == MAXR {
            // Many runs: only worth it as a sorted prefix plus a short tail.
            if desc & 1 == 0 && bounds[1] * 4 >= n * 3 {
                let tail_from = bounds[1];
                bucket_sort(&mut data[tail_from..]);
                tail_merge_f::<CAP>(data, tail_from);
                return true;
            }
            return false;
        }
        let mut e = s + 1;
        let mut prev = rkey(data[s]);
        if e < n && rkey(data[e]) < prev {
            while e < n {
                let k = rkey(data[e]);
                if k >= prev {
                    break;
                }
                prev = k;
                e += 1;
            }
            desc |= 1 << runs;
        } else {
            while e < n {
                let k = rkey(data[e]);
                if k < prev {
                    break;
                }
                prev = k;
                e += 1;
            }
        }
        bounds[runs] = s;
        runs += 1;
        s = e;
        if runs == 1 && e < 64 {
            return false;
        }
    }
    bounds[runs] = n;
    if desc == 0 && repeated_runs_f(data, &bounds[..runs + 1]) {
        return true;
    }
    merge_runs_f::<CAP>(data, &bounds[..runs + 1], desc);
    true
}

/// Backward merge of a sorted tail into the sorted prefix (own frame so its
/// buffer never coexists with the tail sort's).
#[inline(never)]
fn tail_merge_f<const CAP: usize>(data: &mut [f64], tail_from: usize) {
    let n = data.len();
    let z = data[0];
    let mut tb = [z; CAP];
    let t = n - tail_from;
    for (d, &x) in tb[..t].iter_mut().zip(data[tail_from..].iter()) {
        *d = x;
    }
    let mut i = tail_from;
    let mut j = t;
    while j > 0 {
        let b = tb[j - 1];
        let kb = rkey(b);
        while i > 0 && rkey(data[i - 1]) > kb {
            data[i + j - 1] = data[i - 1];
            i -= 1;
        }
        data[i + j - 1] = b;
        j -= 1;
        if i == 0 {
            break;
        }
    }
    for q in 0..j {
        data[q] = tb[q];
    }
}

#[inline(always)]
fn nr_merge(src: &[f64], dst: &mut [f64], lo: usize, mid: usize, hi: usize) {
    let l = &src[lo..mid];
    let r = &src[mid..hi];
    let out = &mut dst[lo..hi];
    let mut i = 0;
    let mut j = 0;
    let mut k = 0;
    while i < l.len() && j < r.len() {
        let a = l[i].to_bits();
        let b = r[j].to_bits();
        let tb = b < a;
        // Mask select keeps this a data dependency instead of a branch.
        let m = (tb as u64).wrapping_neg();
        out[k] = f64::from_bits((b & m) | (a & !m));
        j += tb as usize;
        i += 1 - tb as usize;
        k += 1;
    }
    while i < l.len() {
        out[k] = l[i];
        i += 1;
        k += 1;
    }
    while j < r.len() {
        out[k] = r[j];
        j += 1;
        k += 1;
    }
}

#[inline(never)]
fn merge_runs_f<const CAP: usize>(data: &mut [f64], bounds: &[usize], desc: u32) {
    let n = data.len();
    let runs = bounds.len() - 1;
    let z = data[0];
    let mut buf = [z; CAP];
    let buf = &mut buf[..n];
    // Encode keys (as raw bits) into `buf`, reversing descending runs.
    for r in 0..runs {
        let (lo, hi) = (bounds[r], bounds[r + 1]);
        if desc >> r & 1 != 0 {
            for (d, &x) in buf[lo..hi].iter_mut().zip(data[lo..hi].iter().rev()) {
                *d = f64::from_bits(rkey(x));
            }
        } else {
            for (d, &x) in buf[lo..hi].iter_mut().zip(data[lo..hi].iter()) {
                *d = f64::from_bits(rkey(x));
            }
        }
    }
    let mut in_buf = true;
    let mut width = 1;
    while width < runs {
        let mut r = 0;
        while r < runs {
            let lo = bounds[r];
            let mid = bounds[(r + width).min(runs)];
            let hi = bounds[(r + 2 * width).min(runs)];
            if in_buf {
                nr_merge(buf, data, lo, mid, hi);
            } else {
                nr_merge(data, buf, lo, mid, hi);
            }
            r += 2 * width;
        }
        in_buf = !in_buf;
        width *= 2;
    }
    if in_buf {
        for (d, &k) in data.iter_mut().zip(buf.iter()) {
            *d = rdec(k.to_bits());
        }
    } else {
        for d in data.iter_mut() {
            *d = rdec(d.to_bits());
        }
    }
}

/// Keys forming a permutation of evenly spaced values interpolate (over min..max in
/// n - 1 steps) to distinct integer slots. Validate every slot first (range, exponent,
/// bitmap for collisions) without moving anything, then cycle each key into its slot.
/// Monotone multiply-add + injective slots means the placement is a sort.
#[inline(never)]
fn arith_place<const CAP: usize>(data: &mut [f64], mn: f64, mx: f64) -> bool {
    const M: f64 = 4503599627370496.0;
    let n = data.len();
    if n > CAP || n < 64 || !(mx > mn) {
        return false;
    }
    let ps = (n - 1) as f64 / (mx - mn);
    let step = n / 16;
    let mut i = 0;
    while i < 16 {
        let t = (data[i * step] - mn) * ps;
        let d = t - ((t + M) - M);
        if !(d < 1e-3 && d > -1e-3) {
            return false;
        }
        i += 1;
    }
    let off = M - mn * ps;
    let mut slots = [0u16; CAP];
    let mut bits = [0u64; 1024];
    if n > 65536 {
        return false;
    }
    for (s, &x) in slots.iter_mut().zip(data.iter()) {
        let b = (x * ps + off).to_bits();
        let k = (b & 0xF_FFFF_FFFF_FFFF) as usize;
        if k >= n || b >> 52 != 0x433 {
            return false;
        }
        let m = 1u64 << (k & 63);
        let w = &mut bits[k >> 6];
        if *w & m != 0 {
            return false;
        }
        *w |= m;
        *s = k as u16;
    }
    let slots = &mut slots[..n];
    for i in 0..n {
        let mut k = slots[i] as usize;
        while k != i {
            let x = data[i];
            data[i] = data[k];
            data[k] = x;
            let nk = slots[k] as usize;
            slots[k] = k as u16;
            k = nk;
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

fn bq_qs_median3(v: &[i64], a: usize, b: usize, c: usize) -> usize {
    let x = v[a] < v[b];
    let y = v[a] < v[c];
    if x == y {
        let z = v[b] < v[c];
        if z ^ x { c } else { b }
    } else {
        a
    }
}

fn bq_qs_median3_rec(v: &[i64], mut a: usize, mut b: usize, mut c: usize, n: usize) -> usize {
    if n * 8 >= 64 {
        let n8 = n / 8;
        a = bq_qs_median3_rec(v, a, a + n8 * 4, a + n8 * 7, n8);
        b = bq_qs_median3_rec(v, b, b + n8 * 4, b + n8 * 7, n8);
        c = bq_qs_median3_rec(v, c, c + n8 * 4, c + n8 * 7, n8);
    }
    bq_qs_median3(v, a, b, c)
}

#[inline(always)]
fn bq_choose_pivot(v: &[i64]) -> usize {
    let len = v.len();
    let l8 = len / 8;
    if len < 64 {
        bq_qs_median3(v, 0, l8 * 4, l8 * 7)
    } else {
        bq_qs_median3_rec(v, 0, l8 * 4, l8 * 7, l8)
    }
}

/// Branchless Lomuto: moves elements with `pred` to the front, returns their count.
#[inline(always)]
fn bq_partition_lt(v: &mut [i64], pivot: i64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let less = x < pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += less as usize;
    }
    lt
}

#[inline(always)]
fn bq_partition_le(v: &mut [i64], pivot: i64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let le = x <= pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += le as usize;
    }
    lt
}

#[inline(always)]
fn bq_qs_insertion(v: &mut [i64]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && x < v[j - 1] {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

fn bq_qs_heapsort(v: &mut [i64]) {
    let n = v.len();
    let sift = |v: &mut [i64], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end { break; }
        if child + 1 < end && v[child] < v[child + 1] { child += 1; }
        if v[root] >= v[child] { break; }
        v.swap(root, child);
        root = child;
    };
    for i in (0..n / 2).rev() { sift(v, i, n); }
    for end in (1..n).rev() { v.swap(0, end); sift(v, 0, end); }
}

fn bq_qs(mut v: &mut [i64], mut ancestor: Option<i64>, mut limit: u32) {
    loop {
        let n = v.len();
        if n <= 20 {
            bq_qs_insertion(v);
            return;
        }
        if limit == 0 {
            bq_qs_heapsort(v);
            return;
        }
        limit -= 1;
        let pidx = bq_choose_pivot(v);
        let pivot = v[pidx];
        v.swap(0, pidx);
        if let Some(a) = ancestor {
            if !(a < pivot) {
                let le = bq_partition_le(&mut v[1..], pivot);
                let rest = core::mem::take(&mut v);
                v = &mut rest[le + 1..];
                ancestor = None;
                continue;
            }
        }
        let mid = bq_partition_lt(&mut v[1..], pivot);
        v.swap(0, mid);
        let rest = core::mem::take(&mut v);
        let (left, right) = rest.split_at_mut(mid);
        bq_qs(left, ancestor, limit);
        ancestor = Some(pivot);
        v = &mut right[1..];
    }
}

fn bq_quicksort(v: &mut [i64]) {
    let limit = 2 * (usize::BITS - v.len().leading_zeros());
    bq_qs(v, None, limit);
}

#[inline(always)]
fn brp_key(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ (((b as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn brp_ins(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && brp_key(v[j - 1]) > brp_key(x) {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

/// One block repeated r (2..=16) times with a few changed elements: sort only
/// the first block, then expand it in place (backward) with the short leftover
/// tail and the exceptions. Anything else bails after a few sampled compares.
#[cold]
#[inline(never)]
fn brp_try(data: &mut [f64], scratch: &mut [u8], body: fn(&mut [f64], &mut [u8])) -> bool {
    let n = data.len();
    if n < 1024 {
        return false;
    }
    let mut b = 0usize;
    let mut r = 16usize;
    while r >= 2 {
        let bb = n / r;
        let step = bb / 8;
        let mut ok = true;
        for k in 0..8 {
            let i = k * step + 3;
            let x = data[i];
            if x.to_bits() != data[i + bb].to_bits() || x.to_bits() != data[i + (r - 1) * bb].to_bits() {
                ok = false;
                break;
            }
        }
        if ok {
            b = bb;
            break;
        }
        r -= 1;
    }
    if b == 0 {
        return false;
    }
    let q = n / b;
    let rem = n - q * b;
    if rem > 16 {
        return false;
    }
    let mut xp = [0f64; 8];
    let mut ex = [0f64; 24];
    let mut m = 0usize;
    for c in 1..=q {
        let lo = c * b;
        let hi = (lo + b).min(n);
        let len = hi - lo;
        let (a, rest) = data.split_at(lo);
        let mut off = 0usize;
        while off < len {
            let e = (off + 4096).min(len);
            let src = &a[off..e];
            let dst = &rest[off..e];
            if !src.iter().zip(dst.iter()).all(|(x, y)| x.to_bits() == y.to_bits()) {
                for (k, (&x, &y)) in dst.iter().zip(src.iter()).enumerate() {
                    if x.to_bits() != y.to_bits() {
                        if m == 8 {
                            return false;
                        }
                        let _ = k;
                        xp[m] = y;
                        ex[m] = x;
                        m += 1;
                    }
                }
            }
            off = e;
        }
    }
    // One removal per distinct value keeps every expanded count >= 1.
    for i in 0..m {
        for j in 0..i {
            if xp[i].to_bits() == xp[j].to_bits() {
                return false;
            }
        }
    }
    ex[m..m + rem].copy_from_slice(&data[..rem]);
    let ne0 = m + rem;
    body(&mut data[..b], scratch);
    brp_ins(&mut xp[..m]);
    brp_ins(&mut ex[..ne0]);
    let hn = b.min(16);
    let mut head = [0f64; 16];
    head[..hn].copy_from_slice(&data[..hn]);
    let mut w = n;
    let mut ne = ne0;
    let mut np = m;
    let mut i = b;
    while i > 0 {
        i -= 1;
        let s = if i < 16 { head[i] } else { data[i] };
        let ks = brp_key(s);
        while ne > 0 && brp_key(ex[ne - 1]) > ks {
            ne -= 1;
            w -= 1;
            data[w] = ex[ne];
        }
        let mut c = q;
        if ne > 0 && brp_key(ex[ne - 1]) == ks {
            ne -= 1;
            c += 1;
        }
        if np > 0 && brp_key(xp[np - 1]) == ks {
            np -= 1;
            c -= 1;
        }
        w -= c;
        data[w..w + c].fill(s);
    }
    while ne > 0 {
        ne -= 1;
        w -= 1;
        data[w] = ex[ne];
    }
    true
}

pub fn sort_float_10k_10k(data: &mut [f64], scratch: &mut [u8]) {
    if nfu_try(data, scratch, sort_float_10k_10k_nfu) {
        return;
    }
    sort_float_10k_10k_nfu(data, scratch);
}

#[inline(always)]
fn nfu_enc(bits: u64) -> u64 {
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn nfu_dec(key: u64) -> u64 {
    key ^ ((key >> 63).wrapping_sub(1) | (1u64 << 63))
}

/// Few distinct keys followed by a short tail of fresh values: count the
/// prefix in a tiny hash table (read-only until it is known to apply), sort
/// only the tail, then merge the counted keys with it.
fn nfu_try(data: &mut [f64], scratch: &mut [u8], body: fn(&mut [f64], &mut [u8])) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let mut keys = [0u64; 128];
    let mut cnt = [0usize; 128];
    let mut used = 0usize;
    let mut p = n;
    let mut last_k = nfu_enc(data[0].to_bits());
    let mut last_s = usize::MAX;
    // Cheap gates first: a head of few keys, and a tail of fresh ones.
    for (i, x) in data[..4096].iter().enumerate() {
        let k = nfu_enc(x.to_bits());
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        while cnt[s] != 0 && keys[s] != k {
            s = (s + 1) & 127;
        }
        if cnt[s] == 0 {
            if used == 64 {
                return false;
            }
            keys[s] = k;
            used += 1;
        }
        cnt[s] += 1;
        if i == 4095 {
            last_k = k;
            last_s = s;
        }
    }
    let mut fresh = 0;
    for x in data[n - 16..].iter() {
        let k = nfu_enc(x.to_bits());
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        while cnt[s] != 0 && keys[s] != k {
            s = (s + 1) & 127;
        }
        fresh += (cnt[s] == 0) as usize;
    }
    if fresh < 8 {
        return false;
    }
    'scan: for i in 4096..n {
        let k = nfu_enc(data[i].to_bits());
        if k == last_k && last_s != usize::MAX {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 64 {
                    p = i;
                    break 'scan;
                }
                keys[s] = k;
                cnt[s] = 1;
                used += 1;
                break;
            }
            if keys[s] == k {
                cnt[s] += 1;
                break;
            }
            s = (s + 1) & 127;
        }
        last_k = k;
        last_s = s;
    }
    // No tail: the file's own few-unique path is faster. Long tail: not this shape.
    if p == n || p < n - n / 8 {
        return false;
    }
    let mut uk = [0u64; 64];
    let mut uc = [0usize; 64];
    let mut m = 0usize;
    for s in 0..128 {
        if cnt[s] != 0 {
            let (k, c) = (keys[s], cnt[s]);
            let mut j = m;
            while j > 0 && uk[j - 1] > k {
                uk[j] = uk[j - 1];
                uc[j] = uc[j - 1];
                j -= 1;
            }
            uk[j] = k;
            uc[j] = c;
            m += 1;
        }
    }
    body(&mut data[p..], scratch);
    // The counted prefix is free space now: merge forward, the write cursor
    // never passes the tail read cursor (placed prefix keys <= p).
    let mut w = 0usize;
    let mut t = p;
    for j in 0..m {
        let k = uk[j];
        while t < n && nfu_enc(data[t].to_bits()) < k {
            data[w] = data[t];
            w += 1;
            t += 1;
        }
        let c = uc[j];
        data[w..w + c].fill(f64::from_bits(nfu_dec(k)));
        w += c;
    }
    true
}

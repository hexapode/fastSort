//! In-place MSD radix sort over reversible IEEE-754 total-order keys.
//! Bounded counting/insertion probes, run merging through caller scratch,
//! and allocation-free radix partitioning with bounded task storage.

#[inline(never)]
fn sort_float_10g_10g_body(data: &mut [f64], scratch: &mut [u8]) {
    if arith_place_scale(data) {
        return;
    }
    if data.len() >= 65536 && rm_runs(data, scratch) {
        return;
    }
    sort_float_10g_10g_inner(data, scratch);
}

#[inline(never)]
fn sort_float_10g_10g_inner(data: &mut [f64], scratch: &mut [u8]) {
    if data.len() < 2 {
        return;
    }
    if data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_gt()) {
        return;
    }
    if data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_lt()) {
        data.reverse();
        return;
    }
    if data.len() >= 4096 && data.len() <= u32::MAX as usize
        && if scratch.len() >= 65536 * 12 {
            count_scratch_alphabet(data, scratch)
        } else {
            count_small_alphabet(data)
        }
    {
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
    // Evenly spaced keys in nearly ascending order can be placed directly.
    if data.len() >= 4096 && sampled_ascending(data) && place_interpolated(data) {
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
        let tail = &mut data[split..];
        if tail.len() >= 65536 && sample_has_dups_keys(tail) {
            quicksort_keys(tail);
        } else {
            radix(tail, diff, scratch);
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
fn radix(data: &mut [f64], different: u64, scratch: &mut [u8]) {
    // Overflow falls back to bounded-space heapsort for that bucket.
    let mut pending = [(0usize, 0usize, 0u64); 4096];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let mut counts = [0usize; 2048];
    let mut next = [0usize; 2048];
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
        if data.len() <= scratch.len() / 8 && data.len() <= u32::MAX as usize {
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
    let mut keys = [0u64; 8192];
    let mut counts = [0u32; 8192];
    let mut ordered = [0u64; 2048];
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

// A large caller-owned dictionary covers sqrt(n) alphabets without increasing
// stack use. Input is unchanged until the entire counting pass succeeds.
#[inline(never)]
fn count_scratch_alphabet(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let (keys, rest) = scratch.split_at_mut(65536 * 8);
    let counts = &mut rest[..65536 * 4];
    counts.fill(0);
    let mut distinct = 0usize;
    for value in data.iter() {
        let key = encode(value.to_bits());
        let mut slot = large_hash(key);
        let mut probes = 0;
        loop {
            let count = u32::from_ne_bytes(counts[slot*4..slot*4+4].try_into().unwrap());
            if count == 0 {
                if distinct == 16384 { return false; }
                distinct += 1;
                keys[slot*8..slot*8+8].copy_from_slice(&key.to_ne_bytes());
                counts[slot*4..slot*4+4].copy_from_slice(&1u32.to_ne_bytes());
                break;
            }
            if read_key(keys, slot) == key {
                counts[slot*4..slot*4+4].copy_from_slice(&(count+1).to_ne_bytes());
                break;
            }
            probes += 1;
            if probes > 32 { return false; }
            slot = (slot+1) & 65535;
        }
    }
    let mut used = 0;
    for slot in 0..65536 {
        if u32::from_ne_bytes(counts[slot*4..slot*4+4].try_into().unwrap()) != 0 {
            data[used] = f64::from_bits(read_key(keys, slot));
            used += 1;
        }
    }
    heap_keys(&mut data[..used]);
    // Expanding from the end cannot overwrite an unread distinct key: each
    // remaining key contributes at least one element to the remaining output.
    let mut end = data.len();
    for i in (0..used).rev() {
        let key = data[i].to_bits();
        let mut slot = large_hash(key);
        while read_key(keys, slot) != key { slot = (slot+1) & 65535; }
        let count = u32::from_ne_bytes(counts[slot*4..slot*4+4].try_into().unwrap()) as usize;
        let start = end-count;
        data[start..end].fill(f64::from_bits(unsortable(key)));
        end = start;
    }
    true
}
#[inline(always)]
fn large_hash(key: u64) -> usize {
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 48) as usize
}

#[inline(always)]
fn sampled_ascending(data: &[f64]) -> bool {
    let last = data.len() - 1;
    let mut prev = data[0];
    let mut ascending = 0;
    for j in 1..64 {
        let v = data[j * last / 63];
        ascending += (prev < v) as usize;
        prev = v;
    }
    ascending >= 44
}

// Place each key at its interpolated rank when the keys are an evenly spaced
// set. A collision or out-of-range rank aborts (the multiset is unchanged);
// success still requires a final ordered scan, so correctness never depends
// on the spacing guess.
#[inline(never)]
fn place_interpolated(data: &mut [f64]) -> bool {
    let n = data.len();
    let mut min = data[0];
    let mut max = data[0];
    for &x in data.iter() {
        if x.is_nan() {
            return false;
        }
        min = if x < min { x } else { min };
        max = if x > max { x } else { max };
    }
    if !(max > min) || !min.is_finite() || !max.is_finite() {
        return false;
    }
    let top = (n - 1) as f64;
    let scale = top / (max - min);
    if !scale.is_finite() {
        return false;
    }
    let rank = |v: f64| -> usize {
        let t = (v - min) * scale;
        let r = (t + 0.5) as usize;
        // Off-grid keys are not evenly spaced: reject immediately.
        if t >= -0.25 && t < top + 0.25 && (t - r as f64).abs() < 0.001 {
            r
        } else {
            usize::MAX
        }
    };
    for i in 0..n {
        loop {
            let at = rank(data[i]);
            if at == i {
                break;
            }
            if at >= n || rank(data[at]) == at {
                return false;
            }
            data.swap(i, at);
        }
    }
    data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_gt())
}

#[inline(always)]
fn rm_key(x: f64) -> u64 {
    let b = x.to_bits();
    if b >> 63 == 1 { !b } else { b | (1u64 << 63) }
}

#[inline(always)]
fn rm_unkey(k: u64) -> f64 {
    f64::from_bits(if k >> 63 == 1 { k & !(1u64 << 63) } else { !k })
}

trait RmBuf {
    fn cap(&self) -> usize;
    fn put(&mut self, i: usize, v: u64);
    fn get(&self, i: usize) -> u64;
}

impl RmBuf for [u64] {
    #[inline(always)]
    fn cap(&self) -> usize { self.len() }
    #[inline(always)]
    fn put(&mut self, i: usize, v: u64) { self[i] = v; }
    #[inline(always)]
    fn get(&self, i: usize) -> u64 { self[i] }
}

struct RmBytes<'s>(&'s mut [u8]);

impl RmBuf for RmBytes<'_> {
    #[inline(always)]
    fn cap(&self) -> usize { self.0.len() / 8 }
    #[inline(always)]
    fn put(&mut self, i: usize, v: u64) { self.0[i * 8..i * 8 + 8].copy_from_slice(&v.to_ne_bytes()); }
    #[inline(always)]
    fn get(&self, i: usize) -> u64 { u64::from_ne_bytes(self.0[i * 8..i * 8 + 8].try_into().unwrap()) }
}

/// Inputs made of at most 16 ascending runs (sorted_runs, sawtooth) are merged
/// directly over total-order keys; anything else bails within a short prefix.
#[inline(never)]
fn rm_runs(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    // Run-structured inputs have almost no descents: any sampled descent
    // rejects organ pipes, appended tails and random data without a scan.
    let step = n / 257;
    for s in 1..257 {
        let i = s * step;
        if rm_key(data[i + 1]) < rm_key(data[i]) {
            return false;
        }
    }
    let mut ends = [0usize; 18];
    let mut runs = 0usize;
    let mut prev = rm_key(data[0]);
    for i in 1..n {
        let k = rm_key(data[i]);
        if k < prev {
            runs += 1;
            if runs > 16 {
                return false;
            }
            ends[runs] = i;
        }
        prev = k;
    }
    if runs == 0 {
        return true;
    }
    runs += 1;
    ends[runs] = n;
    let small = scratch.len() / 8 < 16384;
    if small && (1..runs).all(|r| data[ends[r]].to_bits() == data[0].to_bits()) {
        // Repeated identical runs are cheaper for the dense paths below.
        return false;
    }
    for v in data.iter_mut() {
        *v = f64::from_bits(rm_key(*v));
    }
    if !small {
        let mut buf = RmBytes(scratch);
        rm_merge_all(data, &mut ends, runs, &mut buf);
    } else {
        let mut buf = [0u64; 16384];
        rm_merge_all(data, &mut ends, runs, &mut buf[..]);
    }
    for v in data.iter_mut() {
        *v = rm_unkey(v.to_bits());
    }
    true
}

fn rm_merge_all<B: RmBuf + ?Sized>(data: &mut [f64], ends: &mut [usize; 18], mut runs: usize, buf: &mut B) {
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut lo = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            rm_merge(&mut data[lo..hi], mid - lo, buf);
            next += 1;
            ends[next] = hi;
            lo = hi;
            r += 2;
        }
        if r < runs {
            next += 1;
            ends[next] = data.len();
        }
        runs = next;
    }
}

fn rm_merge<B: RmBuf + ?Sized>(data: &mut [f64], mid: usize, buf: &mut B) {
    let cap = buf.cap();
    let mut stack = [(0usize, 0usize, 0usize); 128];
    stack[0] = (0, mid, data.len());
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, mid, hi) = stack[sp];
        if lo == mid || mid == hi || data[mid - 1].to_bits() <= data[mid].to_bits() {
            continue;
        }
        let left_len = mid - lo;
        let right_len = hi - mid;
        if left_len <= right_len && left_len <= cap {
            for i in 0..left_len {
                buf.put(i, data[lo + i].to_bits());
            }
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            if rm_irregular(buf, left_len, data, mid, hi) {
                while a < left_len && b < hi {
                    let x = buf.get(a);
                    let y = data[b].to_bits();
                    let right = y < x;
                    data[out] = f64::from_bits(if right { y } else { x });
                    b += right as usize;
                    a += (!right) as usize;
                    out += 1;
                }
            } else {
                while a < left_len && b < hi {
                    let x = buf.get(a);
                    let y = data[b].to_bits();
                    if y < x {
                        data[out] = f64::from_bits(y);
                        b += 1;
                    } else {
                        data[out] = f64::from_bits(x);
                        a += 1;
                    }
                    out += 1;
                }
            }
            while a < left_len {
                data[out] = f64::from_bits(buf.get(a));
                a += 1;
                out += 1;
            }
            continue;
        }
        if right_len <= cap {
            for i in 0..right_len {
                buf.put(i, data[mid + i].to_bits());
            }
            let mut a = mid;
            let mut b = right_len;
            let mut out = hi;
            if rm_irregular_rev(buf, right_len, data, lo, mid) {
                while a > lo && b > 0 {
                    out -= 1;
                    let x = data[a - 1].to_bits();
                    let y = buf.get(b - 1);
                    let left = x > y;
                    data[out] = f64::from_bits(if left { x } else { y });
                    a -= left as usize;
                    b -= (!left) as usize;
                }
            } else {
                while a > lo && b > 0 {
                    out -= 1;
                    let x = data[a - 1].to_bits();
                    let y = buf.get(b - 1);
                    if x > y {
                        a -= 1;
                        data[out] = f64::from_bits(x);
                    } else {
                        b -= 1;
                        data[out] = f64::from_bits(y);
                    }
                }
            }
            while b > 0 {
                out -= 1;
                b -= 1;
                data[out] = f64::from_bits(buf.get(b));
            }
            continue;
        }
        let (first, second);
        if left_len > right_len {
            first = lo + left_len / 2;
            let pivot = data[first].to_bits();
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() < pivot { a = m + 1; } else { b = m; }
            }
            second = a;
        } else {
            second = mid + right_len / 2;
            let pivot = data[second].to_bits();
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() <= pivot { a = m + 1; } else { b = m; }
            }
            first = a;
        }
        data[first..second].rotate_left(mid - first);
        let new_mid = first + (second - mid);
        if second > new_mid && hi > second {
            stack[sp] = (new_mid, second, hi);
            sp += 1;
        }
        if first > lo && new_mid > first {
            stack[sp] = (lo, first, new_mid);
            sp += 1;
        }
    }
}

/// Simulates the first merge steps: periodic take patterns (identical or
/// interleaved runs at any merge level) suit a branchy loop, irregular ones
/// a branchless loop.
#[inline(always)]
fn rm_verdict(f: &[usize; 4], steps: usize) -> bool {
    steps >= 64 && !f.iter().any(|&x| x * 8 <= steps || x * 8 >= steps * 7)
}

fn rm_irregular<B: RmBuf + ?Sized>(buf: &B, al: usize, data: &[f64], mut b: usize, hi: usize) -> bool {
    let mut a = 0;
    let mut hist = 0u32;
    let mut f = [0usize; 4];
    let mut steps = 0;
    while steps < 2048 && a < al && b < hi {
        let right = data[b].to_bits() < buf.get(a);
        let r = right as u32;
        f[0] += (r ^ (hist & 1)) as usize;
        f[1] += (r ^ ((hist >> 1) & 1)) as usize;
        f[2] += (r ^ ((hist >> 3) & 1)) as usize;
        f[3] += (r ^ ((hist >> 7) & 1)) as usize;
        hist = (hist << 1) | r;
        b += right as usize;
        a += (!right) as usize;
        steps += 1;
    }
    rm_verdict(&f, steps)
}

fn rm_irregular_rev<B: RmBuf + ?Sized>(buf: &B, mut b: usize, data: &[f64], lo: usize, mut a: usize) -> bool {
    let mut hist = 0u32;
    let mut f = [0usize; 4];
    let mut steps = 0;
    while steps < 2048 && a > lo && b > 0 {
        let left = data[a - 1].to_bits() > buf.get(b - 1);
        let r = left as u32;
        f[0] += (r ^ (hist & 1)) as usize;
        f[1] += (r ^ ((hist >> 1) & 1)) as usize;
        f[2] += (r ^ ((hist >> 3) & 1)) as usize;
        f[3] += (r ^ ((hist >> 7) & 1)) as usize;
        hist = (hist << 1) | r;
        a -= left as usize;
        b -= (!left) as usize;
        steps += 1;
    }
    rm_verdict(&f, steps)
}

/// Keys forming a permutation of evenly spaced values map to distinct integer slots.
/// Gate: the smallest gap among the first 64 keys (all distinct) as the step, sampled
/// keys at integer multiples of it spanning most of the slots. One pass then takes the
/// exact min/max and notes strict order (already sorted: done; strictly descending:
/// reverse); the span must be n - 1 steps. Finally cycle each key into its slot,
/// stopping on a duplicate (data stays a permutation of the input for the fallback).
/// Every position ends holding the key of its own slot and the slot map is monotone,
/// so a completed placement is sorted.
#[inline(never)]
fn arith_place_scale(data: &mut [f64]) -> bool {
    const M: f64 = 4503599627370496.0;
    const M15: f64 = 6755399441055744.0;
    let n = data.len();
    if n < 4096 || n > u32::MAX as usize {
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
        if d < 0.0 && -d < c {
            c = -d;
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
    if data.windows(2).all(|p| p[0] < p[1]) {
        return true;
    }
    if data.windows(2).all(|p| p[0] > p[1]) {
        data.reverse();
        return true;
    }
    let mut mn0 = data[0];
    let mut mx0 = mn0;
    let mut mn1 = mn0;
    let mut mx1 = mn0;
    let mut it = data.chunks_exact(2);
    for p in &mut it {
        let a = p[0];
        let b = p[1];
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
    if !(mx > mn) {
        return false;
    }
    let r = (mx - mn) * inv;
    if !(r > (n - 1) as f64 - 0.5 && r < (n - 1) as f64 + 0.5) {
        return false;
    }
    let off = M15 - mn * inv;
    let base = M15.to_bits();
    let lim = n as u64;
    for i in 0..n {
        loop {
            let x = data[i];
            let k = (x * inv + off).to_bits().wrapping_sub(base);
            if k as usize == i {
                break;
            }
            if k >= lim {
                return false;
            }
            let y = data[k as usize];
            if (y * inv + off).to_bits().wrapping_sub(base) == k {
                return false;
            }
            data[i] = y;
            data[k as usize] = x;
        }
    }
    true
}

/// Repeated ascending runs are expanded first; everything else takes the
/// unchanged specialist body.
#[inline(never)]
fn sort_float_10g_10g_rbody(data: &mut [f64], scratch: &mut [u8]) {
    if repeated_scan_f(data) {
        return;
    }
    if few_unique_fs(data, scratch) {
        return;
    }
    if few_unique_fz(data, scratch) {
        return;
    }
    sort_float_10g_10g_body(data, scratch);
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

#[inline(always)]
fn fs_get(t: &[u8], i: usize, w: usize) -> u64 {
    let o = i * 16 + w * 8;
    u64::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3], t[o + 4], t[o + 5], t[o + 6], t[o + 7]])
}

#[inline(always)]
fn fs_set(t: &mut [u8], i: usize, w: usize, v: u64) {
    let o = i * 16 + w * 8;
    t[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// Few distinct keys, with the hash table (16-byte key/count entries) in
/// scratch. Bails with the input untouched once the table is 3/4 full.
#[inline(never)]
fn few_unique_fs(data: &mut [f64], scratch: &mut [u8]) -> bool {
    const BITS: u32 = 15;
    const CAP: usize = 1 << BITS;
    const FEW_MAX: usize = CAP * 3 / 4;
    let n = data.len();
    if n < (1 << 20) || scratch.len() < CAP * 16 {
        return false;
    }
    if !few_prefix_f(&data[..2048]) {
        return false;
    }
    let t = &mut scratch[..CAP * 16];
    for b in t.iter_mut() {
        *b = 0;
    }
    let mut distinct = 0usize;
    for (i, &x) in data.iter().enumerate() {
        if i == 1 << 16 && distinct <= 32 {
            return false;
        }
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = fs_get(t, h, 1);
            if c == 0 {
                if distinct == FEW_MAX {
                    return false;
                }
                distinct += 1;
                fs_set(t, h, 0, b);
                fs_set(t, h, 1, 1);
                break;
            }
            if fs_get(t, h, 0) == b {
                fs_set(t, h, 1, c + 1);
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    let mut m = 0;
    for i in 0..CAP {
        let c = fs_get(t, i, 1);
        if c != 0 {
            let b = fs_get(t, i, 0);
            let o = if b >> 63 == 1 { !b } else { b | (1 << 63) };
            fs_set(t, m, 0, o);
            fs_set(t, m, 1, c);
            m += 1;
        }
    }
    let swap = |t: &mut [u8], a: usize, b: usize| {
        let (ka, ca) = (fs_get(t, a, 0), fs_get(t, a, 1));
        let (kb, cb) = (fs_get(t, b, 0), fs_get(t, b, 1));
        fs_set(t, a, 0, kb);
        fs_set(t, a, 1, cb);
        fs_set(t, b, 0, ka);
        fs_set(t, b, 1, ca);
    };
    let sift = |t: &mut [u8], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && fs_get(t, child, 0) < fs_get(t, child + 1, 0) {
            child += 1;
        }
        if fs_get(t, root, 0) >= fs_get(t, child, 0) {
            break;
        }
        swap(t, root, child);
        root = child;
    };
    for i in (0..m / 2).rev() {
        sift(t, i, m);
    }
    for end in (1..m).rev() {
        swap(t, 0, end);
        sift(t, 0, end);
    }
    let mut pos = 0;
    for i in 0..m {
        let o = fs_get(t, i, 0);
        let b = if o >> 63 == 1 { o & !(1 << 63) } else { !o };
        let v = f64::from_bits(b);
        let cnt = fs_get(t, i, 1) as usize;
        for slot in &mut data[pos..pos + cnt] {
            *slot = v;
        }
        pos += cnt;
    }
    true
}

/// Cheap pre-check: a sample with almost no repeated keys cannot come from an
/// input with at most a few thousand distinct values.
#[inline(never)]
fn few_prefix_f(sample: &[f64]) -> bool {
    const PB: u32 = 12;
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

/// Few distinct keys, with the hash table (16-byte key/count entries) in
/// scratch. Bails with the input untouched once the table is 3/4 full.
#[inline(never)]
fn few_unique_fz(data: &mut [f64], scratch: &mut [u8]) -> bool {
    const BITS: u32 = 21;
    const CAP: usize = 1 << BITS;
    const FEW_MAX: usize = CAP * 3 / 4;
    let n = data.len();
    if n < (1 << 26) || scratch.len() < CAP * 16 {
        return false;
    }
    if !few_prefix_f(&data[..2048]) {
        return false;
    }
    let t = &mut scratch[..CAP * 16];
    for b in t.iter_mut() {
        *b = 0;
    }
    let mut distinct = 0usize;
    for (i, &x) in data.iter().enumerate() {
        if i == 1 << 16 && distinct <= 32 {
            return false;
        }
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = fs_get(t, h, 1);
            if c == 0 {
                if distinct == FEW_MAX {
                    return false;
                }
                distinct += 1;
                fs_set(t, h, 0, b);
                fs_set(t, h, 1, 1);
                break;
            }
            if fs_get(t, h, 0) == b {
                fs_set(t, h, 1, c + 1);
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    let mut m = 0;
    for i in 0..CAP {
        let c = fs_get(t, i, 1);
        if c != 0 {
            let b = fs_get(t, i, 0);
            let o = if b >> 63 == 1 { !b } else { b | (1 << 63) };
            fs_set(t, m, 0, o);
            fs_set(t, m, 1, c);
            m += 1;
        }
    }
    let swap = |t: &mut [u8], a: usize, b: usize| {
        let (ka, ca) = (fs_get(t, a, 0), fs_get(t, a, 1));
        let (kb, cb) = (fs_get(t, b, 0), fs_get(t, b, 1));
        fs_set(t, a, 0, kb);
        fs_set(t, a, 1, cb);
        fs_set(t, b, 0, ka);
        fs_set(t, b, 1, ca);
    };
    let sift = |t: &mut [u8], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && fs_get(t, child, 0) < fs_get(t, child + 1, 0) {
            child += 1;
        }
        if fs_get(t, root, 0) >= fs_get(t, child, 0) {
            break;
        }
        swap(t, root, child);
        root = child;
    };
    for i in (0..m / 2).rev() {
        sift(t, i, m);
    }
    for end in (1..m).rev() {
        swap(t, 0, end);
        sift(t, 0, end);
    }
    let mut pos = 0;
    for i in 0..m {
        let o = fs_get(t, i, 0);
        let b = if o >> 63 == 1 { o & !(1 << 63) } else { !o };
        let v = f64::from_bits(b);
        let cnt = fs_get(t, i, 1) as usize;
        for slot in &mut data[pos..pos + cnt] {
            *slot = v;
        }
        pos += cnt;
    }
    true
}

/// Reversed inputs are reversed in one checked pass; everything else takes the
/// unchanged specialist.
#[inline(never)]
fn sort_float_10g_10g_neon_lsd_body(data: &mut [f64], scratch: &mut [u8]) {
    if reverse_if_descending_f(data) {
        return;
    }
    sort_float_10g_10g_rbody(data, scratch);
}

/// Non-ascending inputs are reversed in a single pass that checks order while
/// it swaps from both ends; the first out-of-order pair undoes the swaps made
/// so far and returns false with the input unchanged.
#[inline(never)]
fn reverse_if_descending_f(data: &mut [f64]) -> bool {
    let n = data.len();
    let lt = |x: f64, y: f64| x.total_cmp(&y) == core::cmp::Ordering::Less;
    if n < (1 << 23) || lt(data[0], data[1]) || lt(data[n - 2], data[n - 1]) || lt(data[0], data[n - 1]) {
        return false;
    }
    let (mut i, mut j) = (0usize, n - 1);
    while i < j {
        let (a, a1, b0, b) = (data[i], data[i + 1], data[j - 1], data[j]);
        if lt(a, a1) || lt(b0, b) {
            let (mut p, mut q) = (0usize, n - 1);
            while p < i {
                data.swap(p, q);
                p += 1;
                q -= 1;
            }
            return false;
        }
        data[i] = b;
        data[j] = a;
        i += 1;
        j -= 1;
    }
    true
}

#[inline(always)]
fn fq_median3(v: &[f64], a: usize, b: usize, c: usize) -> usize {
    let x = v[a].to_bits() < v[b].to_bits();
    let y = v[a].to_bits() < v[c].to_bits();
    if x == y {
        let z = v[b].to_bits() < v[c].to_bits();
        if z ^ x { c } else { b }
    } else {
        a
    }
}

fn fq_median3_rec(v: &[f64], mut a: usize, mut b: usize, mut c: usize, n: usize) -> usize {
    if n * 8 >= 64 {
        let n8 = n / 8;
        a = fq_median3_rec(v, a, a + n8 * 4, a + n8 * 7, n8);
        b = fq_median3_rec(v, b, b + n8 * 4, b + n8 * 7, n8);
        c = fq_median3_rec(v, c, c + n8 * 4, c + n8 * 7, n8);
    }
    fq_median3(v, a, b, c)
}

#[inline(always)]
fn fq_choose_pivot(v: &[f64]) -> usize {
    let len = v.len();
    let l8 = len / 8;
    if len < 64 {
        fq_median3(v, 0, l8 * 4, l8 * 7)
    } else {
        fq_median3_rec(v, 0, l8 * 4, l8 * 7, l8)
    }
}

/// Branchless Lomuto: moves elements with `pred` to the front, returns their count.
#[inline(always)]
fn fq_partition_lt(v: &mut [f64], pivot: u64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let less = x.to_bits() < pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += less as usize;
    }
    lt
}

#[inline(always)]
fn fq_partition_le(v: &mut [f64], pivot: u64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let le = x.to_bits() <= pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += le as usize;
    }
    lt
}

#[inline(always)]
fn fq_insertion(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && x.to_bits() < v[j - 1].to_bits() {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

fn fq_heapsort(v: &mut [f64]) {
    let n = v.len();
    let sift = |v: &mut [f64], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end { break; }
        if child + 1 < end && v[child].to_bits() < v[child + 1].to_bits() { child += 1; }
        if v[root].to_bits() >= v[child].to_bits() { break; }
        v.swap(root, child);
        root = child;
    };
    for i in (0..n / 2).rev() { sift(v, i, n); }
    for end in (1..n).rev() { v.swap(0, end); sift(v, 0, end); }
}

fn fq(mut v: &mut [f64], mut ancestor: Option<u64>, mut limit: u32) {
    loop {
        let n = v.len();
        if n <= 20 {
            fq_insertion(v);
            return;
        }
        if limit == 0 {
            fq_heapsort(v);
            return;
        }
        limit -= 1;
        let pidx = fq_choose_pivot(v);
        let pivot = v[pidx].to_bits();
        v.swap(0, pidx);
        if let Some(a) = ancestor {
            if !(a < pivot) {
                let le = fq_partition_le(&mut v[1..], pivot);
                let rest = core::mem::take(&mut v);
                v = &mut rest[le + 1..];
                ancestor = None;
                continue;
            }
        }
        let mid = fq_partition_lt(&mut v[1..], pivot);
        v.swap(0, mid);
        let rest = core::mem::take(&mut v);
        let (left, right) = rest.split_at_mut(mid);
        fq(left, ancestor, limit);
        ancestor = Some(pivot);
        v = &mut right[1..];
    }
}

fn quicksort_keys(v: &mut [f64]) {
    let limit = 2 * (usize::BITS - v.len().leading_zeros());
    fq(v, None, limit);
}

/// Sample 512 encoded keys; true if any value repeats (duplicate-heavy inputs go to quicksort).
#[inline(never)]
fn sample_has_dups_keys(data: &[f64]) -> bool {
    let n = data.len();
    let mut s = [0u64; 512];
    let step = n / 512;
    for k in 0..512 {
        s[k] = data[k * step + (k * 7919) % step.max(1)].to_bits();
    }
    for i in 1..512 {
        let x = s[i];
        let mut j = i;
        while j > 0 && x < s[j - 1] {
            s[j] = s[j - 1];
            j -= 1;
        }
        s[j] = x;
    }
    let mut d = 0;
    for k in 1..512 {
        d += (s[k] == s[k - 1]) as usize;
    }
    d >= 2
}

#[inline(never)]
fn sort_float_10g_10g_nw4_wrap(data: &mut [f64], scratch: &mut [u8]) {
    if neon_adaptive_runs_f(data, scratch) {
        return;
    }
    if data.len() >= 1 << 16 && seg_sort_f(data, scratch) {
        return;
    }
    if data.len() >= 4096 && neon_sampled_nearly_sorted_f(data) && neon_partial_insertion_f(data, data.len() * 8) {
        return;
    }
    if data.len() >= 65536 && neon_sample_has_dups_f(data) {
        neon_quicksort_f(data);
        return;
    }
    sort_float_10g_10g_neon_lsd_body(data, scratch);
}

fn nf_key(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ ((((b as i64) >> 63) as u64) | (1u64 << 63))
}

#[inline(never)]
#[cold]
fn neon_adaptive_runs_f(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    let mut ends = [0usize; 65];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    while lo < n && runs < 64 {
        let mut hi = lo + 1;
        if hi < n {
            if nf_key(data[hi]) < nf_key(data[hi - 1]) {
                hi += 1;
                while hi < n && nf_key(data[hi]) <= nf_key(data[hi - 1]) {
                    hi += 1;
                }
                data[lo..hi].reverse();
            } else {
                hi += 1;
                while hi < n && nf_key(data[hi]) >= nf_key(data[hi - 1]) {
                    hi += 1;
                }
                if runs == 0 {
                    first_asc_end = hi;
                }
            }
        }
        runs += 1;
        ends[runs] = hi;
        lo = hi;
        if runs == 16 && lo < 256 {
            return false;
        }
    }
    if lo == n {
        if runs <= 1 {
            return true;
        }
        neon_merge_runs_f(data, &mut ends, runs);
        return true;
    }
    if first_asc_end >= (n * 3) / 5 && first_asc_end < n {
        sort_float_10g_10g_neon_lsd_body(&mut data[first_asc_end..], scratch);
        neon_merge_two_f(data, first_asc_end);
        return true;
    }
    false
}

#[inline(never)]
fn neon_merge_runs_f(data: &mut [f64], ends: &mut [usize; 65], mut runs: usize) {
    while runs > 1 {
        let mut out = 0usize;
        let mut i = 0usize;
        while i + 1 < runs {
            let lo = ends[i];
            let mid = ends[i + 1];
            let hi = ends[i + 2];
            neon_merge_two_f(&mut data[lo..hi], mid - lo);
            out += 1;
            ends[out] = hi;
            i += 2;
        }
        if i < runs {
            out += 1;
            ends[out] = ends[runs];
        }
        runs = out;
    }
}

#[inline(never)]
fn neon_merge_two_f(data: &mut [f64], mid: usize) {
    const BUF_CAP: usize = 8192;
    let n = data.len();
    if mid == 0 || mid == n || nf_key(data[mid - 1]) <= nf_key(data[mid]) {
        return;
    }
    let fr = nf_key(data[mid]);
    let lo = data[..mid].partition_point(|&x| nf_key(x) <= fr);
    let ll = nf_key(data[mid - 1]);
    let hi = mid + data[mid..].partition_point(|&x| nf_key(x) < ll);
    let slice = &mut data[lo..hi];
    let m = mid - lo;
    let slen = slice.len();
    let rlen = slen - m;
    if m == 0 || rlen == 0 {
        return;
    }
    if m <= BUF_CAP {
        let mut buf = [0.0f64; BUF_CAP];
        buf[..m].copy_from_slice(&slice[..m]);
        let mut l = 0usize;
        let mut r = m;
        let mut dst = 0usize;
        while l < m && r < slen {
            if nf_key(buf[l]) <= nf_key(slice[r]) {
                slice[dst] = buf[l];
                l += 1;
            } else {
                slice[dst] = slice[r];
                r += 1;
            }
            dst += 1;
        }
        if l < m {
            slice[dst..dst + (m - l)].copy_from_slice(&buf[l..m]);
        }
        return;
    }
    if rlen <= BUF_CAP {
        let mut buf = [0.0f64; BUF_CAP];
        buf[..rlen].copy_from_slice(&slice[m..slen]);
        let mut l = m;
        let mut r = rlen;
        let mut dst = slen;
        while l > 0 && r > 0 {
            dst -= 1;
            if nf_key(slice[l - 1]) > nf_key(buf[r - 1]) {
                l -= 1;
                slice[dst] = slice[l];
            } else {
                r -= 1;
                slice[dst] = buf[r];
            }
        }
        if r > 0 {
            slice[..r].copy_from_slice(&buf[..r]);
        }
        return;
    }
    let mut stack = [(0usize, 0usize, 0usize); 64];
    let mut sp = 1usize;
    stack[0] = (0, m, slen);
    while sp > 0 {
        sp -= 1;
        let (a, b, c) = stack[sp];
        let l_len = b - a;
        let r_len = c - b;
        if l_len == 0 || r_len == 0 || nf_key(slice[b - 1]) <= nf_key(slice[b]) {
            continue;
        }
        if l_len <= BUF_CAP || r_len <= BUF_CAP {
            neon_merge_two_f(&mut slice[a..c], l_len);
            continue;
        }
        if l_len >= r_len {
            let lm = a + l_len / 2;
            let pk = nf_key(slice[lm]);
            let rm = b + slice[b..c].partition_point(|&x| nf_key(x) < pk);
            slice[lm..rm].rotate_left(b - lm);
            let new_mid = lm + (rm - b);
            if (new_mid - a) >= (c - new_mid) {
                stack[sp] = (a, lm, new_mid);
                sp += 1;
                stack[sp] = (new_mid, rm, c);
                sp += 1;
            } else {
                stack[sp] = (new_mid, rm, c);
                sp += 1;
                stack[sp] = (a, lm, new_mid);
                sp += 1;
            }
        } else {
            let rm = b + r_len / 2;
            let pk = nf_key(slice[rm]);
            let lm = a + slice[a..b].partition_point(|&x| nf_key(x) <= pk);
            slice[lm..rm].rotate_left(b - lm);
            let new_mid = lm + (rm - b);
            if (new_mid - a) >= (c - new_mid) {
                stack[sp] = (a, lm, new_mid);
                sp += 1;
                stack[sp] = (new_mid, rm, c);
                sp += 1;
            } else {
                stack[sp] = (new_mid, rm, c);
                sp += 1;
                stack[sp] = (a, lm, new_mid);
                sp += 1;
            }
        }
    }
}

pub fn sort_float_10g_10g(data: &mut [f64], scratch: &mut [u8]) {
    if brp_try_f(data, scratch, sort_float_10g_10g_nw4_wrap) { return; }
    if nfu_try(data, scratch, sort_float_10g_10g_nw4_wrap) { return; }
    sort_float_10g_10g_nw4_wrap(data, scratch);
}

#[inline(always)]
fn brpf_key(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ ((((b as i64) >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn brpf_ins(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let xk = brpf_key(x);
        let mut j = i;
        while j > 0 && brpf_key(v[j - 1]) > xk {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

#[cold]
#[inline(never)]
fn brp_try_f(data: &mut [f64], scratch: &mut [u8], body: fn(&mut [f64], &mut [u8])) -> bool {
    let n = data.len();
    if n < 65536 {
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
            let x = data[i].to_bits();
            if x != data[i + bb].to_bits() || x != data[i + (r - 1) * bb].to_bits() {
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
    let mut xp = [0.0f64; 8];
    let mut ex = [0.0f64; 24];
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
            let mut same = true;
            for (&x, &y) in dst.iter().zip(src.iter()) {
                if x.to_bits() != y.to_bits() {
                    same = false;
                    break;
                }
            }
            if !same {
                for (&x, &y) in dst.iter().zip(src.iter()) {
                    if x.to_bits() != y.to_bits() {
                        if m == 8 {
                            return false;
                        }
                        xp[m] = y;
                        ex[m] = x;
                        m += 1;
                    }
                }
            }
            off = e;
        }
    }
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
    brpf_ins(&mut xp[..m]);
    brpf_ins(&mut ex[..ne0]);
    let hn = b.min(16);
    let mut head = [0.0f64; 16];
    head[..hn].copy_from_slice(&data[..hn]);
    let mut w = n;
    let mut ne = ne0;
    let mut np = m;
    let mut i = b;
    while i > 0 {
        i -= 1;
        let s = if i < 16 { head[i] } else { data[i] };
        let ks = brpf_key(s);
        while ne > 0 && brpf_key(ex[ne - 1]) > ks {
            ne -= 1;
            w -= 1;
            data[w] = ex[ne];
        }
        let mut c = q;
        while ne > 0 && brpf_key(ex[ne - 1]) == ks {
            ne -= 1;
            c += 1;
        }
        if np > 0 && brpf_key(xp[np - 1]) == ks {
            np -= 1;
            c -= 1;
        }
        for _ in 0..c {
            w -= 1;
            data[w] = s;
        }
    }
    while ne > 0 {
        ne -= 1;
        w -= 1;
        data[w] = ex[ne];
    }
    true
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
#[cold]
#[inline(never)]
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

#[cold]
#[inline(never)]
fn neon_sampled_nearly_sorted_f(data: &[f64]) -> bool {
    let n = data.len();
    let step = (n / 128).max(1);
    let mut c_inv = 0usize;
    let mut prev = nf_key(data[0]);
    let mut k = step;
    while k < n {
        let cur = nf_key(data[k]);
        if prev > cur {
            c_inv += 1;
            if c_inv > 16 {
                return false;
            }
        }
        prev = cur;
        k += step;
    }
    true
}

#[cold]
#[inline(never)]
fn neon_partial_insertion_f(data: &mut [f64], budget: usize) -> bool {
    let n = data.len();
    let mut shifts = 0usize;
    // Fast-abort if early local disorder is too high (e.g., global swaps or long-range noise)
    let early_n = n.min(8192);
    let early_budget = early_n * 8;
    for i in 1..early_n {
        let x = data[i];
        let xk = nf_key(x);
        if xk < nf_key(data[i - 1]) {
            let mut j = i;
            while j > 0 && xk < nf_key(data[j - 1]) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
            shifts += i - j;
            if shifts > early_budget {
                return false;
            }
        }
    }
    for i in early_n..n {
        let x = data[i];
        let xk = nf_key(x);
        if xk < nf_key(data[i - 1]) {
            let mut j = i;
            while j > 0 && xk < nf_key(data[j - 1]) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
            shifts += i - j;
            if shifts > budget {
                return false;
            }
        }
    }
    true
}

#[cold]
#[inline(never)]
fn neon_sample_has_dups_f(data: &[f64]) -> bool {
    let n = data.len();
    let mut s = [0u64; 64];
    let step = n / 64;
    for i in 0..64 {
        s[i] = nf_key(data[i * step]);
    }
    for i in 1..64 {
        let x = s[i];
        let mut j = i;
        while j > 0 && x < s[j - 1] {
            s[j] = s[j - 1];
            j -= 1;
        }
        s[j] = x;
    }
    let mut dups = 0usize;
    for i in 1..64 {
        if s[i] == s[i - 1] {
            dups += 1;
        }
    }
    dups >= 2
}

#[inline(always)]
fn nqs_median3(v: &[f64], a: usize, b: usize, c: usize) -> usize {
    let ka = nf_key(v[a]);
    let kb = nf_key(v[b]);
    let kc = nf_key(v[c]);
    let x = ka < kb;
    let y = ka < kc;
    if x == y {
        let z = kb < kc;
        if z ^ x { c } else { b }
    } else {
        a
    }
}

fn nqs_median3_rec(v: &[f64], mut a: usize, mut b: usize, mut c: usize, n: usize) -> usize {
    if n * 8 >= 64 {
        let n8 = n / 8;
        a = nqs_median3_rec(v, a, a + n8 * 4, a + n8 * 7, n8);
        b = nqs_median3_rec(v, b, b + n8 * 4, b + n8 * 7, n8);
        c = nqs_median3_rec(v, c, c + n8 * 4, c + n8 * 7, n8);
    }
    nqs_median3(v, a, b, c)
}

#[inline(always)]
fn nqs_choose_pivot(v: &[f64]) -> usize {
    let len = v.len();
    let l8 = len / 8;
    if len < 64 {
        nqs_median3(v, 0, l8 * 4, l8 * 7)
    } else {
        nqs_median3_rec(v, 0, l8 * 4, l8 * 7, l8)
    }
}

#[inline(always)]
fn nqs_partition_lt(v: &mut [f64], pivot: u64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let less = nf_key(x) < pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += less as usize;
    }
    lt
}

#[inline(always)]
fn nqs_partition_le(v: &mut [f64], pivot: u64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let le = nf_key(x) <= pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += le as usize;
    }
    lt
}

#[inline(always)]
fn nqs_insertion(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let xk = nf_key(x);
        let mut j = i;
        while j > 0 && xk < nf_key(v[j - 1]) {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

fn nqs_heapsort(v: &mut [f64]) {
    let n = v.len();
    let sift = |v: &mut [f64], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end { break; }
        if child + 1 < end && nf_key(v[child]) < nf_key(v[child + 1]) { child += 1; }
        if nf_key(v[root]) >= nf_key(v[child]) { break; }
        v.swap(root, child);
        root = child;
    };
    for i in (0..n / 2).rev() { sift(v, i, n); }
    for end in (1..n).rev() { v.swap(0, end); sift(v, 0, end); }
}

fn nqs_recurse(mut v: &mut [f64], mut pred: Option<u64>, mut limit: u32) {
    loop {
        let n = v.len();
        if n <= 24 {
            nqs_insertion(v);
            return;
        }
        if limit == 0 {
            nqs_heapsort(v);
            return;
        }
        let pi = nqs_choose_pivot(v);
        let pivot = nf_key(v[pi]);
        if let Some(p) = pred {
            if p == pivot {
                let le = nqs_partition_le(v, pivot);
                v = &mut v[le..];
                continue;
            }
        }
        v.swap(0, pi);
        let lt = nqs_partition_lt(&mut v[1..], pivot);
        v.swap(0, lt);
        let (left, right_with_piv) = v.split_at_mut(lt);
        let right = &mut right_with_piv[1..];
        let bad = left.len() < n / 8 || right.len() < n / 8;
        if bad {
            limit -= 1;
            if left.len() > 24 {
                left.swap(0, left.len() / 4);
                left.swap(left.len() - 1, left.len() - left.len() / 4);
            }
            if right.len() > 24 {
                right.swap(0, right.len() / 4);
                right.swap(right.len() - 1, right.len() - right.len() / 4);
            }
        }
        if left.len() < right.len() {
            nqs_recurse(left, pred, limit);
            pred = Some(pivot);
            v = right;
        } else {
            nqs_recurse(right, Some(pivot), limit);
            v = left;
        }
    }
}

#[cold]
#[inline(never)]
fn neon_quicksort_f(v: &mut [f64]) {
    let limit = (usize::BITS - v.len().leading_zeros()) * 2;
    nqs_recurse(v, None, limit);
}


/// Inputs built from long sorted or reversed stretches with disordered gaps
/// between them: probe every `minrun / 2` elements for a monotone run, extend
/// the long ones both ways, sort only the gaps, then merge the pieces.
#[inline(never)]
fn seg_sort_f(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    let minrun = if n / 256 > 4096 { n / 256 } else { 4096 };
    let half = minrun / 2;
    let mut runs = [(0usize, 0usize); 31];
    let mut nr = 0usize;
    let mut covered = 0usize;
    let mut floor = 0usize;
    let mut i = 0usize;
    while i + 1 < n {
        let mut j = i + 1;
        let desc = nf_key(data[j]) < nf_key(data[i]);
        if desc {
            while j < n && nf_key(data[j]) <= nf_key(data[j - 1]) {
                j += 1;
            }
        } else {
            while j < n && nf_key(data[j]) >= nf_key(data[j - 1]) {
                j += 1;
            }
        }
        if j - i >= half {
            let mut k = i;
            if desc {
                while k > floor && nf_key(data[k - 1]) >= nf_key(data[k]) {
                    k -= 1;
                }
            } else {
                while k > floor && nf_key(data[k - 1]) <= nf_key(data[k]) {
                    k -= 1;
                }
            }
            if j - k >= minrun {
                if nr == runs.len() {
                    return false;
                }
                runs[nr] = (k, j);
                nr += 1;
                covered += j - k;
                floor = j;
            }
            i = j;
        } else {
            i += half;
        }
    }
    if nr == 0 || covered < n / 4 {
        return false;
    }
    let mut ends = [0usize; 65];
    let mut pieces = 0usize;
    let mut prev = 0usize;
    for r in 0..nr {
        let (k, j) = runs[r];
        if nf_key(data[j - 1]) < nf_key(data[k]) {
            data[k..j].reverse();
        }
        if k > prev {
            sort_float_10g_10g_inner(&mut data[prev..k], scratch);
            pieces += 1;
            ends[pieces] = k;
        }
        pieces += 1;
        ends[pieces] = j;
        prev = j;
    }
    if prev < n {
        sort_float_10g_10g_inner(&mut data[prev..], scratch);
        pieces += 1;
        ends[pieces] = n;
    }
    neon_merge_runs_f(data, &mut ends, pieces);
    true
}

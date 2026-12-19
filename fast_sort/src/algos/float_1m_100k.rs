//! In-place MSD radix sort over reversible IEEE-754 total-order keys.
//! Bounded counting/insertion probes, run merging through 1 KiB caller scratch,
//! and allocation-free radix partitioning with bounded task storage.

#[inline(never)]
fn sort_float_1m_100k_fbody(data: &mut [f64], scratch: &mut [u8]) {
    if data.len() < 2 || fo_ordered(data) {
        return;
    }
    // Runs first, in a small frame: the general path's frame is large.
    if seq_runs_f::<8192>(data) {
        return;
    }
    if false && arith_place_big(data) {
        return;
    }
    // Scattered displaced values (nearly sorted with far swaps): keep an
    // ordered subsequence in place, sort the extracted rest as a tail.
    let k = extract_ordered_f::<8192>(data);
    if k != 0 {
        for x in data[..k].iter_mut() {
            *x = f64::from_bits(sq_key(*x));
        }
        seq_tail_f::<8192>(data, k);
        for x in data.iter_mut() {
            *x = sq_dec(x.to_bits());
        }
        return;
    }
    sort_body(data, scratch);
}

#[inline(never)]
fn sort_body(data: &mut [f64], scratch: &mut [u8]) {
    if data.len() < 2 {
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
        && natural_merge_keys(data, &mut scratch[..1024]);
    if !merged {
        let diff = if split == 0 {
            different
        } else {
            let first = data[split].to_bits();
            data[split..]
                .iter()
                .fold(0, |diff, x| diff | (x.to_bits() ^ first))
        };
        radix(&mut data[split..], diff);
        if split != 0 {
            merge_keys(data, split, &mut scratch[..1024]);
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
fn radix(data: &mut [f64], different: u64) {
    // Overflow falls back to bounded-space heapsort for that bucket.
    // Entries are written before they are read: a runtime fill value turns
    // these clears into vector stores instead of per-byte memsets.
    let z = data.len();
    let mut pending = [(z, z, different); 4096];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let z32 = z as u32;
    let mut counts = [z32; 8192];
    let mut next = [z32; 8192];
    let mut buf = [data[0]; 1024];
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
            .saturating_sub(2)
            .clamp(2, if data.len() > 32768 { 13 } else { 12 });
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let shift = (63 - different.leading_zeros()).saturating_sub(bits - 1);
        counts[..bins].fill(0);
        for value in data.iter() {
            counts[((value.to_bits() >> shift) & mask) as usize] += 1;
        }

        let mut sum = 0u32;
        for b in 0..bins {
            next[b] = sum;
            sum += counts[b];
        }
        if data.len() <= 1024 {
            for &value in data.iter() {
                let dest = ((value.to_bits() >> shift) & mask) as usize;
                let idx = next[dest] as usize;
                next[dest] = (idx + 1) as u32;
                buf[idx] = value;
            }
            data.copy_from_slice(&buf[..data.len()]);
        } else {
            let mut start = 0u32;
            for b in 0..bins {
                let end = start + counts[b];
                while next[b] < end {
                    let pos = next[b] as usize;
                    let mut value = data[pos];
                    loop {
                        let dest = ((value.to_bits() >> shift) & mask) as usize;
                        let index = next[dest] as usize;
                        next[dest] = (index + 1) as u32;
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
        }
        if shift == 0 {
            continue;
        }
        let mut start = 0usize;
        for &count_u32 in &counts[..bins] {
            let count = count_u32 as usize;
            let end = start + count;
            if count > 32 {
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
            } else if count > 1 {
                small_sort(&mut data[start..end]);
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
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 53) as usize
}

#[inline(always)]
fn count_small_alphabet(data: &mut [f64]) -> bool {
    // The caller bounds n by u32::MAX. Exceeding either dictionary capacity or
    // the probe limit aborts before any input is changed.
    // Slots are read only once counted and `ordered` only once written: an
    // opaque fill makes these clears vector stores, not per-byte memsets.
    let z = data.len() as u64;
    let mut keys = [z; 2048];
    let mut counts = [0u32; 2048];
    let mut ordered = [z; 512];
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
            slot = (slot + 1) & 2047;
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
            slot = (slot + 1) & 2047;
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
    if runs > 1 {
        merge_runs_buf8k(data, &mut ends, runs);
    }
    true
}

#[cold]
#[inline(never)]
fn merge_runs_buf8k(data: &mut [f64], ends: &mut [usize; 17], mut runs: usize) {
    let mut buf = [data[0]; 8192];
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut start = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let end = ends[r + 2];
            merge_keys_buf(&mut data[start..end], mid - start, &mut buf);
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
}

#[inline(always)]
fn merge_keys_buf(data: &mut [f64], mid: usize, buf: &mut [f64; 8192]) {
    let capacity = buf.len();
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
            let llen = mid - lo;
            buf[..llen].copy_from_slice(&data[lo..mid]);
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a < llen && b < hi {
                let x = buf[a];
                let y = data[b];
                if y.to_bits() < x.to_bits() {
                    data[out] = y;
                    b += 1;
                } else {
                    data[out] = x;
                    a += 1;
                }
                out += 1;
            }
            if a < llen {
                data[out..out + (llen - a)].copy_from_slice(&buf[a..llen]);
            }
            continue;
        }
        if hi - mid <= capacity {
            let rlen = hi - mid;
            buf[..rlen].copy_from_slice(&data[mid..hi]);
            let mut a = mid;
            let mut b = rlen;
            let mut out = hi;
            while a > lo && b > 0 {
                let x = data[a - 1];
                let y = buf[b - 1];
                out -= 1;
                if x.to_bits() > y.to_bits() {
                    a -= 1;
                    data[out] = x;
                } else {
                    b -= 1;
                    data[out] = y;
                }
            }
            if b > 0 {
                data[out - b..out].copy_from_slice(&buf[..b]);
            }
            continue;
        }
        let (first, second);
        if mid - lo > hi - mid {
            first = lo + (mid - lo) / 2;
            let value = data[first].to_bits();
            second = mid + data[mid..hi].partition_point(|x| x.to_bits() < value);
        } else {
            second = mid + (hi - mid) / 2;
            let value = data[second].to_bits();
            first = lo + data[lo..mid].partition_point(|x| x.to_bits() <= value);
        }
        data[first..second].rotate_left(mid - first);
        let pivot = first + (second - mid);
        let left_size = pivot - lo;
        let right_size = hi - pivot;
        if left_size > right_size {
            tasks[used] = (lo, first, pivot);
            used += 1;
            tasks[used] = (pivot, second, hi);
            used += 1;
        } else {
            tasks[used] = (pivot, second, hi);
            used += 1;
            tasks[used] = (lo, first, pivot);
            used += 1;
        }
    }
}
#[inline(always)]
fn read_key(scratch: &[u8], index: usize) -> u64 {
    u64::from_ne_bytes(scratch[index * 8..index * 8 + 8].try_into().unwrap())
}
#[inline(always)]
// Both callers supply exactly 1024 bytes; positive capacity terminates tiny merges.
fn merge_keys(data: &mut [f64], mid: usize, scratch: &mut [u8]) {
    let mut buf = [data[0]; 2048];
    let capacity = buf.len();
    let _ = scratch;
    let mut tasks = [(0usize, 0usize, 0usize); 128];
    tasks[0] = (0, mid, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, mid, hi) = tasks[used];
        if lo == mid || mid == hi || data[mid - 1].to_bits() <= data[mid].to_bits() {
            continue;
        }
        let left_len = mid - lo;
        let right_len = hi - mid;
        if left_len <= capacity {
            buf[..left_len].copy_from_slice(&data[lo..mid]);
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a + 4 <= left_len && b + 4 <= hi {
                let bv = buf[a];
                let dv = data[b];
                if buf[a + 3].to_bits() <= dv.to_bits() {
                    data[out] = bv;
                    data[out + 1] = buf[a + 1];
                    data[out + 2] = buf[a + 2];
                    data[out + 3] = buf[a + 3];
                    a += 4;
                    out += 4;
                } else if data[b + 3].to_bits() < bv.to_bits() {
                    data[out] = dv;
                    data[out + 1] = data[b + 1];
                    data[out + 2] = data[b + 2];
                    data[out + 3] = data[b + 3];
                    b += 4;
                    out += 4;
                } else if dv.to_bits() < bv.to_bits() {
                    data[out] = dv;
                    b += 1;
                    out += 1;
                } else {
                    data[out] = bv;
                    a += 1;
                    out += 1;
                }
            }
            while a < left_len && b < hi {
                if data[b].to_bits() < buf[a].to_bits() {
                    data[out] = data[b];
                    b += 1;
                } else {
                    data[out] = buf[a];
                    a += 1;
                }
                out += 1;
            }
            if a < left_len {
                data[out..out + (left_len - a)].copy_from_slice(&buf[a..left_len]);
            }
            continue;
        }
        if right_len <= capacity {
            buf[..right_len].copy_from_slice(&data[mid..hi]);
            let mut a = mid;
            let mut b = right_len;
            let mut out = hi;
            while a >= lo + 4 && b >= 4 {
                let dv = data[a - 1];
                let bv = buf[b - 1];
                if data[a - 4].to_bits() > bv.to_bits() {
                    data[out - 1] = dv;
                    data[out - 2] = data[a - 2];
                    data[out - 3] = data[a - 3];
                    data[out - 4] = data[a - 4];
                    a -= 4;
                    out -= 4;
                } else if buf[b - 4].to_bits() >= dv.to_bits() {
                    data[out - 1] = bv;
                    data[out - 2] = buf[b - 2];
                    data[out - 3] = buf[b - 3];
                    data[out - 4] = buf[b - 4];
                    b -= 4;
                    out -= 4;
                } else if dv.to_bits() > bv.to_bits() {
                    a -= 1;
                    out -= 1;
                    data[out] = dv;
                } else {
                    b -= 1;
                    out -= 1;
                    data[out] = bv;
                }
            }
            while a > lo && b > 0 {
                out -= 1;
                if data[a - 1].to_bits() > buf[b - 1].to_bits() {
                    a -= 1;
                    data[out] = data[a];
                } else {
                    b -= 1;
                    data[out] = buf[b];
                }
            }
            if b > 0 {
                data[lo..lo + b].copy_from_slice(&buf[..b]);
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
    while start + 32 < data.len() {
        let block = &data[start..start + 33];
        let mut ok = true;
        let mut sign = 0u64;
        for i in 0..32 {
            let (o, s) = fo_pair::<DESC>(block[i], block[i + 1]);
            ok &= o;
            sign |= s;
        }
        if !ok || sign >> 63 != 0 {
            return false;
        }
        start += 32;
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
fn sq_key(x: f64) -> u64 {
    let bits = x.to_bits();
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn sq_dec(k: u64) -> f64 {
    f64::from_bits(k ^ ((((k as i64) >> 63) as u64 ^ u64::MAX) | (1u64 << 63)))
}

/// Backward merge of encoded data[..i0] with buf[..t] into data[..i0 + t].
#[inline(always)]
fn sq_merge_back(data: &mut [f64], buf: &[f64], i0: usize, t: usize) {
    let mut i = i0;
    let mut j = t;
    loop {
        // Each step consumes one key, so this many steps exhaust neither side.
        let steps = i.min(j);
        if steps == 0 {
            break;
        }
        // Reads stay below i and the next `steps` writes land in
        // [i + j - steps, i + j), at or above i: split there so the writes
        // go through an iterator instead of a checked index.
        let (left, right) = data.split_at_mut(i);
        for out in right[j - steps..j].iter_mut().rev() {
            let a = left[i - 1].to_bits();
            let b = buf[j - 1].to_bits();
            let ta = a > b;
            let v = if ta { a } else { b };
            *out = f64::from_bits(v);
            i -= ta as usize;
            j -= 1 - ta as usize;
        }
    }
    for q in 0..j {
        data[q] = buf[q];
    }
}

/// A few ascending runs whose later runs fit a stack buffer (sawtooth,
/// sorted runs), or a long sorted prefix with a short tail (append): merge
/// each later run into the growing prefix from the back.
#[inline(never)]
fn seq_runs_f<const CAP: usize>(data: &mut [f64]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    // Sampled adjacent pairs: random-like inputs change direction often;
    // run-structured ones (ascending or descending stretches) rarely do.
    let step = (n - 1) / 64;
    let mut turns = 0;
    let mut last = sq_key(data[1]) < sq_key(data[0]);
    let mut descs = 0;
    for q in 0..64 {
        let p = q * step;
        let dn = sq_key(data[p + 1]) < sq_key(data[p]);
        turns += (dn != last) as usize;
        descs += dn as usize;
        last = dn;
    }
    if turns > 8 && descs > 8 {
        return false;
    }
    const MAXR: usize = 16;
    let mut bounds = [0usize; MAXR + 1];
    let mut runs = 0;
    let mut s = 0;
    let mut tail = false;
    while s < n {
        if runs == MAXR {
            if n - bounds[1] <= CAP && bounds[1] * 4 >= n * 3 {
                tail = true;
                break;
            }
            return false;
        }
        let mut e = s + 1;
        let mut prev = sq_key(data[s]);
        if e < n && sq_key(data[e]) < prev {
            // Strictly descending run: reverse it into an ascending one.
            while e < n {
                let k = sq_key(data[e]);
                if k >= prev {
                    break;
                }
                prev = k;
                e += 1;
            }
            data[s..e].reverse();
        } else {
            while e < n {
                let k = sq_key(data[e]);
                if k < prev {
                    break;
                }
                prev = k;
                e += 1;
            }
        }
        if runs == 0 {
            bounds[0] = 0;
            runs = 1;
            s = e;
            continue;
        }
        // Later runs longer than the buffer merge in sorted CAP-sized pieces.
        while e - s > CAP {
            if runs == MAXR {
                return false;
            }
            bounds[runs] = s;
            runs += 1;
            s += CAP;
        }
        if runs == MAXR {
            if n - bounds[1] <= CAP && bounds[1] * 4 >= n * 3 {
                tail = true;
                break;
            }
            return false;
        }
        bounds[runs] = s;
        runs += 1;
        s = e;
    }
    if tail {
        let i0 = bounds[1];
        for x in data[..i0].iter_mut() {
            *x = f64::from_bits(sq_key(*x));
        }
        seq_tail_f::<CAP>(data, i0);
    } else {
        bounds[runs] = n;
        if runs == 1 {
            return true;
        }
        if repeated_runs_f(data, &bounds[..runs + 1]) {
            return true;
        }
        for x in data[..bounds[1]].iter_mut() {
            *x = f64::from_bits(sq_key(*x));
        }
        seq_merge_f::<CAP>(data, &bounds[..runs + 1]);
    }
    for x in data.iter_mut() {
        *x = sq_dec(x.to_bits());
    }
    true
}

#[inline(never)]
fn seq_merge_f<const CAP: usize>(data: &mut [f64], bounds: &[usize]) {
    let z = data[0];
    let mut buf = [z; CAP];
    for r in 1..bounds.len() - 1 {
        let (lo, hi) = (bounds[r], bounds[r + 1]);
        let t = hi - lo;
        // Encoding on the copy keeps it a transform, not a byte memcpy.
        for (d, &x) in buf[..t].iter_mut().zip(data[lo..hi].iter()) {
            *d = f64::from_bits(sq_key(x));
        }
        sq_merge_back(data, &buf, lo, t);
    }
}

/// Raw (unencoded) tail data[i0..]: LSD-radix its keys into `buf` using the
/// tail region as the other buffer, then merge it in from the back.
#[inline(never)]
fn seq_tail_f<const CAP: usize>(data: &mut [f64], i0: usize) {
    let n = data.len();
    let t = n - i0;
    for x in data[i0..].iter_mut() {
        *x = f64::from_bits(sq_key(*x));
    }
    let mut tmin = u64::MAX;
    let mut tmax = 0u64;
    for x in &data[i0..] {
        let k = x.to_bits();
        tmin = tmin.min(k);
        tmax = tmax.max(k);
    }
    let span = tmax - tmin;
    let bits = 64 - span.leading_zeros() as usize;
    let mut passes = ((bits + 10) / 11).max(1);
    if passes % 2 == 0 {
        passes += 1;
    }
    let w = (bits + passes - 1) / passes;
    let mask = (1u64 << w) - 1;
    let z = data[0];
    let mut buf = [z; CAP];
    let mut in_buf = false;
    for p in 0..passes {
        let shift = p * w;
        let mut cnt = [0u32; 2048];
        let (_, tl) = data.split_at_mut(i0);
        {
            let src: &[f64] = if in_buf { &buf[..t] } else { tl };
            for x in src {
                cnt[((x.to_bits() - tmin) >> shift & mask) as usize] += 1;
            }
        }
        let mut sum = 0u32;
        for c in cnt[..(mask as usize + 1)].iter_mut() {
            let v = *c;
            *c = sum;
            sum += v;
        }
        if in_buf {
            for &x in &buf[..t] {
                let d = ((x.to_bits() - tmin) >> shift & mask) as usize;
                tl[cnt[d] as usize] = x;
                cnt[d] += 1;
            }
        } else {
            for &x in tl.iter() {
                let d = ((x.to_bits() - tmin) >> shift & mask) as usize;
                buf[cnt[d] as usize] = x;
                cnt[d] += 1;
            }
        }
        in_buf = !in_buf;
    }
    sq_merge_back(data, &buf, i0, t);
}

/// Compacts a nondecreasing subsequence to the front and moves the values
/// that break it (early-moved large ones or late-moved small ones) behind it.
/// Returns the kept length, or 0 with the input order restored when more than
/// CAP values would be extracted or the sampled descent rate looks random.
#[inline(never)]
fn extract_ordered_f<const CAP: usize>(data: &mut [f64]) -> usize {
    let n = data.len();
    if n < 4096 || n - CAP < n / 2 {
        return 0;
    }
    let step = (n - 1) / 64;
    let mut desc = 0;
    for q in 0..64 {
        let p = q * step;
        desc += (sq_key(data[p + 1]) < sq_key(data[p])) as usize;
    }
    if !(4..=24).contains(&desc) {
        return 0;
    }
    let z = data[0];
    let mut ext = [z; CAP];
    let mut e = 0;
    let mut k = 1;
    let mut last = sq_key(data[0]);
    for i in 1..n {
        let x = data[i];
        let kx = sq_key(x);
        if kx >= last {
            data[k] = x;
            k += 1;
            last = kx;
            continue;
        }
        // Up to 4 trailing kept values above x are early-moved outliers if
        // dropping them lets x extend the subsequence; otherwise x itself
        // moved late.
        let mut j = 1;
        while j <= 4 && j < k && kx < sq_key(data[k - 1 - j]) {
            j += 1;
        }
        let drop = j <= 4;
        let take = if drop { j } else { 1 };
        if e + take > CAP {
            // data[k..i] is the gap left by the e extracted values.
            data[k..k + e].copy_from_slice(&ext[..e]);
            return 0;
        }
        if drop {
            ext[e..e + j].copy_from_slice(&data[k - j..k]);
            k -= j;
            data[k] = x;
            k += 1;
            last = kx;
        } else {
            ext[e] = x;
        }
        e += take;
    }
    data[k..].copy_from_slice(&ext[..e]);
    k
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

#[inline(never)]
fn sort_float_1m_100k_nfu(data: &mut [f64], scratch: &mut [u8]) {
    if neon_adaptive_runs_f(data, scratch) {
        return;
    }
    sort_float_1m_100k_fbody(data, scratch);
}

#[inline(always)]
fn nf_key(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ ((((b as i64) >> 63) as u64) | (1u64 << 63))
}

#[inline(never)]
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
                hi += data[hi - 1..].windows(2).position(|w| !(nf_key(w[1]) <= nf_key(w[0]))).unwrap_or(n - hi);
                data[lo..hi].reverse();
            } else {
                hi += 1;
                hi += data[hi - 1..].windows(2).position(|w| !(nf_key(w[1]) >= nf_key(w[0]))).unwrap_or(n - hi);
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
        sort_float_1m_100k_fbody(&mut data[first_asc_end..], scratch);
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

#[cold]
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
        while l + 8 <= m && r + 8 <= slen {
            let bv = buf[l];
            let sv = slice[r];
            let bk = nf_key(bv);
            let sk = nf_key(sv);
            if nf_key(buf[l + 7]) <= sk {
                if l + 16 <= m && nf_key(buf[l + 15]) <= sk {
                    slice[dst..dst + 16].copy_from_slice(&buf[l..l + 16]);
                    l += 16;
                    dst += 16;
                } else {
                    slice[dst..dst + 8].copy_from_slice(&buf[l..l + 8]);
                    l += 8;
                    dst += 8;
                }
            } else if nf_key(slice[r + 7]) < bk {
                if r + 16 <= slen && nf_key(slice[r + 15]) < bk {
                    slice.copy_within(r..r + 16, dst);
                    r += 16;
                    dst += 16;
                } else {
                    slice.copy_within(r..r + 8, dst);
                    r += 8;
                    dst += 8;
                }
            } else if nf_key(buf[l + 3]) <= sk {
                slice[dst..dst + 4].copy_from_slice(&buf[l..l + 4]);
                l += 4;
                dst += 4;
            } else if nf_key(slice[r + 3]) < bk {
                slice.copy_within(r..r + 4, dst);
                r += 4;
                dst += 4;
            } else if bk <= sk {
                slice[dst] = bv;
                l += 1;
                dst += 1;
            } else {
                slice[dst] = sv;
                r += 1;
                dst += 1;
            }
        }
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
        while l >= 8 && r >= 8 {
            let sv = slice[l - 1];
            let bv = buf[r - 1];
            let sk = nf_key(sv);
            let bk = nf_key(bv);
            if nf_key(slice[l - 8]) > bk {
                if l >= 16 && nf_key(slice[l - 16]) > bk {
                    slice.copy_within(l - 16..l, dst - 16);
                    l -= 16;
                    dst -= 16;
                } else {
                    slice.copy_within(l - 8..l, dst - 8);
                    l -= 8;
                    dst -= 8;
                }
            } else if nf_key(buf[r - 8]) >= sk {
                if r >= 16 && nf_key(buf[r - 16]) >= sk {
                    slice[dst - 16..dst].copy_from_slice(&buf[r - 16..r]);
                    r -= 16;
                    dst -= 16;
                } else {
                    slice[dst - 8..dst].copy_from_slice(&buf[r - 8..r]);
                    r -= 8;
                    dst -= 8;
                }
            } else if nf_key(slice[l - 4]) > bk {
                slice.copy_within(l - 4..l, dst - 4);
                l -= 4;
                dst -= 4;
            } else if nf_key(buf[r - 4]) >= sk {
                slice[dst - 4..dst].copy_from_slice(&buf[r - 4..r]);
                r -= 4;
                dst -= 4;
            } else if sk > bk {
                l -= 1;
                dst -= 1;
                slice[dst] = sv;
            } else {
                r -= 1;
                dst -= 1;
                slice[dst] = bv;
            }
        }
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

#[inline(never)]
fn sort_float_1m_100k_brp(data: &mut [f64], scratch: &mut [u8]) {
    if nfu_try(data, scratch, sort_float_1m_100k_nfu) {
        return;
    }
    sort_float_1m_100k_nfu(data, scratch);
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

#[inline(never)]
pub fn sort_float_1m_100k(data: &mut [f64], scratch: &mut [u8]) {
    if brp_try_f(data, scratch, sort_float_1m_100k_brp) {
        return;
    }
    sort_float_1m_100k_brp(data, scratch);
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



//! High-throughput Scale-tier integer specialist:
//! - Fast vectorized sorted/reversed early exit (O(1) on random data)
//! - 128-run natural run detector + 64 KiB stack-buffered merge (catches organ_pipe, sawtooth, sorted_runs)
//! - Fast append_tail detector (sorts only disordered tail + merges)
//! - Sampled nearly-sorted partial insertion
//! - Fused min/max/diff -> 4-lane counting sort
//! - 4-lane overlapped MSD radix + L1/L2 buffered MSD for sub-buckets <= 16384 (2 passes total!)

#[inline(never)]
fn sort_int_10g_10g_rbody(data: &mut [i64], scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n <= 32 {
        insertion(data);
        return;
    }
    // Fast vectorized sorted / reversed check (exits at i=1 on random data in ~2ns)
    if data[0] <= data[1] && is_ordered_blk::<false>(data) {
        return;
    }
    if data[0] >= data[1] && is_ordered_blk::<true>(data) {
        data.reverse();
        return;
    }
    if nibble_runs(data, scratch) {
        return;
    }

    // O(1)-exit natural run & append_tail detector (up to 128 runs).
    let mut ends = [0usize; 129];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    while lo < n && runs < 128 {
        let mut hi = lo + 1;
        if hi < n {
            if data[hi] < data[hi - 1] {
                hi += 1;
                while hi < n && data[hi] < data[hi - 1] {
                    hi += 1;
                }
                data[lo..hi].reverse();
            } else {
                hi += 1;
                while hi < n && data[hi] >= data[hi - 1] {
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
    }

    if lo == n {
        if runs <= 1 {
            return;
        }
        merge_all_runs(data, &mut ends, runs);
        return;
    }

    // Detect append_tail: >= 75% sorted prefix followed by disordered tail.
    if first_asc_end >= n - n / 4 && first_asc_end < n {
        sort_general(&mut data[first_asc_end..], scratch);
        merge_two(data, first_asc_end);
        return;
    }

    // Sampled nearly-sorted check (O(1) cost).
    if n >= 4096 && sampled_nearly_sorted(data) && partial_insertion(data, n * 2) {
        return;
    }

    sort_general(data, scratch);
}

#[inline(never)]
fn sort_general(data: &mut [i64], scratch: &mut [u8]) {
    let n = data.len();
    if n <= 32 {
        insertion(data);
        return;
    }
    if n >= 65536 && sample_has_dups(data) {
        quicksort(data);
        return;
    }
    let mut min = data[0];
    let mut max = min;
    let first_key = (min as u64) ^ (1u64 << 63);
    let mut diff = 0u64;
    for &x in data.iter() {
        if x < min {
            min = x;
        }
        if x > max {
            max = x;
        }
        diff |= ((x as u64) ^ (1u64 << 63)) ^ first_key;
    }
    if diff == 0 {
        return;
    }
    let range = (max as u64).wrapping_sub(min as u64);
    if range == (n as u64 - 1) && place_dense_permutation(data, min) {
        return;
    }
    if range < 16384 && n <= u32::MAX as usize {
        count_range_4lane(data, min, range as usize + 1);
        return;
    }
    if n >= (1 << 22) && scratch.len() / 8 >= n {
        oop_msd(data, scratch, min, max);
        return;
    }
    if n <= 24576 {
        msd_stack_buffered(data, diff);
        return;
    }
    msd_radix(data, diff);
}

#[inline(never)]
fn merge_all_runs(data: &mut [i64], ends: &mut [usize; 129], mut runs: usize) {
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut lo = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            merge_two(&mut data[lo..hi], mid - lo);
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

#[inline(never)]
fn merge_two(data: &mut [i64], mid: usize) {
    let mut buf = [0i64; 24576]; // 192 KiB stack buffer
    let mut stack = [(0usize, 0usize, 0usize); 128];
    stack[0] = (0, mid, data.len());
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, mid, hi) = stack[sp];
        if lo == mid || mid == hi || data[mid - 1] <= data[mid] {
            continue;
        }
        let left_len = mid - lo;
        let right_len = hi - mid;
        if left_len <= buf.len() {
            buf[..left_len].copy_from_slice(&data[lo..mid]);
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a < left_len && b < hi {
                if data[b] < buf[a] {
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
        if right_len <= buf.len() {
            buf[..right_len].copy_from_slice(&data[mid..hi]);
            let mut a = mid;
            let mut b = right_len;
            let mut out = hi;
            while a > lo && b > 0 {
                out -= 1;
                if data[a - 1] > buf[b - 1] {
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
        if left_len > right_len {
            first = lo + left_len / 2;
            let pivot = data[first];
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m] < pivot {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            second = a;
        } else {
            second = mid + right_len / 2;
            let pivot = data[second];
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m] <= pivot {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            first = a;
        }
        data[first..second].rotate_left(mid - first);
        let new_mid = first + (second - mid);
        let l1 = new_mid - lo;
        let l2 = hi - new_mid;
        if l1 > l2 {
            if first > lo && new_mid > first {
                stack[sp] = (lo, first, new_mid);
                sp += 1;
            }
            if second > new_mid && hi > second {
                stack[sp] = (new_mid, second, hi);
                sp += 1;
            }
        } else {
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
}

#[inline(never)]
fn count_range_4lane(data: &mut [i64], min: i64, range: usize) {
    let mut counts = [0u32; 16384];
    let chunks = data.chunks_exact(4);
    let rem = chunks.remainder();
    for c in chunks {
        counts[(c[0] as u64).wrapping_sub(min as u64) as usize] += 1;
        counts[(c[1] as u64).wrapping_sub(min as u64) as usize] += 1;
        counts[(c[2] as u64).wrapping_sub(min as u64) as usize] += 1;
        counts[(c[3] as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    for &x in rem {
        counts[(x as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    let mut out = 0;
    for (offset, &count) in counts[..range].iter().enumerate() {
        if count != 0 {
            let value = min.wrapping_add(offset as i64);
            let end = out + count as usize;
            data[out..end].fill(value);
            out = end;
        }
    }
}

/// Fast 8-bit buffered MSD radix for slices <= 16384 elements (128 KiB stack).
/// Typically finishes in 1 buffered pass + L1 insertion sort!
#[inline(never)]
fn msd_stack_buffered(all: &mut [i64], root_diff: u64) {
    let mut buf = [0i64; 24576]; // 192 KiB stack
    let mut stack = [(0usize, 0usize, 0u64); 512];
    stack[0] = (0, all.len(), root_diff);
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff) = stack[sp];
        let slice = &mut all[lo..hi];
        let n = slice.len();
        if n <= 32 {
            insertion(slice);
            continue;
        }
        if diff == 0 {
            let first = (slice[0] as u64) ^ (1u64 << 63);
            for &x in slice.iter() {
                diff |= ((x as u64) ^ (1u64 << 63)) ^ first;
            }
            if diff == 0 {
                continue;
            }
        }
        let highest = 63 - diff.leading_zeros();
        let shift = highest.saturating_sub(7);
        let next_diff = diff & !((0xffu64) << shift);

        let mut counts = [0u16; 256];
        for &x in slice.iter() {
            counts[((((x as u64) ^ (1u64 << 63)) >> shift) & 0xff) as usize] += 1;
        }
        let mut offsets = [0u16; 256];
        let mut sum = 0u16;
        let mut non_empty = 0usize;
        for b in 0..256 {
            let c = counts[b];
            offsets[b] = sum;
            sum += c;
            if c > 0 {
                non_empty += 1;
            }
        }
        if non_empty <= 1 {
            if next_diff != 0 {
                stack[sp] = (lo, hi, next_diff);
                sp += 1;
            }
            continue;
        }
        for &x in slice.iter() {
            let b = ((((x as u64) ^ (1u64 << 63)) >> shift) & 0xff) as usize;
            let dst = offsets[b] as usize;
            offsets[b] += 1;
            buf[dst] = x;
        }
        slice.copy_from_slice(&buf[..n]);
        if next_diff == 0 {
            continue;
        }
        let mut start = 0usize;
        for b in 0..256 {
            let len = counts[b] as usize;
            let end = start + len;
            if len > 1 {
                if len <= 32 {
                    insertion(&mut slice[start..end]);
                } else if sp < stack.len() {
                    stack[sp] = (lo + start, lo + end, next_diff);
                    sp += 1;
                } else {
                    heapsort(&mut slice[start..end]);
                }
            }
            start = end;
        }
    }
}

#[inline(never)]
fn msd_radix(data: &mut [i64], root_diff: u64) {
    let mut stack = [(0usize, 0usize, 0u64); 2048];
    stack[0] = (0, data.len(), root_diff);
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff) = stack[sp];
        let slice = &mut data[lo..hi];
        let n = slice.len();
        if n <= 32 {
            insertion(slice);
            continue;
        }
        if diff == 0 {
            let mut mn = slice[0];
            let mut mx = mn;
            let first = (mn as u64) ^ (1u64 << 63);
            for &x in slice.iter() {
                if x < mn { mn = x; }
                if x > mx { mx = x; }
                diff |= ((x as u64) ^ (1u64 << 63)) ^ first;
            }
            if diff == 0 {
                continue;
            }
            let range = (mx as u64).wrapping_sub(mn as u64);
            if range < 16384 && n <= u32::MAX as usize {
                count_range_4lane(slice, mn, range as usize + 1);
                continue;
            }
        }
        if n <= 24576 {
            msd_stack_buffered(slice, diff);
            continue;
        }
        let highest = 63 - diff.leading_zeros();
        let shift = highest.saturating_sub(5);
        let next_diff = diff & !((0x3fu64) << shift);

        // 4-lane 64-bucket histogram (fits in 64-entry L1 dTLB!)
        let mut c0 = [0usize; 64];
        let mut c1 = [0usize; 64];
        let mut c2 = [0usize; 64];
        let mut c3 = [0usize; 64];
        let chunks = slice.chunks_exact(4);
        let rem = chunks.remainder();
        for ch in chunks {
            c0[((((ch[0] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize] += 1;
            c1[((((ch[1] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize] += 1;
            c2[((((ch[2] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize] += 1;
            c3[((((ch[3] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize] += 1;
        }
        for &x in rem {
            c0[((((x as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize] += 1;
        }
        let mut next = [0usize; 64];
        let mut ends = [0usize; 64];
        let mut sum = 0usize;
        let mut non_empty = 0usize;
        for b in 0..64 {
            let cnt = c0[b] + c1[b] + c2[b] + c3[b];
            next[b] = sum;
            sum += cnt;
            ends[b] = sum;
            if cnt > 0 {
                non_empty += 1;
            }
        }
        if non_empty <= 1 {
            if next_diff != 0 {
                stack[sp] = (lo, hi, 0);
                sp += 1;
            }
            continue;
        }

        // 4-lane overlapped cycle chasing across 64 L1-dTLB-friendly buckets
        for bucket in 0..64 {
            while ends[bucket] - next[bucket] >= 4 {
                let base = next[bucket];
                let mut vals = [slice[base], slice[base + 1], slice[base + 2], slice[base + 3]];
                let mut dests = [
                    ((((vals[0] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize,
                    ((((vals[1] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize,
                    ((((vals[2] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize,
                    ((((vals[3] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize,
                ];
                next[bucket] += 4;
                while dests[0] != bucket || dests[1] != bucket || dests[2] != bucket || dests[3] != bucket {
                    for lane in 0..4 {
                        let d = dests[lane];
                        if d != bucket {
                            let pos = next[d];
                            next[d] = pos + 1;
                            vals[lane] = core::mem::replace(&mut slice[pos], vals[lane]);
                            dests[lane] = ((((vals[lane] as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize;
                        }
                    }
                }
                slice[base] = vals[0];
                slice[base + 1] = vals[1];
                slice[base + 2] = vals[2];
                slice[base + 3] = vals[3];
            }
            while next[bucket] < ends[bucket] {
                let idx = next[bucket];
                let mut val = slice[idx];
                let mut dest = ((((val as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize;
                if dest != bucket {
                    while dest != bucket {
                        let pos = next[dest];
                        next[dest] = pos + 1;
                        val = core::mem::replace(&mut slice[pos], val);
                        dest = ((((val as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize;
                    }
                    slice[idx] = val;
                }
                next[bucket] += 1;
            }
        }

        if next_diff == 0 {
            continue;
        }
        let mut start = 0usize;
        for b in 0..64 {
            let end = ends[b];
            let len = end - start;
            if len > 1 {
                if len <= 32 {
                    insertion(&mut slice[start..end]);
                } else if len <= 24576 {
                    msd_stack_buffered(&mut slice[start..end], next_diff);
                } else if sp < stack.len() {
                    // Pass 0 so large skewed sub-buckets (Zipf!) recompute exact diff & range!
                    stack[sp] = (lo + start, lo + end, 0);
                    sp += 1;
                } else {
                    heapsort(&mut slice[start..end]);
                }
            }
            start = end;
        }
    }
}

#[inline(always)]
fn sampled_nearly_sorted(data: &[i64]) -> bool {
    let stride = (data.len() - 1) / 256;
    let mut inversions = 0usize;
    for sample in 0..256 {
        let i = 1 + sample * stride;
        if sample != 0 && data[i - stride] >= data[i] {
            return false;
        }
        if data[i - 1] > data[i] {
            inversions += 1;
            if inversions > 32 {
                return false;
            }
        }
    }
    true
}

#[inline(never)]
fn partial_insertion(data: &mut [i64], limit: usize) -> bool {
    let mut moves = 0usize;
    for i in 1..data.len() {
        let v = data[i];
        if v < data[i - 1] {
            let mut j = i;
            while j > 0 && v < data[j - 1] {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
            moves += i - j;
            if moves > limit {
                return false;
            }
        }
    }
    true
}

#[inline(always)]
fn insertion(data: &mut [i64]) {
    for i in 1..data.len() {
        let v = data[i];
        if v < data[i - 1] {
            let mut j = i;
            while j > 0 && v < data[j - 1] {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
        }
    }
}

#[inline(never)]
fn heapsort(data: &mut [i64]) {
    let n = data.len();
    for start in (0..n / 2).rev() {
        sift(data, start, n);
    }
    for end in (1..n).rev() {
        data.swap(0, end);
        sift(data, 0, end);
    }
}

#[inline(always)]
fn sift(data: &mut [i64], mut root: usize, end: usize) {
    while root * 2 + 1 < end {
        let mut child = root * 2 + 1;
        if child + 1 < end && data[child] < data[child + 1] {
            child += 1;
        }
        if data[root] >= data[child] {
            break;
        }
        data.swap(root, child);
        root = child;
    }
}

#[inline(never)]
fn place_dense_permutation(data: &mut [i64], min: i64) -> bool {
    let n = data.len();
    for i in 0..n {
        let target = min.wrapping_add(i as i64);
        while data[i] != target {
            let v = data[i];
            let dst = (v as u64).wrapping_sub(min as u64) as usize;
            if dst >= n || data[dst] == v {
                return false;
            }
            data.swap(i, dst);
        }
    }
    true
}

// Check independent comparisons in blocks so the compiler can vectorize long
// ordered stretches while random data still exits within the first block.
fn is_ordered_blk<const DESC: bool>(data: &[i64]) -> bool {
    let mut start = 0;
    while start + 32 < data.len() {
        let block = &data[start..start + 33];
        let mut ordered = true;
        for i in 0..32 {
            ordered &= if DESC { block[i] >= block[i + 1] } else { block[i] <= block[i + 1] };
        }
        if !ordered {
            return false;
        }
        start += 32;
    }
    data[start..].windows(2).all(|w| if DESC { w[0] >= w[1] } else { w[0] <= w[1] })
}

// A few strictly ascending runs (at most 15) mean each key occurs at most 15
// times, so 4-bit counts over the key range fit in half a byte per key.
// Counting then rebuilds the output in two linear passes. Anything else
// (a repeated key inside a run, too many runs, too wide a range) returns
// false before the slice is modified.
#[inline(never)]
fn nibble_runs(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let mut descents = 0usize;
    let mut min = data[0];
    let mut max = data[0];
    for i in 1..n {
        let (a, b) = (data[i - 1], data[i]);
        if b == a {
            return false;
        }
        if b < a {
            descents += 1;
            if descents >= 15 {
                return false;
            }
        }
        min = min.min(b);
        max = max.max(b);
    }
    let range = (max as u64).wrapping_sub(min as u64);
    if range >= (scratch.len() as u64).saturating_mul(2) || range >= 4 * n as u64 {
        return false;
    }
    let bytes = (range as usize) / 2 + 1;
    let counts = &mut scratch[..bytes];
    counts.fill(0);
    for &x in data.iter() {
        let at = (x as u64).wrapping_sub(min as u64) as usize;
        counts[at >> 1] += 1 << ((at & 1) * 4);
    }
    let mut out = 0usize;
    for (i, &c) in counts.iter().enumerate() {
        if c == 0 {
            continue;
        }
        let v = (min as u64).wrapping_add(2 * i as u64) as i64;
        let lo = (c & 15) as usize;
        let hi = (c >> 4) as usize;
        // Speculative fixed-width stores: later keys overwrite the excess.
        if out + 16 <= n && lo <= 8 && hi <= 8 {
            data[out..out + 8].fill(v);
            out += lo;
            data[out..out + 8].fill(v.wrapping_add(1));
            out += hi;
        } else {
            data[out..out + lo].fill(v);
            out += lo;
            data[out..out + hi].fill(v.wrapping_add(1));
            out += hi;
        }
    }
    true
}

/// Ascending runs that all repeat the first run (the last may be a prefix of it):
/// the merge writes each first-run key once per run that contains it. Verified
/// bitwise, then expanded in place from the back (output start of key p is at least
/// p, so unread keys are never overwritten).
#[inline(never)]
fn repeated_runs_i(data: &mut [i64], bounds: &[usize]) -> bool {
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
        if c.iter().zip(head.iter()).any(|(a, b)| a != b) {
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
/// of the first key), check the first run ascends, then `repeated_runs_i` verifies
/// every copy and expands in place.
#[inline(never)]
fn repeated_scan_i(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let first = data[0];
    let mut len = 0;
    // Shortest candidate period first: a multiple of the true period also lands
    // on a copy of the first key but its first "run" does not ascend.
    for r in (2..=16).rev() {
        let l = (n + r - 1) / r;
        if data[l] == first && data[l] < data[l - 1] {
            len = l;
            break;
        }
    }
    if len == 0 || data[..len].windows(2).any(|p| p[1] < p[0]) {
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
    repeated_runs_i(data, &bounds[..runs + 1])
}

/// Reversed inputs are reversed in one checked pass; everything else takes the
/// unchanged specialist.
#[inline(never)]
pub fn sort_int_10g_10g(data: &mut [i64], scratch: &mut [u8]) {
    if reverse_if_descending_i(data) {
        return;
    }
    sort_int_10g_10g_rbody(data, scratch);
}

/// Non-ascending inputs are reversed in a single pass that checks order while
/// it swaps from both ends; the first out-of-order pair undoes the swaps made
/// so far and returns false with the input unchanged.
#[inline(never)]
fn reverse_if_descending_i(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < (1 << 23) || data[0] < data[1] || data[n - 2] < data[n - 1] || data[0] < data[n - 1] {
        return false;
    }
    let (mut i, mut j) = (0usize, n - 1);
    while i < j {
        let (a, a1, b0, b) = (data[i], data[i + 1], data[j - 1], data[j]);
        if a < a1 || b0 < b {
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
fn qs_median3(v: &[i64], a: usize, b: usize, c: usize) -> usize {
    let x = v[a] < v[b];
    let y = v[a] < v[c];
    if x == y {
        let z = v[b] < v[c];
        if z ^ x { c } else { b }
    } else {
        a
    }
}

fn qs_median3_rec(v: &[i64], mut a: usize, mut b: usize, mut c: usize, n: usize) -> usize {
    if n * 8 >= 64 {
        let n8 = n / 8;
        a = qs_median3_rec(v, a, a + n8 * 4, a + n8 * 7, n8);
        b = qs_median3_rec(v, b, b + n8 * 4, b + n8 * 7, n8);
        c = qs_median3_rec(v, c, c + n8 * 4, c + n8 * 7, n8);
    }
    qs_median3(v, a, b, c)
}

#[inline(always)]
fn choose_pivot(v: &[i64]) -> usize {
    let len = v.len();
    let l8 = len / 8;
    if len < 64 {
        qs_median3(v, 0, l8 * 4, l8 * 7)
    } else {
        qs_median3_rec(v, 0, l8 * 4, l8 * 7, l8)
    }
}

/// Branchless Lomuto: moves elements with `pred` to the front, returns their count.
#[inline(always)]
fn partition_lt(v: &mut [i64], pivot: i64) -> usize {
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
fn partition_le(v: &mut [i64], pivot: i64) -> usize {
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
fn qs_insertion(v: &mut [i64]) {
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

fn qs_heapsort(v: &mut [i64]) {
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

fn qs(mut v: &mut [i64], mut ancestor: Option<i64>, mut limit: u32) {
    loop {
        let n = v.len();
        if n <= 20 {
            qs_insertion(v);
            return;
        }
        if limit == 0 {
            qs_heapsort(v);
            return;
        }
        limit -= 1;
        let pidx = choose_pivot(v);
        let pivot = v[pidx];
        v.swap(0, pidx);
        if let Some(a) = ancestor {
            if !(a < pivot) {
                let le = partition_le(&mut v[1..], pivot);
                let rest = core::mem::take(&mut v);
                v = &mut rest[le + 1..];
                ancestor = None;
                continue;
            }
        }
        let mid = partition_lt(&mut v[1..], pivot);
        v.swap(0, mid);
        let rest = core::mem::take(&mut v);
        let (left, right) = rest.split_at_mut(mid);
        qs(left, ancestor, limit);
        ancestor = Some(pivot);
        v = &mut right[1..];
    }
}

fn quicksort(v: &mut [i64]) {
    let limit = 2 * (usize::BITS - v.len().leading_zeros());
    qs(v, None, limit);
}

/// Sample 512 keys; true if any value repeats (duplicate-heavy inputs go to quicksort).
#[inline(never)]
fn sample_has_dups(data: &[i64]) -> bool {
    let n = data.len();
    let mut s = [0i64; 512];
    let step = n / 512;
    for k in 0..512 {
        s[k] = data[k * step + (k * 7919) % step.max(1)];
    }
    qs_insertion(&mut s);
    let mut d = 0;
    for k in 1..512 {
        d += (s[k] == s[k - 1]) as usize;
    }
    d >= 2
}

/// Out-of-place MSD radix through caller scratch: one global 8..13-bit scatter
/// of `x - min` into scratch, then a cache-resident 8-bit scatter of each bucket
/// back into place, then tiny leaves.
#[inline(never)]
fn oop_msd(data: &mut [i64], scratch: &mut [u8], min: i64, max: i64) {
    let n = data.len();
    // Wider first digits keep second-level buckets cache-resident as n grows.
    let lg = usize::BITS - 1 - n.leading_zeros();
    let b1: u32 = lg.saturating_sub(13).clamp(8, 12).max(lg.saturating_sub(15).min(13));
    let nb = 1usize << b1;
    let s = &mut scratch[..n * 8];
    let kmin = (min as u64) ^ (1u64 << 63);
    let kmax = (max as u64) ^ (1u64 << 63);
    let mut top = 64 - (kmax - kmin).leading_zeros();
    let mut mk = kmin;
    loop {
        let sh2 = top.saturating_sub(b1 + 8);
        mk = if sh2 == 0 { kmin } else { kmin & !((1u64 << sh2) - 1) };
        let t = 64 - (kmax - mk).leading_zeros();
        if t == top {
            break;
        }
        top = t;
    }
    let sh1 = top.saturating_sub(b1);
    let mut c1 = [0u32; 8192];
    for &x in data.iter() {
        c1[(((((x as u64) ^ (1u64 << 63)) - mk) >> sh1) as usize) & (nb - 1)] += 1;
    }
    let mut o1 = [0u32; 8192];
    let mut acc = 0u32;
    for b in 0..nb {
        o1[b] = acc;
        acc += c1[b];
    }
    let mut w = o1;
    for &x in data.iter() {
        let d = (((((x as u64) ^ (1u64 << 63)) - mk) >> sh1) as usize) & (nb - 1);
        let p = w[d] as usize * 8;
        w[d] += 1;
        s[p..p + 8].copy_from_slice(&x.to_le_bytes());
    }
    let sh2 = top.saturating_sub(b1 + 8);
    let leaf = if sh2 == 0 { 0 } else { (1u64 << sh2) - 1 };
    let mut buf = [0i64; 4096];
    for b in 0..nb {
        let lo = o1[b] as usize;
        let hi = lo + c1[b] as usize;
        if hi == lo {
            continue;
        }
        let src = &s[lo * 8..hi * 8];
        let dst = &mut data[lo..hi];
        if sh1 == 0 || hi - lo <= 32 {
            for (d, c) in dst.iter_mut().zip(src.chunks_exact(8)) {
                *d = i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            }
            if sh1 != 0 {
                insertion(dst);
            }
            continue;
        }
        let mut c2 = [0usize; 256];
        for c in src.chunks_exact(8) {
            let x = i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            c2[(((((x as u64) ^ (1u64 << 63)) - mk) >> sh2) & 0xff) as usize] += 1;
        }
        let mut o2 = [0usize; 256];
        let mut a2 = 0usize;
        for k in 0..256 {
            o2[k] = a2;
            a2 += c2[k];
        }
        let mut w2 = o2;
        for c in src.chunks_exact(8) {
            let x = i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            let d = (((((x as u64) ^ (1u64 << 63)) - mk) >> sh2) & 0xff) as usize;
            dst[w2[d]] = x;
            w2[d] += 1;
        }
        if leaf == 0 {
            continue;
        }
        for k in 0..256 {
            let m = c2[k];
            if m <= 1 {
                continue;
            }
            let sub = &mut dst[o2[k]..o2[k] + m];
            if m <= 32 {
                insertion(sub);
            } else if m <= 4096 {
                oop_leaf(sub, leaf, &mut buf);
            } else {
                quicksort(sub);
            }
        }
    }
}

/// Sorts a leaf whose keys agree on every bit outside `mask`: one 8-bit
/// counting scatter through `buf`, then one insertion pass when every bucket
/// is tiny, else per-bucket recursion on the remaining bits.
fn oop_leaf(v: &mut [i64], mask: u64, buf: &mut [i64; 4096]) {
    let m = v.len();
    let top = 64 - mask.leading_zeros();
    let sh = top.saturating_sub(8);
    let mut c = [0u16; 256];
    for &x in v.iter() {
        c[((((x as u64) ^ (1u64 << 63)) >> sh) & 0xff) as usize] += 1;
    }
    let mut o = [0u16; 256];
    let mut a = 0u16;
    let mut big = 0u16;
    for k in 0..256 {
        o[k] = a;
        a += c[k];
        if c[k] > big {
            big = c[k];
        }
    }
    let mut w = o;
    for &x in v.iter() {
        let k = ((((x as u64) ^ (1u64 << 63)) >> sh) & 0xff) as usize;
        buf[w[k] as usize] = x;
        w[k] += 1;
    }
    v.copy_from_slice(&buf[..m]);
    if sh == 0 {
        return;
    }
    if big <= 24 {
        insertion(v);
        return;
    }
    let rest = mask & ((1u64 << sh) - 1);
    for k in 0..256 {
        let len = c[k] as usize;
        if len <= 1 {
            continue;
        }
        let s = &mut v[o[k] as usize..o[k] as usize + len];
        if len <= 32 {
            insertion(s);
        } else {
            oop_leaf(s, rest, buf);
        }
    }
}


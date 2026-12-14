//! High-throughput Scale-tier integer specialist:
//! - Fast vectorized sorted/reversed early exit (O(1) on random data)
//! - 128-run natural run detector + 64 KiB stack-buffered merge (catches organ_pipe, sawtooth, sorted_runs)
//! - Fast append_tail detector (sorts only disordered tail + merges)
//! - Sampled nearly-sorted partial insertion
//! - Fused min/max/diff -> 4-lane counting sort
//! - 4-lane overlapped MSD radix + L1/L2 buffered MSD for sub-buckets <= 16384 (2 passes total!)

#[inline(never)]
fn sort_int_1g_100m_hbody(data: &mut [i64], scratch: &mut [u8]) {
    if repeated_scan_i(data) {
        return;
    }
    let n = data.len();
    if n < 2 {
        return;
    }
    if n <= 32 {
        insertion(data);
        return;
    }
    if n >= 4096 && nw4_sampled_nearly_sorted_i(data) && nw4_partial_insertion_i(data, n * 8) {
        return;
    }
    if n >= 65536 && nw4_sample_has_dups_i(data) {
        quicksort(data);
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
                while hi < n && data[hi] <= data[hi - 1] {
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
    if n >= 4096 && sampled_nearly_sorted(data) && partial_insertion(data, n / 2) {
        return;
    }

    if n >= 1 << 16 && seg_sort(data, scratch) {
        return;
    }
    sort_general(data, scratch);
}

#[inline(never)]
fn sort_general(data: &mut [i64], _scratch: &mut [u8]) {
    let n = data.len();
    if n <= 32 {
        insertion(data);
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
    if n <= 24576 {
        let mut buf = [0i64; 24576];
        msd_stack_buffered(data, diff, &mut buf);
        return;
    }
    radix_i(data, diff);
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
fn msd_stack_buffered(all: &mut [i64], root_diff: u64, buf: &mut [i64; 24576]) {
    let mut stack = [(0usize, 0usize, 0u64, true); 256];
    stack[0] = (0, all.len(), root_diff, true);
    let mut sp = 1usize;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff, in_all) = stack[sp];
        let n = hi - lo;
        if n <= 1 {
            if !in_all && n == 1 {
                all[lo] = buf[lo];
            }
            continue;
        }
        if n <= 32 {
            if !in_all {
                all[lo..hi].copy_from_slice(&buf[lo..hi]);
            }
            insertion(&mut all[lo..hi]);
            continue;
        }
        if diff == 0 {
            let src = if in_all { &all[lo..hi] } else { &buf[lo..hi] };
            let first = (src[0] as u64) ^ (1u64 << 63);
            for &x in src.iter() {
                diff |= ((x as u64) ^ (1u64 << 63)) ^ first;
            }
            if diff == 0 {
                if !in_all {
                    all[lo..hi].copy_from_slice(&buf[lo..hi]);
                }
                continue;
            }
        }
        let highest = 63 - diff.leading_zeros();
        let shift = highest.saturating_sub(7);
        let next_diff = diff & !((0xffu64) << shift);

        let mut counts = [0u16; 256];
        if in_all {
            for &x in &all[lo..hi] {
                counts[((((x as u64) ^ (1u64 << 63)) >> shift) & 0xff) as usize] += 1;
            }
        } else {
            for &x in &buf[lo..hi] {
                counts[((((x as u64) ^ (1u64 << 63)) >> shift) & 0xff) as usize] += 1;
            }
        }
        let mut offsets = [0usize; 256];
        let mut sum = lo;
        let mut non_empty = 0usize;
        let mut max_c = 0u16;
        for b in 0..256 {
            let c = counts[b];
            if c > max_c { max_c = c; }
            offsets[b] = sum;
            sum += c as usize;
            if c > 0 {
                non_empty += 1;
            }
        }
        if non_empty <= 1 {
            if next_diff != 0 && sp < stack.len() {
                stack[sp] = (lo, hi, next_diff, in_all);
                sp += 1;
            } else if !in_all {
                all[lo..hi].copy_from_slice(&buf[lo..hi]);
            }
            continue;
        }
        let mut w = offsets;
        if in_all {
            for &x in &all[lo..hi] {
                let d = ((((x as u64) ^ (1u64 << 63)) >> shift) & 0xff) as usize;
                buf[w[d]] = x;
                w[d] += 1;
            }
        } else {
            for &x in &buf[lo..hi] {
                let d = ((((x as u64) ^ (1u64 << 63)) >> shift) & 0xff) as usize;
                all[w[d]] = x;
                w[d] += 1;
            }
        }
        let next_in_all = !in_all;
        if shift == 0 || next_diff == 0 {
            if !next_in_all {
                all[lo..hi].copy_from_slice(&buf[lo..hi]);
            }
            continue;
        }
        // If every bucket is tiny (<= 24), one linear insertion pass finishes ALL buckets at once!
        if max_c <= 24 {
            if !next_in_all {
                all[lo..hi].copy_from_slice(&buf[lo..hi]);
            }
            insertion(&mut all[lo..hi]);
            continue;
        }
        for b in (0..256).rev() {
            let c = counts[b] as usize;
            if c == 0 { continue; }
            let blo = offsets[b];
            let bhi = blo + c;
            if c == 1 {
                if !next_in_all {
                    all[blo] = buf[blo];
                }
            } else if c <= 32 {
                if !next_in_all {
                    all[blo..bhi].copy_from_slice(&buf[blo..bhi]);
                }
                insertion(&mut all[blo..bhi]);
            } else if sp < stack.len() {
                stack[sp] = (blo, bhi, next_diff, next_in_all);
                sp += 1;
            } else {
                if !next_in_all {
                    all[blo..bhi].copy_from_slice(&buf[blo..bhi]);
                }
                heapsort(&mut all[blo..bhi]);
            }
        }
    }
}

#[inline(never)]
fn msd_radix(data: &mut [i64], root_diff: u64) {
    let mut buf = [0i64; 24576];
    let mut stack = [(0usize, 0usize, 0u64); 256];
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
            msd_stack_buffered(slice, diff, &mut buf);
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
                    msd_stack_buffered(&mut slice[start..end], next_diff, &mut buf);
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
            if inversions > 8 {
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

#[inline(never)]
pub fn sort_int_1g_100m(data: &mut [i64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_int_1g_100m_nb) {
        return;
    }
    sort_int_1g_100m_nb(data, scratch);
}

#[inline(never)]
fn sort_int_1g_100m_nb(data: &mut [i64], scratch: &mut [u8]) {
    if nfu_count_i(data, scratch, sort_int_1g_100m_hbody) {
        return;
    }
    sort_int_1g_100m_hbody(data, scratch);
}

/// O(1)-exit open-addressed stack hash counting for arbitrary 64-bit i64 inputs
/// with <= 4096 distinct values. Uses 96 KiB stack, zero heap, zero mutation on bailout.
#[inline(never)]
fn neon_few_unique_hash_i(data: &mut [i64]) -> Option<usize> {
    let n = data.len();
    if n < 2048 || n > u32::MAX as usize {
        return None;
    }
    // O(1) 256-sample strided probe: catches up to 4096 distinct keys (few_unique_pow) while exiting in <1us on uniform_random!
    {
        let mut pkeys = [0i64; 512];
        let mut pused = [0u8; 512];
        let mut pdist = 0usize;
        let step = (n / 256).max(1);
        let mut idx = 0usize;
        for _ in 0..256 {
            let k = data[idx];
            let mut s = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 55) as usize;
            loop {
                if pused[s] == 0 {
                    pused[s] = 1;
                    pkeys[s] = k;
                    pdist += 1;
                    break;
                }
                if pkeys[s] == k {
                    break;
                }
                s = (s + 1) & 511;
            }
            idx += step;
            if idx >= n { break; }
        }
        if pdist >= 254 {
            return None;
        }
    }

    let mut keys = [0i64; 8192];
    let mut counts = [0u32; 8192];
    let mut ordered = [0i64; 4096];
    let mut distinct = 0usize;
    let mut exc_cnt = 0usize;
    let max_exc = n / 4;

    for &k in data.iter() {
        let mut slot = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize;
        let mut probes = 0usize;
        let mut found = false;
        while counts[slot] != 0 {
            if keys[slot] == k {
                counts[slot] += 1;
                found = true;
                break;
            }
            probes += 1;
            if probes > 48 {
                break;
            }
            slot = (slot + 1) & 8191;
        }
        if !found {
            if counts[slot] == 0 && distinct < 4096 {
                keys[slot] = k;
                ordered[distinct] = k;
                distinct += 1;
                counts[slot] = 1;
            } else {
                exc_cnt += 1;
                if exc_cnt > max_exc {
                    return None;
                }
            }
        }
    }

    if exc_cnt > 0 {
        let mut dst = n;
        for i in (0..n).rev() {
            let k = data[i];
            let mut slot = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize;
            let mut probes = 0usize;
            let mut in_tbl = false;
            while counts[slot] != 0 {
                if keys[slot] == k {
                    in_tbl = true;
                    break;
                }
                probes += 1;
                if probes > 48 {
                    break;
                }
                slot = (slot + 1) & 8191;
            }
            if !in_tbl {
                dst -= 1;
                data[dst] = k;
            }
        }
    }

    for &gap in &[1750usize, 701, 301, 132, 57, 23, 10, 4, 1] {
        if gap >= distinct { continue; }
        for i in gap..distinct {
            let key = ordered[i];
            let mut j = i;
            while j >= gap && key < ordered[j - gap] {
                ordered[j] = ordered[j - gap];
                j -= gap;
            }
            ordered[j] = key;
        }
    }

    let mut out = 0usize;
    for &k in &ordered[..distinct] {
        let mut slot = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize;
        while keys[slot] != k {
            slot = (slot + 1) & 8191;
        }
        let end = out + counts[slot] as usize;
        data[out..end].fill(k);
        out = end;
    }

    Some(n - exc_cnt)
}
#[cold]
#[inline(never)]
fn nw4_sampled_nearly_sorted_i(data: &[i64]) -> bool {
    let n = data.len();
    let step = (n / 128).max(1);
    let mut c_inv = 0usize;
    let mut prev = data[0];
    let mut k = step;
    while k < n {
        let cur = data[k];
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
fn nw4_partial_insertion_i(data: &mut [i64], budget: usize) -> bool {
    let n = data.len();
    let mut shifts = 0usize;
    let early_n = n.min(8192);
    let early_budget = early_n * 8;
    for i in 1..early_n {
        let x = data[i];
        if x < data[i - 1] {
            let mut j = i;
            while j > 0 && x < data[j - 1] {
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
        if x < data[i - 1] {
            let mut j = i;
            while j > 0 && x < data[j - 1] {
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
fn nw4_sample_has_dups_i(data: &[i64]) -> bool {
    let n = data.len();
    let mut s = [0i64; 64];
    let step = n / 64;
    for i in 0..64 {
        s[i] = data[i * step];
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



/// One block repeated r (2..=16) times with a few changed elements: sort only
/// the first block, then expand it in place (backward) with the short leftover
/// tail and the exceptions. Anything else bails after a few sampled compares.
#[cold]
#[inline(never)]
fn brp_try(data: &mut [i64], scratch: &mut [u8], body: fn(&mut [i64], &mut [u8])) -> bool {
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
            let x = data[i];
            if x != data[i + bb] || x != data[i + (r - 1) * bb] {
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
    let mut xp = [0i64; 8];
    let mut ex = [0i64; 24];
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
            if src != dst {
                for (k, (&x, &y)) in dst.iter().zip(src.iter()).enumerate() {
                    if x != y {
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
            if xp[i] == xp[j] {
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
    let mut head = [0i64; 16];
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

#[inline(always)]
fn brp_ins(v: &mut [i64]) {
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

#[inline(always)]
fn brp_key(x: i64) -> i64 {
    x
}
#[inline(never)]
fn nfu_count_i_scan(data: &mut [i64], pairs: &mut [u8]) -> Option<(usize, usize)> {
    let n = data.len();
    if n < 2048 || n > u32::MAX as usize {
        return None;
    }
    // O(1) 256-sample strided probe: catches up to 4096 distinct keys (few_unique_pow) while exiting in <1us on uniform_random!
    {
        let mut pkeys = [0i64; 512];
        let mut pused = [0u8; 512];
        let mut pdist = 0usize;
        let step = (n / 256).max(1);
        let mut idx = 0usize;
        for _ in 0..256 {
            let k = data[idx];
            let mut s = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 55) as usize;
            loop {
                if pused[s] == 0 {
                    pused[s] = 1;
                    pkeys[s] = k;
                    pdist += 1;
                    break;
                }
                if pkeys[s] == k {
                    break;
                }
                s = (s + 1) & 511;
            }
            idx += step;
            if idx >= n { break; }
        }
        if pdist >= 254 {
            return None;
        }
    }

    let mut keys = [0i64; 8192];
    let mut counts = [0u32; 8192];
    let mut ordered = [0i64; 4096];
    let mut distinct = 0usize;
    let mut exc_cnt = 0usize;
    let max_exc = n / 4;

    // Exceptions are compacted into slots already consumed at the front.
    for i in 0..n {
        let k = data[i];
        let mut slot = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize;
        let mut probes = 0usize;
        let mut found = false;
        while counts[slot] != 0 {
            if keys[slot] == k {
                counts[slot] += 1;
                found = true;
                break;
            }
            probes += 1;
            if probes > 48 {
                break;
            }
            slot = (slot + 1) & 8191;
        }
        if !found {
            if counts[slot] == 0 && distinct < 4096 {
                keys[slot] = k;
                ordered[distinct] = k;
                distinct += 1;
                counts[slot] = 1;
            } else {
                data[exc_cnt] = k;
                exc_cnt += 1;
                if exc_cnt > max_exc {
                    // Give back a permutation: counted keys refill the consumed slots.
                    let mut w = exc_cnt;
                    for s in 0..8192 {
                        let c = counts[s] as usize;
                        if c != 0 {
                            data[w..w + c].fill(keys[s]);
                            w += c;
                        }
                    }
                    return None;
                }
            }
        }
    }

    for &gap in &[1750usize, 701, 301, 132, 57, 23, 10, 4, 1] {
        if gap >= distinct { continue; }
        for i in gap..distinct {
            let key = ordered[i];
            let mut j = i;
            while j >= gap && key < ordered[j - gap] {
                ordered[j] = ordered[j - gap];
                j -= gap;
            }
            ordered[j] = key;
        }
    }

    for (j, &k) in ordered[..distinct].iter().enumerate() {
        let mut slot = ((k as u64).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize;
        while keys[slot] != k {
            slot = (slot + 1) & 8191;
        }
        sc_put(pairs, 2 * j, k as u64);
        sc_put(pairs, 2 * j + 1, counts[slot] as u64);
    }
    Some((exc_cnt, distinct))
}

#[inline(always)]
fn sc_take(s: &[u8], i: usize) -> u64 {
    u64::from_ne_bytes(s[i * 8..i * 8 + 8].try_into().unwrap())
}

#[inline(always)]
fn sc_put(s: &mut [u8], i: usize, v: u64) {
    s[i * 8..i * 8 + 8].copy_from_slice(&v.to_ne_bytes());
}

/// Few distinct keys plus fresh exceptions (near_few_unique): one hashing pass
/// counts the keys and compacts the exceptions to the front, the exceptions are
/// sorted there, and one backward pass merges them with the counted keys. The
/// counting tables live in their own frame; only the sorted (key, count) pairs
/// stay, at the front of scratch.
#[inline(never)]
fn nfu_count_i(data: &mut [i64], scratch: &mut [u8], body: fn(&mut [i64], &mut [u8])) -> bool {
    const PAIRS: usize = 4096 * 16;
    if scratch.len() < 2 * PAIRS {
        return false;
    }
    let (pairs, rest) = scratch.split_at_mut(PAIRS);
    let (exc, distinct) = match nfu_count_i_scan(data, pairs) {
        Some(v) => v,
        None => return false,
    };
    let n = data.len();
    body(&mut data[..exc], rest);
    let mut w = n;
    let mut t = exc;
    for j in (0..distinct).rev() {
        let k = sc_take(pairs, 2 * j) as i64;
        let c = sc_take(pairs, 2 * j + 1) as usize;
        while t > 0 && data[t - 1] > k {
            t -= 1;
            w -= 1;
            data[w] = data[t];
        }
        data[w - c..w].fill(k);
        w -= c;
    }
    true
}

/// In-place MSD radix on the sign-flipped key: up to 10-bit digits, with 16
/// interleaved swap cycles per bucket so the cache misses of independent
/// cycles overlap. Buckets of at most 24576 elements are finished at once by
/// the stack-buffered radix; only larger buckets wait on the explicit stack.
#[inline(never)]
fn radix_i(data: &mut [i64], root_diff: u64) {
    if data.len() > u32::MAX as usize {
        rxi_heap(data);
        return;
    }
    let mut pending = [(0u32, 0u32); 2048];
    pending[0] = (0, data.len() as u32);
    let mut used = 1usize;
    let mut first = true;
    let mut counts = [0usize; 1024];
    let mut next = [0usize; 1024];
    let mut pp_buf = [0i64; 24576];
    while used > 0 {
        used -= 1;
        let (base, limit) = (pending[used].0 as usize, pending[used].1 as usize);
        let data = &mut data[base..limit];
        let different = if first {
            first = false;
            root_diff
        } else {
            let f = (data[0] as u64) ^ (1u64 << 63);
            let mut d = 0u64;
            for &x in data.iter() {
                d |= ((x as u64) ^ (1u64 << 63)) ^ f;
            }
            d
        };
        if different == 0 {
            continue;
        }
        if data.len() <= 24576 {
            msd_stack_buffered(data, different, &mut pp_buf);
            continue;
        }
        let bits = (usize::BITS - data.len().leading_zeros()).saturating_sub(3).clamp(2, 10);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let shift = (63 - different.leading_zeros()).saturating_sub(bits - 1);
        let digit = |value: i64| ((((value as u64) ^ (1u64 << 63)) >> shift) & mask) as usize;
        counts[..bins].fill(0);
        for &value in data.iter() {
            counts[digit(value)] += 1;
        }
        let mut sum = 0;
        for b in 0..bins {
            next[b] = sum;
            sum += counts[b];
        }
        let mut start = 0;
        for b in 0..bins {
            let end = start + counts[b];
            while next[b] < end && digit(data[next[b]]) == b {
                next[b] += 1;
            }
            if end - next[b] >= 16 {
                let first_hole = next[b];
                let mut values = [0i64; 16];
                values.copy_from_slice(&data[first_hole..first_hole + 16]);
                let mut holes: [usize; 16] = core::array::from_fn(|lane| first_hole + lane);
                let mut destinations = values.map(digit);
                next[b] += 16;
                let mut active = 16;
                while active != 0 {
                    for lane in 0..16 {
                        if holes[lane] == usize::MAX {
                            continue;
                        }
                        let dest = destinations[lane];
                        if dest == b {
                            data[holes[lane]] = values[lane];
                            while next[b] < end && digit(data[next[b]]) == b {
                                next[b] += 1;
                            }
                            if next[b] < end {
                                holes[lane] = next[b];
                                values[lane] = data[next[b]];
                                next[b] += 1;
                                destinations[lane] = digit(values[lane]);
                            } else {
                                holes[lane] = usize::MAX;
                                active -= 1;
                            }
                        } else {
                            let slot = next[dest];
                            values[lane] = core::mem::replace(&mut data[slot], values[lane]);
                            destinations[lane] = digit(values[lane]);
                            next[dest] += 1;
                        }
                    }
                }
            }
            while next[b] < end {
                let pos = next[b];
                let mut value = data[pos];
                loop {
                    let dest = digit(value);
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
        for b in 0..bins {
            let end = start + counts[b];
            if end - start > 1 {
                if end - start <= 24576 {
                    let bucket = &mut data[start..end];
                    let f = (bucket[0] as u64) ^ (1u64 << 63);
                    let mut d = 0u64;
                    for &x in bucket.iter() {
                        d |= ((x as u64) ^ (1u64 << 63)) ^ f;
                    }
                    if d != 0 {
                        msd_stack_buffered(bucket, d, &mut pp_buf);
                    }
                } else if used < pending.len() {
                    pending[used] = ((base + start) as u32, (base + end) as u32);
                    used += 1;
                } else {
                    rxi_heap(&mut data[start..end]);
                }
            }
            start = end;
        }
    }
}

#[inline(never)]
fn rxi_heap(v: &mut [i64]) {
    let n = v.len();
    let sift = |v: &mut [i64], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && v[child] < v[child + 1] {
            child += 1;
        }
        if v[root] >= v[child] {
            break;
        }
        v.swap(root, child);
        root = child;
    };
    for i in (0..n / 2).rev() {
        sift(v, i, n);
    }
    for end in (1..n).rev() {
        v.swap(0, end);
        sift(v, 0, end);
    }
}

/// Inputs built from long sorted or reversed stretches with disordered gaps
/// between them: probe every `minrun / 2` elements for a monotone run, extend
/// the long ones both ways, sort only the gaps, then merge the pieces.
#[inline(never)]
fn seg_sort(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    let minrun = if n / 256 > 4096 { n / 256 } else { 4096 };
    let half = minrun / 2;
    let mut runs = [(0usize, 0usize); 63];
    let mut nr = 0usize;
    let mut covered = 0usize;
    let mut floor = 0usize;
    let mut i = 0usize;
    while i + 1 < n {
        let mut j = i + 1;
        let desc = data[j] < data[i];
        if desc {
            while j < n && data[j] <= data[j - 1] {
                j += 1;
            }
        } else {
            while j < n && data[j] >= data[j - 1] {
                j += 1;
            }
        }
        if j - i >= half {
            let mut k = i;
            if desc {
                while k > floor && data[k - 1] >= data[k] {
                    k -= 1;
                }
            } else {
                while k > floor && data[k - 1] <= data[k] {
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
    let mut ends = [0usize; 129];
    let mut pieces = 0usize;
    let mut prev = 0usize;
    for r in 0..nr {
        let (k, j) = runs[r];
        if data[j - 1] < data[k] {
            data[k..j].reverse();
        }
        if k > prev {
            sort_general(&mut data[prev..k], scratch);
            pieces += 1;
            ends[pieces] = k;
        }
        pieces += 1;
        ends[pieces] = j;
        prev = j;
    }
    if prev < n {
        sort_general(&mut data[prev..], scratch);
        pieces += 1;
        ends[pieces] = n;
    }
    merge_all_runs(data, &mut ends, pieces);
    true
}

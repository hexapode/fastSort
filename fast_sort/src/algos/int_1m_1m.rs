//! Isolated specialist sort for `(int, input=1m, mem_budget=1m)`.
//! Adaptive 64 KiB dense-permutation bitmap, 4-lane stack/scratch counting,
//! and L1-friendly out-of-place 8-bit MSD radix ping-pong (`data -> scratch -> data`)
//! replacing 6-pass 11-bit LSD radix on wide uniform keys.

#[inline(never)]
#[inline(never)]
fn sort_int_1m_1m_neon_cg_core(data: &mut [i64], scratch: &mut [u8]) {
    if repeated_scan_i(data) {
        return;
    }
    let n = data.len();
    if n < 2 || is_ordered_blk::<false>(data) {
        return;
    }
    if is_ordered_blk::<true>(data) {
        data.reverse();
        return;
    }
    if n <= 32 {
        insertion(data);
        return;
    }

    if append_tail::<16384>(data) {
        return;
    }
    let magnitude = |x: i64| (x ^ (x >> 63)) as u64;
    if magnitude(data[0]) < 512 && magnitude(data[n - 1]) < 512 {
        let mut radius = 0u64;
        for &x in data.iter() {
            radius |= magnitude(x);
        }
        if radius < 512 {
            count_small_range(data, -(radius as i64) - 1, (radius as usize + 1) * 2);
            return;
        }
    }

    let counting_limit = (scratch.len() / 4).min(n.saturating_mul(2)) as u64;
    let probe_min = data[0].min(data[n - 1]);
    let probe_max = data[0].max(data[n - 1]);
    let mut range = u64::MAX;
    let mut min = 0i64;
    let mut diff_hint = 0u64;

    if (probe_max as u64).wrapping_sub(probe_min as u64) < counting_limit {
        let first = data[0] as u64;
        let mut varying = 0u64;
        for &x in data.iter() {
            varying |= (x as u64) ^ first;
        }
        diff_hint = varying;
        range = varying;
        min = (first & !varying) as i64;
        if range >= counting_limit {
            min = data[0];
            let mut max = data[0];
            for &x in data.iter() {
                min = min.min(x);
                max = max.max(x);
            }
            range = (max as u64).wrapping_sub(min as u64);
        }
    }

    if range == (n as u64 - 1) && n <= 131072 && dense_permutation(data, min) {
        return;
    }
    // An OR-span of exactly n - 1 that is not a permutation (organ pipes over
    // 0..=n/2) halves its counting table with the true range.
    if range == (n as u64 - 1) && diff_hint == range && sampled_span(data) <= 65536 {
        min = data[0];
        let mut max = data[0];
        for &x in data.iter() {
            min = min.min(x);
            max = max.max(x);
        }
        range = (max as u64).wrapping_sub(min as u64);
    }
    if range < 1024 && n <= u32::MAX as usize {
        count_small_range(data, min, range as usize + 1);
        return;
    }
    if range < counting_limit && n <= u32::MAX as usize {
        count_scratch(data, scratch, min, range as usize + 1);
        return;
    }

    if diff_hint == 0 {
        let first = data[0] as u64;
        for &x in data.iter() {
            diff_hint |= (x as u64) ^ first;
        }
    }
    if n <= u32::MAX as usize && scratch.len() / 8 >= n {
        fast_bucket14_pingpong(data, scratch, diff_hint);
        return;
    }
    radix_inplace(data, diff_hint);
}

#[inline(never)]
fn dense_permutation(data: &mut [i64], min: i64) -> bool {
    if data.len() > 131072 {
        return false;
    }
    for &left in &data[..8] {
        for &right in &data[data.len() - 8..] {
            if left == right {
                return false;
            }
        }
    }
    let mut bits = [[0u64; 2048]; 4];
    let mut chunks = data.chunks_exact(4);
    for chunk in &mut chunks {
        for lane in 0..4 {
            let index = (chunk[lane] as u64).wrapping_sub(min as u64) as usize;
            let mask = 1u64 << (index & 63);
            let word = &mut bits[lane][index >> 6];
            if *word & mask != 0 {
                return false;
            }
            *word |= mask;
        }
    }
    for &x in chunks.remainder() {
        let index = (x as u64).wrapping_sub(min as u64) as usize;
        let mask = 1u64 << (index & 63);
        let word = &mut bits[0][index >> 6];
        if *word & mask != 0 {
            return false;
        }
        *word |= mask;
    }
    for i in 0..(data.len() + 63) / 64 {
        let [a, b, c, d] = [bits[0][i], bits[1][i], bits[2][i], bits[3][i]];
        if ((a & b) | (c & d) | ((a | b) & (c | d))) != 0 {
            return false;
        }
    }
    for (i, x) in data.iter_mut().enumerate() {
        *x = (min as u64).wrapping_add(i as u64) as i64;
    }
    true
}

#[inline(never)]
fn count_small_range(data: &mut [i64], min: i64, bins: usize) {
    let mut counts = [[0u32; 1024]; 4];
    let mut chunks = data.chunks_exact(4);
    for chunk in &mut chunks {
        counts[0][(chunk[0] as u64).wrapping_sub(min as u64) as usize] += 1;
        counts[1][(chunk[1] as u64).wrapping_sub(min as u64) as usize] += 1;
        counts[2][(chunk[2] as u64).wrapping_sub(min as u64) as usize] += 1;
        counts[3][(chunk[3] as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    for &x in chunks.remainder() {
        counts[0][(x as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    let mut rest = data;
    for i in 0..bins {
        let count = (counts[0][i] + counts[1][i] + counts[2][i] + counts[3][i]) as usize;
        if count != 0 {
            let (out, tail) = rest.split_at_mut(count);
            out.fill((min as u64).wrapping_add(i as u64) as i64);
            rest = tail;
        }
    }
}

#[inline(never)]
fn count_scratch(data: &mut [i64], scratch: &mut [u8], min: i64, bins: usize) {
    let counts = &mut scratch[..bins * 4];
    // Counts start at an opaque base (n <= u32::MAX, so wrapping recovers
    // them exactly): the clear becomes vector stores, not a per-byte memset.
    let z = data.len() as u32;
    let zb = z.to_ne_bytes();
    for c in counts.chunks_exact_mut(4) {
        c.copy_from_slice(&zb);
    }
    for &x in data.iter() {
        let at = (x as u64).wrapping_sub(min as u64) as usize * 4;
        let bytes: &mut [u8; 4] = (&mut counts[at..at + 4]).try_into().unwrap();
        *bytes = u32::from_ne_bytes(*bytes).wrapping_add(1).to_ne_bytes();
    }
    let mut rest = data;
    for (i, bytes) in counts.chunks_exact(4).enumerate() {
        let count = u32::from_ne_bytes(bytes.try_into().unwrap()).wrapping_sub(z) as usize;
        let value = (min as u64).wrapping_add(i as u64) as i64;
        if count <= 2 && rest.len() >= 2 {
            rest[..2].fill(value);
            rest = &mut rest[count..];
        } else if count != 0 {
            let (out, tail) = rest.split_at_mut(count);
            out.fill(value);
            rest = tail;
        }
    }
}

#[inline(always)]
fn insertion(data: &mut [i64]) {
    for i in 1..data.len() {
        let x = data[i];
        let mut j = i;
        while j > 0 && x < data[j - 1] {
            data[j] = data[j - 1];
            j -= 1;
        }
        data[j] = x;
    }
}

#[inline(always)]
fn small_sort(s: &mut [i64]) {
    match s.len() {
        0 | 1 => {}
        2 => {
            if s[1] < s[0] {
                s.swap(0, 1);
            }
        }
        3 => {
            if s[1] < s[0] {
                s.swap(0, 1);
            }
            if s[2] < s[1] {
                s.swap(1, 2);
                if s[1] < s[0] {
                    s.swap(0, 1);
                }
            }
        }
        _ => insertion(s),
    }
}

#[inline(always)]
fn heapsort(a: &mut [i64]) {
    for start in (0..a.len() / 2).rev() {
        sift(a, start, a.len());
    }
    for end in (1..a.len()).rev() {
        a.swap(0, end);
        sift(a, 0, end);
    }
}

#[inline(always)]
fn sift(a: &mut [i64], mut root: usize, end: usize) {
    loop {
        let left = root * 2 + 1;
        if left >= end {
            return;
        }
        let mut child = left;
        if left + 1 < end && a[left] < a[left + 1] {
            child = left + 1;
        }
        if a[root] >= a[child] {
            return;
        }
        a.swap(root, child);
        root = child;
    }
}

#[inline(always)]
fn write_i64(buf: &mut [u8], i: usize, v: i64) {
    let at = i * 8;
    buf[at..at + 8].copy_from_slice(&v.to_ne_bytes());
}

#[inline(never)]
fn msd_pingpong(data: &mut [i64], scratch: &mut [u8], different: u64) {
    let n = data.len();
    if different == 0 || n < 2 {
        return;
    }
    if n <= 32 {
        small_sort(data);
        return;
    }
    let buf = &mut scratch[..n * 8];
    let top_bits = if n >= 8192 { 11u32 } else { 8u32 };
    let top_bins = 1usize << top_bits;
    let top_mask = top_bins as u64 - 1;
    let shift = (63 - different.leading_zeros()).saturating_sub(top_bits - 1);
    let mut counts = [0u32; 2048];
    for &x in data.iter() {
        counts[((((x as u64) ^ (1u64 << 63)) >> shift) & top_mask) as usize] += 1;
    }
    let mut offsets = [0u32; 2048];
    let mut sum = 0u32;
    for b in 0..top_bins {
        offsets[b] = sum;
        sum += counts[b];
    }
    for &x in data.iter() {
        let b = ((((x as u64) ^ (1u64 << 63)) >> shift) & top_mask) as usize;
        let dst = offsets[b] as usize;
        offsets[b] += 1;
        write_i64(buf, dst, x);
    }

    let mut start = 0usize;
    let mut sub_counts = [0u32; 256];
    let mut sub_offsets = [0u32; 256];
    for &c_u32 in &counts[..top_bins] {
        let c = c_u32 as usize;
        if c == 0 {
            continue;
        }
        let end = start + c;
        let out = &mut data[start..end];
        let b_slice = &buf[start * 8..end * 8];
        if c <= 32 || shift == 0 {
            for (dst, chunk) in out.iter_mut().zip(b_slice.chunks_exact(8)) {
                *dst = i64::from_ne_bytes(chunk.try_into().unwrap());
            }
            if shift != 0 && c > 1 {
                small_sort(out);
            }
            start = end;
            continue;
        }
        let bits = (usize::BITS - c.leading_zeros()).saturating_sub(2).clamp(2, 8);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let sub_shift = if c <= 128 {
            shift.saturating_sub(bits)
        } else {
            let first = i64::from_ne_bytes(b_slice[..8].try_into().unwrap()) as u64;
            let mut diff = 0u64;
            for chunk in b_slice.chunks_exact(8) {
                diff |= (i64::from_ne_bytes(chunk.try_into().unwrap()) as u64) ^ first;
            }
            if diff == 0 {
                out.fill(first as i64);
                start = end;
                continue;
            }
            (63 - diff.leading_zeros()).saturating_sub(bits - 1)
        };
        sub_counts[..bins].fill(0);
        for chunk in b_slice.chunks_exact(8) {
            let x = i64::from_ne_bytes(chunk.try_into().unwrap());
            let k = (x as u64) ^ (1u64 << 63);
            sub_counts[((k >> sub_shift) & mask) as usize] += 1;
        }
        let mut s = 0u32;
        for b in 0..bins {
            sub_offsets[b] = s;
            s += sub_counts[b];
        }
        for chunk in b_slice.chunks_exact(8) {
            let x = i64::from_ne_bytes(chunk.try_into().unwrap());
            let k = (x as u64) ^ (1u64 << 63);
            let b = ((k >> sub_shift) & mask) as usize;
            let pos = sub_offsets[b] as usize;
            sub_offsets[b] += 1;
            out[pos] = x;
        }
        if sub_shift != 0 {
            let mut sub_start = 0usize;
            for &sc_u32 in &sub_counts[..bins] {
                let sc = sc_u32 as usize;
                if sc > 1 {
                    let sub_end = sub_start + sc;
                    if sc <= 32 {
                        small_sort(&mut out[sub_start..sub_end]);
                    } else {
                        let sub = &mut out[sub_start..sub_end];
                        let f = sub[0] as u64;
                        let d = sub.iter().fold(0u64, |acc, &x| acc | ((x as u64) ^ f));
                        if d != 0 {
                            radix_inplace(sub, d);
                        }
                    }
                }
                sub_start += sc;
            }
        }
        start = end;
    }
}

#[inline(never)]
fn radix_inplace(data: &mut [i64], different: u64) {
    let z = data.len();
    let mut pending = [(z, z, different); 2048];
    pending[0] = (0, z, different);
    let mut used = 1;
    let mut counts = [0u32; 256];
    let mut next = [0u32; 256];
    let mut buf = [data[0]; 1024];
    while used > 0 {
        used -= 1;
        let (base, limit, diff) = pending[used];
        let slice = &mut data[base..limit];
        if diff == 0 || slice.len() < 2 {
            continue;
        }
        if slice.len() <= 32 {
            small_sort(slice);
            continue;
        }
        let bits = (usize::BITS - slice.len().leading_zeros())
            .saturating_sub(2)
            .clamp(2, 8);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let shift = (63 - diff.leading_zeros()).saturating_sub(bits - 1);
        counts[..bins].fill(0);
        for &x in slice.iter() {
            counts[((((x as u64) ^ (1u64 << 63)) >> shift) & mask) as usize] += 1;
        }
        let mut sum = 0u32;
        for b in 0..bins {
            next[b] = sum;
            sum += counts[b];
        }
        if slice.len() <= 1024 {
            for &val in slice.iter() {
                let dest = ((((val as u64) ^ (1u64 << 63)) >> shift) & mask) as usize;
                let idx = next[dest] as usize;
                next[dest] = (idx + 1) as u32;
                buf[idx] = val;
            }
            slice.copy_from_slice(&buf[..slice.len()]);
        } else {
            let mut start = 0u32;
            for b in 0..bins {
                let end = start + counts[b];
                while next[b] < end {
                    let pos = next[b] as usize;
                    let mut val = slice[pos];
                    loop {
                        let dest = ((((val as u64) ^ (1u64 << 63)) >> shift) & mask) as usize;
                        let idx = next[dest] as usize;
                        next[dest] = (idx + 1) as u32;
                        let displaced = slice[idx];
                        slice[idx] = val;
                        val = displaced;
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
        for &c_u32 in &counts[..bins] {
            let c = c_u32 as usize;
            let end = start + c;
            if c > 1 {
                if c <= 32 {
                    small_sort(&mut slice[start..end]);
                } else {
                    let f = slice[start] as u64;
                    let mut d = 0u64;
                    for &x in &slice[start..end] {
                        d |= (x as u64) ^ f;
                    }
                    if d != 0 {
                        if used < pending.len() {
                            pending[used] = (base + start, base + end, d);
                            used += 1;
                        } else {
                            heapsort(&mut slice[start..end]);
                        }
                    }
                }
            }
            start = end;
        }
    }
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

/// Long sorted prefix followed by a short unsorted tail (append pattern):
/// radix-sort the tail through a stack buffer, then merge it in from the back.
#[inline(never)]
fn append_tail<const CAP: usize>(data: &mut [i64]) -> bool {
    let n = data.len();
    // The prefix must reach max(n - CAP, 3n/4): sample it before scanning.
    let need = (n - n.min(CAP)).max(n - n / 4);
    if need >= 64 {
        let step = need / 32;
        let mut ok = true;
        for q in 0..32 {
            ok &= data[q * step] <= data[(q + 1) * step - 1];
        }
        if !ok {
            return false;
        }
    }
    let mut i0 = 1;
    while i0 + 16 <= n {
        let w = &data[i0 - 1..i0 + 16];
        let mut ok = true;
        for q in 0..16 {
            ok &= w[q] <= w[q + 1];
        }
        if !ok {
            break;
        }
        i0 += 16;
    }
    while i0 < n && data[i0 - 1] <= data[i0] {
        i0 += 1;
    }
    let t = n - i0;
    if t > CAP || t * 4 > n || t < 2 {
        return false;
    }
    let mut tmin = data[i0];
    let mut tmax = tmin;
    for &x in &data[i0..] {
        tmin = tmin.min(x);
        tmax = tmax.max(x);
    }
    let span = (tmax as u64).wrapping_sub(tmin as u64);
    let bits = 64 - span.leading_zeros() as usize;
    // An odd number of passes leaves the sorted tail in `buf` (no copy back).
    let mut passes = (bits + 7) / 8;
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
        let mut cnt = [0usize; 256];
        {
            let src: &[i64] = if in_buf { &buf[..t] } else { &data[i0..] };
            for &x in src {
                cnt[(((x as u64).wrapping_sub(tmin as u64) >> shift) & mask) as usize] += 1;
            }
        }
        let mut sum = 0;
        for c in cnt.iter_mut() {
            let v = *c;
            *c = sum;
            sum += v;
        }
        let (head, tail) = data.split_at_mut(i0);
        let _ = head;
        if in_buf {
            for &x in &buf[..t] {
                let d = (((x as u64).wrapping_sub(tmin as u64) >> shift) & mask) as usize;
                tail[cnt[d]] = x;
                cnt[d] += 1;
            }
        } else {
            for &x in tail.iter() {
                let d = (((x as u64).wrapping_sub(tmin as u64) >> shift) & mask) as usize;
                buf[cnt[d]] = x;
                cnt[d] += 1;
            }
        }
        in_buf = !in_buf;
    }
    // Backward merge: prefix data[..i0] with buf[..t]; prefix keys shift up
    // in runs between consecutive tail keys (k == i + j throughout).
    let mut i = i0;
    let mut j = t;
    while j > 0 {
        let b = buf[j - 1];
        while i > 0 && data[i - 1] > b {
            data[i + j - 1] = data[i - 1];
            i -= 1;
        }
        data[i + j - 1] = b;
        j -= 1;
        if i == 0 {
            break;
        }
    }
    data[..j].copy_from_slice(&buf[..j]);
    true
}

/// Span of 64 evenly spaced samples: a cheap lower bound on the key range.
#[inline(never)]
fn sampled_span(data: &[i64]) -> u64 {
    let step = data.len() / 64;
    let (mut lo, mut hi) = (data[0], data[0]);
    for q in 1..64 {
        let x = data[q * step];
        lo = lo.min(x);
        hi = hi.max(x);
    }
    (hi as u64).wrapping_sub(lo as u64)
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
    if n < 64 {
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
fn sort_int_1m_1m_brp(data: &mut [i64], scratch: &mut [u8]) {
    if neon_adaptive_runs_i(data, scratch) {
        return;
    }
    if let Some(mid) = neon_few_unique_hash_i(data) {
        if mid < data.len() {
            sort_int_1m_1m_neon_cg_core(&mut data[mid..], scratch);
            neon_merge_two(data, mid);
        }
        return;
    }
    sort_int_1m_1m_neon_cg_core(data, scratch);
}

#[inline(never)]
fn neon_adaptive_runs_i(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    if neon_sampled_nearly_sorted(data) && neon_partial_insertion(data, n / 2) {
        return true;
    }
    let mut ends = [0usize; 129];
    ends[0] = 0;
    let mut runs = 0usize;
    let mut i = 0usize;
    let mut first_asc_end = 0usize;
    while i < n && runs < 128 {
        let start = i;
        i += 1;
        if i < n && data[i] < data[i - 1] {
            while i < n && data[i] <= data[i - 1] {
                i += 1;
            }
            data[start..i].reverse();
        } else {
            while i < n && data[i] >= data[i - 1] {
                i += 1;
            }
            if start == 0 {
                first_asc_end = i;
            }
        }
        runs += 1;
        ends[runs] = i;
        if runs == 4 && i < n / 16 {
            break;
        }
    }
    if i == n {
        if runs > 1 {
            neon_merge_all_runs(data, &mut ends, runs);
        }
        return true;
    }
    if first_asc_end >= n / 2 {
        sort_int_1m_1m_neon_cg_core(&mut data[first_asc_end..], scratch);
        neon_merge_two(data, first_asc_end);
        return true;
    }
    false
}

fn neon_merge_all_runs(data: &mut [i64], ends: &mut [usize; 129], mut runs: usize) {
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut lo = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            neon_merge_two(&mut data[lo..hi], mid - lo);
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
#[inline(never)]
fn neon_merge_two(data: &mut [i64], mid: usize) {
    let mut buf = [data[0]; 2048]; // 192 KiB stack buffer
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

fn neon_sampled_nearly_sorted(data: &[i64]) -> bool {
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
fn neon_partial_insertion(data: &mut [i64], limit: usize) -> bool {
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

    let mut keys = [data[0]; 8192];
    let mut counts = [0u32; 8192];
    let mut ordered = [data[0]; 4096];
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

#[inline(never)]
pub fn sort_int_1m_1m(data: &mut [i64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_int_1m_1m_brp) {
        return;
    }
    sort_int_1m_1m_brp(data, scratch);
}

#[inline(always)]
fn brp_key(x: i64) -> i64 {
    x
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



#[inline(never)]
fn fast_bucket14_pingpong(data: &mut [i64], scratch: &mut [u8], different: u64) {
    let n = data.len();
    if n <= 32 {
        insertion(data);
        return;
    }
    // Compute exact min/max so shift uses the top 14 varying bits of (x - min) -> ~8 elems/bucket for n=131072!
    let mut min = data[0];
    let mut max = min;
    for &x in &data[1..] {
        if x < min { min = x; }
        if x > max { max = x; }
    }
    let range = (max as u64).wrapping_sub(min as u64);
    if range == 0 {
        return;
    }
    const BITS: u32 = 14;
    const B: usize = 1 << BITS; // 16384 buckets -> 64 KiB on stack (<< 256 KiB)
    let bits = 64 - range.leading_zeros();
    let shift = bits.saturating_sub(BITS);
    let mn = min as u64;

    let mut counts = [0u32; B];
    for &x in data.iter() {
        let k = ((x as u64).wrapping_sub(mn) >> shift) as usize;
        counts[k] += 1;
    }

    let top = (range >> shift) as usize;
    let mut sum = 0u32;
    for c in counts[..=top].iter_mut() {
        let cnt = *c;
        *c = sum;
        sum += cnt;
    }

    // Scatter into scratch (8 bytes per i64)
    for &x in data.iter() {
        let k = ((x as u64).wrapping_sub(mn) >> shift) as usize;
        let d = counts[k] as usize;
        counts[k] = (d + 1) as u32;
        let off = d * 8;
        scratch[off..off + 8].copy_from_slice(&x.to_ne_bytes());
    }

    // Copy back from scratch to data in one sequential pass
    for (i, chunk) in scratch[..n * 8].chunks_exact(8).enumerate() {
        data[i] = i64::from_ne_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3],
            chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
    }

    if shift == 0 {
        return;
    }

    // Refine each bucket in-place (average 8 elements -> tiny insertion sort; crowded -> radix_inplace)
    let mut lo = 0usize;
    for &end in &counts[..=top] {
        let hi = end as usize;
        let len = hi - lo;
        if len > 1 {
            if len <= 48 {
                insertion(&mut data[lo..hi]);
            } else {
                let s = &mut data[lo..hi];
                let first = s[0] as u64;
                let mut diff = 0u64;
                for &x in &s[1..] {
                    diff |= (x as u64) ^ first;
                }
                if diff != 0 {
                    radix_inplace(s, diff);
                }
            }
        }
        lo = hi;
    }
    let _ = different;
}

//! n <= 1280 with range >= 256: 2048-bucket counting scatter on (x - min) top bits into a stack
//! buffer (splat-initialised, no memset), prefix over occupied range only, adaptive bucket refinement.
//! Isolated integer specialist: adaptive counting and bounded buffered MSD radix sorting.
//! No allocation, no scratch requirement, and bounded stack independent of input length.

#[inline(never)]
pub fn sort_int_10k_1k(data: &mut [i64], _scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 || (n >= 3 && data[0] <= data[1] && data[1] <= data[2] && is_ordered_blk::<false>(data)) || (n == 2 && data[0] <= data[1]) {
        return;
    }
    if (n >= 3 && data[0] >= data[1] && data[1] >= data[2] && is_ordered_blk::<true>(data)) || (n == 2 && data[0] >= data[1]) {
        data.reverse();
        return;
    }
    if n <= 32 {
        insertion(data);
        return;
    }
    if n <= 1280 && brp_gate(data) && brp_try_i10k(data) {
        return;
    }
    if data[0] <= data[1] && data[1] <= data[2] && data[2] <= data[3] && append_tail::<256>(data) {
        return;
    }
    if n <= 1280
        && ((data[0] <= data[1] && data[1] <= data[2] && data[2] <= data[3])
            || (data[0] >= data[1] && data[1] >= data[2] && data[2] >= data[3]))
        && natural_runs_i10k(data)
    {
        return;
    }
    if n >= 64
        && n <= 1280
        && (data[0] == data[1] || data[0] == data[2] || data[0] == data[3]
            || data[1] == data[2] || data[1] == data[3] || data[2] == data[3])
        && nfu_try_i10k(data)
    {
        return;
    }
    let (min, max) = min_max(data);
    // Unsigned subtraction represents even the full signed span without overflow.
    let range = (max as u64).wrapping_sub(min as u64);
    if range == (data.len() as u64 - 1) && data.len() <= 1024 && dense_perm_2k(data, min) {
        return;
    }
    if range >= 64 && range < 256 && data.len() <= 1280 {
        count_compact::<256>(data, min, range as usize + 1);
        return;
    }
    if range >= 64 && data.len() <= 1280 {
        bucket_sort(data, min, range);
        return;
    }
    if range < 16384 && data.len() <= u32::MAX as usize {
        if data.len() <= u16::MAX as usize {
            if range < 64 { count_compact::<64>(data, min, range as usize + 1); }
            else if range < 2048 { count_compact::<2048>(data, min, range as usize + 1); }
            else { count_compact::<16384>(data, min, range as usize + 1); }
        } else if range < 2048 {
            count_range::<2048>(data, min, range as usize + 1);
        } else {
            count_range::<16384>(data, min, range as usize + 1);
        }
    } else if data.len() <= 2048 {
        buffered_radix(data, min as u64 ^ max as u64);
    } else {
        radix(data);
    }
}

#[inline(never)]
fn count_range<const N: usize>(data: &mut [i64], min: i64, range: usize) {
    // Size the histogram to the observed range; the caller guards counter overflow.
    let mut counts = [0u32; N];
    for &x in data.iter() {
        counts[(x as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    let mut out = 0;
    for (key, &count) in counts[..range].iter().enumerate() {
        let end = out + count as usize;
        data[out..end].fill(min.wrapping_add(key as i64));
        out = end;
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

#[inline(never)]
fn radix(data: &mut [i64]) {
    // Each partition fixes a byte, so depth is at most eight. There can be at
    // most 255 pending siblings per level; 2048 entries bound the work stack.
    let mut pending = [(0usize, 0usize); 2048];
    pending[0] = (0, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, hi) = pending[used];
        let slice = &mut data[lo..hi];
        if slice.len() <= 32 {
            insertion(slice);
            continue;
        }
        let first = (slice[0] as u64) ^ (1 << 63);
        let mut different = 0;
        for &x in slice.iter() {
            different |= ((x as u64) ^ (1 << 63)) ^ first;
        }
        if different == 0 {
            continue;
        }
        if slice.len() >= 1024 && different < 65536 && count_low16(slice, first & !65535) {
            continue;
        }
        let shift = (63 - different.leading_zeros()) & !7;
        let mut ends = [0usize; 256];
        for &x in slice.iter() {
            ends[((((x as u64) ^ (1 << 63)) >> shift) & 255) as usize] += 1;
        }
        let mut next = [0usize; 256];
        let mut sum = 0;
        for i in 0..256 {
            next[i] = sum;
            sum += ends[i];
            ends[i] = sum;
        }
        for bucket in 0..256 {
            while next[bucket] < ends[bucket] {
                let pos = next[bucket];
                let dest = ((((slice[pos] as u64) ^ (1 << 63)) >> shift) & 255) as usize;
                if dest == bucket {
                    next[bucket] += 1;
                } else {
                    slice.swap(pos, next[dest]);
                    next[dest] += 1;
                }
            }
        }
        if shift == 0 {
            continue;
        }
        let mut start = 0;
        for end in ends {
            if end - start > 1 {
                pending[used] = (lo + start, lo + end);
                used += 1;
            }
            start = end;
        }
    }
}

#[inline(never)]
fn count_low16(data: &mut [i64], prefix: u64) -> bool {
    // Large buckets with a shared high prefix need only a low-word histogram.
    // Overflow aborts before any data is changed, leaving radix as the fallback.
    let mut counts = [0u16; 65536];
    for &value in data.iter() {
        let bucket = value as u64 as u16 as usize;
        if counts[bucket] == u16::MAX {
            return false;
        }
        counts[bucket] += 1;
    }
    let mut output = 0;
    for (bucket, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let end = output + count as usize;
        data[output..end].fill(((prefix | bucket as u64) ^ (1u64 << 63)) as i64);
        output = end;
    }
    true
}

#[inline(never)]
fn buffered_radix(data: &mut [i64], mut known_difference: u64) {
    let mut buffer = [0i64; 2048];
    // Only disjoint buckets larger than 32 are queued: at most 2048 / 33.
    let mut pending = [(0usize, 0usize); 64];
    pending[0] = (0, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, hi) = pending[used];
        let slice = &mut data[lo..hi];
        // The root's differing high bit is already known from its extrema.
        let mut different = known_difference;
        known_difference = 0;
        if different == 0 {
            let first = slice[0] as u64;
            for &value in slice.iter() { different |= value as u64 ^ first; }
        }
        if different == 0 { continue; }
        let shift = (64u32 - different.leading_zeros()).saturating_sub(10);
        let mut counts = [0u16; 1024];
        for &value in slice.iter() { counts[(((value as u64 ^ (1 << 63)) >> shift) & 1023) as usize] += 1; }
        let mut ends = [0u16; 1024];
        let mut sum = 0;
        for i in 0..1024 { ends[i] = sum; sum += counts[i]; }
        for &value in slice.iter() {
            let digit = (((value as u64 ^ (1 << 63)) >> shift) & 1023) as usize;
            buffer[ends[digit] as usize] = value;
            ends[digit] += 1;
        }
        slice.copy_from_slice(&buffer[..slice.len()]);
        if shift == 0 { continue; }
        for i in 0..1024 {
            let count = counts[i] as usize;
            if count <= 1 { continue; }
            let end = ends[i] as usize;
            if count == 2 {
                let a = slice[end-2]; let b = slice[end-1];
                slice[end-2] = a.min(b); slice[end-1] = a.max(b);
            } else if count == 3 {
                let a = slice[end-3]; let b = slice[end-2]; let c = slice[end-1];
                let lo = a.min(b); let hi = a.max(b);
                let mid = hi.min(c);
                slice[end-3] = lo.min(mid); slice[end-2] = lo.max(mid); slice[end-1] = hi.max(c);
            } else if count <= 32 { insertion(&mut slice[end-count..end]); }
            else { pending[used] = (lo+end-count,lo+end); used += 1; }
        }
    }
}

#[inline(never)]
fn count_compact<const N: usize>(data: &mut [i64], min: i64, range: usize) {
    // Size the histogram to the observed range; the caller guards counter overflow.
    let mut counts = [0u16; N];
    for &x in data.iter() {
        counts[(x as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    let mut out = 0;
    for (key, &count) in counts[..range].iter().enumerate() {
        if count == 0 { continue; }
        let value = min.wrapping_add(key as i64);
        if count == 1 { data[out] = value; out += 1; }
        else {
            let end = out + count as usize;
            data[out..end].fill(value);
            out = end;
        }
    }
}

#[inline(never)]
fn dense_perm_2k(data: &mut [i64], min: i64) -> bool {
    let mut bits = [0u64; 32];
    for &x in data.iter() {
        let idx = (x as u64).wrapping_sub(min as u64) as usize;
        let mask = 1u64 << (idx & 63);
        let word = &mut bits[idx >> 6];
        if (*word & mask) != 0 {
            return false;
        }
        *word |= mask;
    }
    for (i, x) in data.iter_mut().enumerate() {
        *x = (min as u64).wrapping_add(i as u64) as i64;
    }
    true
}

/// Scatter by the high bits of the distance from the minimum.
/// Repair short inversions directly and subdivide crowded buckets.
#[inline(never)]
fn bucket_sort(data: &mut [i64], min: i64, range: u64) {
    const BITS: u32 = 11;
    const B: usize = 1 << BITS;
    const CAP: usize = 1280;
    let n = data.len();
    let bits = 64 - range.leading_zeros();
    let want = ((usize::BITS - n.leading_zeros()) + 0).clamp(6, BITS);
    let shift = bits.saturating_sub(want);
    let mn = min as u64;
    // Opaque splat base avoids a rep-stosb memset; counts are stored offset by z.
    let z = data[0] as u16;
    let mut counts = [z; B];
    for &x in data.iter() {
        let k = ((x as u64).wrapping_sub(mn) >> shift) as usize & (B - 1);
        counts[k] = counts[k].wrapping_add(1);
    }
    let top = (range >> shift) as usize & (B - 1);
    let mut sum = 0u16;
    for c in counts[..=top].iter_mut() {
        let cnt = c.wrapping_sub(z);
        *c = sum;
        sum = sum.wrapping_add(cnt);
    }
    let mut buf = [min; CAP];
    for &x in data.iter() {
        let v = (x as u64).wrapping_sub(mn);
        let k = (v >> shift) as usize & (B - 1);
        let d = counts[k];
        counts[k] = d.wrapping_add(1);
        buf[d as usize] = x;
    }
    let buf = &mut buf[..n];
    if shift == 0 {
        data.copy_from_slice(buf);
        return;
    }
    // Copy back and fix up in one pass: each element lands in `data` directly
    // instead of being insertion-sorted in `buf` and then copied over.
    let mut last = i64::MIN;
    for i in 0..n {
        let x = buf[i];
        if x >= last {
            data[i] = x;
            last = x;
        } else {
            let mut j = i;
            while j > 0 && x < data[j - 1] {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
            if i - j > 24 {
                // Crowded: hand the sorted prefix back to `buf` and refine there.
                buf[..=i].copy_from_slice(&data[..=i]);
                // Use exclusive ends to refine this and subsequent
                // crowded buckets independently. Each level
                // removes at least BITS high bits (at most six frames).
                let k = ((x as u64).wrapping_sub(mn) >> shift) as usize & (B - 1);
                let mut lo = if k == 0 { 0 } else { counts[k - 1] as usize };
                for &end in &counts[k..=top] {
                    let hi = end as usize;
                    if hi - lo > 32 {
                        let bucket = &mut buf[lo..hi];
                        let (low, high) = min_max(bucket);
                        if low != high {
                            sort_crowded_bucket(bucket, low, (high as u64).wrapping_sub(low as u64));
                        }
                    } else if hi - lo > 1 {
                        insertion(&mut buf[lo..hi]);
                    }
                    lo = hi;
                }
                data.copy_from_slice(buf);
                return;
            }
        }
    }
}

#[inline(always)]
fn min_max(data: &[i64]) -> (i64, i64) {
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
    (mn0.min(mn1), mx0.max(mx1))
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
    i0 += data[i0 - 1..].windows(2).position(|w| !(w[0] <= w[1])).unwrap_or(n - i0);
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
        // A full-width span needs eight byte passes. The extra odd
        // pass has no bits left, so just transfer the sorted tail.
        if shift >= 64 {
            buf[..t].copy_from_slice(&data[i0..]);
            break;
        }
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


#[cold]
#[inline(never)]
fn sort_crowded_bucket(bucket: &mut [i64], low: i64, range: u64) {
    if bucket.len() >= 128 && neon_runs_10k(bucket) {
        return;
    }
    if bucket.len() <= 256 {
        qsort3_i(bucket);
        return;
    }
    bucket_sort(bucket, low, range);
}


#[cold]
#[inline(never)]
fn merge_two_i_buf(data: &mut [i64], mid: usize, buf: &mut [i64]) {
    let n = data.len();
    if mid == 0 || mid >= n || data[mid - 1] <= data[mid] {
        return;
    }
    let right_len = n - mid;
    if mid <= right_len {
        buf[..mid].copy_from_slice(&data[..mid]);
        let mut i = 0;
        let mut j = mid;
        let mut k = 0;
        while i + 8 <= mid && j + 8 <= n {
            let bv = buf[i];
            let dv = data[j];
            if buf[i + 7] <= dv {
                data[k..k + 8].copy_from_slice(&buf[i..i + 8]);
                i += 8;
                k += 8;
            } else if data[j + 7] < bv {
                data.copy_within(j..j + 8, k);
                j += 8;
                k += 8;
            } else if buf[i + 3] <= dv {
                data[k..k + 4].copy_from_slice(&buf[i..i + 4]);
                i += 4;
                k += 4;
            } else if data[j + 3] < bv {
                data.copy_within(j..j + 4, k);
                j += 4;
                k += 4;
            } else if bv <= dv {
                data[k] = bv;
                i += 1;
                k += 1;
            } else {
                data[k] = dv;
                j += 1;
                k += 1;
            }
        }
        while i < mid && j < n {
            if buf[i] <= data[j] {
                data[k] = buf[i];
                i += 1;
            } else {
                data[k] = data[j];
                j += 1;
            }
            k += 1;
        }
        if i < mid {
            data[k..k + (mid - i)].copy_from_slice(&buf[i..mid]);
        }
    } else {
        buf[..right_len].copy_from_slice(&data[mid..n]);
        let mut i = mid;
        let mut j = right_len;
        let mut k = n;
        while i >= 8 && j >= 8 {
            let dv = data[i - 1];
            let bv = buf[j - 1];
            if data[i - 8] > bv {
                data.copy_within(i - 8..i, k - 8);
                i -= 8;
                k -= 8;
            } else if buf[j - 8] >= dv {
                data[k - 8..k].copy_from_slice(&buf[j - 8..j]);
                j -= 8;
                k -= 8;
            } else if data[i - 4] > bv {
                data.copy_within(i - 4..i, k - 4);
                i -= 4;
                k -= 4;
            } else if buf[j - 4] >= dv {
                data[k - 4..k].copy_from_slice(&buf[j - 4..j]);
                j -= 4;
                k -= 4;
            } else if dv > bv {
                i -= 1;
                k -= 1;
                data[k] = dv;
            } else {
                j -= 1;
                k -= 1;
                data[k] = bv;
            }
        }
        while i > 0 && j > 0 {
            k -= 1;
            if data[i - 1] > buf[j - 1] {
                i -= 1;
                data[k] = data[i];
            } else {
                j -= 1;
                data[k] = buf[j];
            }
        }
        if j > 0 {
            data[..j].copy_from_slice(&buf[..j]);
        }
    }
}

#[cold]
#[inline(never)]
fn neon_runs_10k(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 64 || n > 2048 {
        return false;
    }
    let mut ends = [0usize; 65];
    ends[0] = 0;
    let mut runs = 0usize;
    let mut i = 0usize;
    while i < n {
        if runs == 48 {
            return false;
        }
        let start = i;
        if i + 1 < n && data[i] > data[i + 1] {
            i += 2;
            i += data[i - 1..].windows(2).position(|w| !(w[0] >= w[1])).unwrap_or(n - i);
            data[start..i].reverse();
        } else {
            i += 1;
            i += data[i - 1..].windows(2).position(|w| !(w[0] <= w[1])).unwrap_or(n - i);
        }
        runs += 1;
        ends[runs] = i;
        if runs == 8 && i < n / 4 {
            return false;
        }
    }
    if runs <= 1 {
        return true;
    }
    let mut buf = [data[0]; 1024];
    let mut cur = runs;
    while cur > 1 {
        let mut out = 0usize;
        let mut r = 0usize;
        while r + 1 < cur {
            let lo = ends[r];
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            let l_len = mid - lo;
            let r_len = hi - mid;
            if l_len.min(r_len) <= 1024 {
                merge_two_i_buf(&mut data[lo..hi], l_len, &mut buf);
            } else {
                // Should never happen for n <= 2048 since min(l, r) <= n/2 <= 1024
                return false;
            }
            out += 1;
            ends[out] = hi;
            r += 2;
        }
        if r < cur {
            out += 1;
            ends[out] = ends[cur];
        }
        cur = out;
    }
    true
}


#[cold]
#[inline(never)]
fn qsort3_i(mut v: &mut [i64]) {
    while v.len() > 24 {
        let n = v.len();
        let m = n >> 1;
        let a = v[0];
        let b = v[m];
        let c = v[n - 1];
        let pivot = if a <= b {
            if b <= c { b } else if a <= c { c } else { a }
        } else {
            if a <= c { a } else if b <= c { c } else { b }
        };
        let mut lt = 0usize;
        let mut i = 0usize;
        let mut gt = n;
        while i < gt {
            let x = v[i];
            if x < pivot {
                v.swap(lt, i);
                lt += 1;
                i += 1;
            } else if x > pivot {
                gt -= 1;
                v.swap(i, gt);
            } else {
                i += 1;
            }
        }
        let right_len = n - gt;
        if lt < right_len {
            if lt > 1 {
                qsort3_i(&mut v[..lt]);
            }
            v = &mut v[gt..];
        } else {
            if right_len > 1 {
                qsort3_i(&mut v[gt..]);
            }
            v = &mut v[..lt];
        }
    }
    if v.len() > 1 {
        insertion(v);
    }
}


#[cold]
#[inline(never)]
fn brp_try_i10k(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 64 {
        return false;
    }
    const RECIP: [u64; 17] = [
        0, 0,
        0x8000_0000, 0x5555_5556, 0x4000_0000, 0x3333_3334,
        0x2aaa_aaab, 0x2492_4925, 0x2000_0000, 0x1c71_c71d,
        0x1999_999a, 0x1745_d175, 0x1555_5556, 0x13b1_3b14,
        0x1249_2493, 0x1111_1112, 0x1000_0000,
    ];
    let x0 = data[0];
    let mut b = 0usize;
    let mut r = 16usize;
    while r >= 2 {
        let bb = (((n as u64) * RECIP[r]) >> 32) as usize;
        if bb >= 8 && bb * r <= n && data[bb] == x0 && data[bb + 1] == data[1] {
            let step = (bb >> 3).max(1);
            let mut ok = true;
            let mut k = 0usize;
            while k < 8 {
                let p = k * step;
                if p < bb && data[bb + p] != data[p] {
                    ok = false;
                    break;
                }
                k += 1;
            }
            if ok {
                b = bb;
                break;
            }
        }
        r -= 1;
    }
    if b == 0 {
        return false;
    }
    let reps = n / b;
    let rem = n - reps * b;
    if rem > 64 {
        return false;
    }
    let mut xp = [0i64; 64];
    let mut ex = [0i64; 128];
    let mut m = 0usize;
    let mut ne0 = 0usize;
    for blk in 1..reps {
        let off = blk * b;
        for j in 0..b {
            let v = data[off + j];
            let exp = data[j];
            if v != exp {
                if m == 64 || ne0 == 128 {
                    return false;
                }
                xp[m] = exp;
                m += 1;
                ex[ne0] = v;
                ne0 += 1;
            }
        }
    }
    for j in (reps * b)..n {
        if ne0 == 128 {
            return false;
        }
        ex[ne0] = data[j];
        ne0 += 1;
    }
    // Sort first block using bucket_sort / insertion
    let (mn, mx) = min_max(&data[..b]);
    let rng = (mx as u64).wrapping_sub(mn as u64);
    if b <= 32 {
        insertion(&mut data[..b]);
    } else if rng >= 64 {
        bucket_sort(&mut data[..b], mn, rng);
    } else {
        count_compact::<64>(&mut data[..b], mn, rng as usize + 1);
    }
    insertion(&mut xp[..m]);
    insertion(&mut ex[..ne0]);
    let mut r_idx = b;
    let mut ix = m;
    let mut ne = ne0;
    let mut w = n;
    while r_idx > 0 {
        r_idx -= 1;
        let v = data[r_idx];
        let mut c = reps;
        while ix > 0 && xp[ix - 1] == v && c > 0 {
            c -= 1;
            ix -= 1;
        }
        while ne > 0 && ex[ne - 1] > v {
            w -= 1;
            ne -= 1;
            data[w] = ex[ne];
        }
        if c > 0 {
            w -= c;
            data[w..w + c].fill(v);
        }
    }
    while ne > 0 {
        w -= 1;
        ne -= 1;
        data[w] = ex[ne];
    }
    true
}

#[inline(never)]
fn natural_runs_i10k(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 64 {
        return false;
    }
    let mut e = 1usize;
    let mut prev = data[0];
    let mut desc = 0u64;
    if data[1] < prev {
        while e < n && data[e] < prev {
            prev = data[e];
            e += 1;
        }
        desc = 1;
    } else {
        while e < n && data[e] >= prev {
            prev = data[e];
            e += 1;
        }
    }
    if e < 12 {
        return false;
    }
    natural_runs_i10k_cold(data, e, desc)
}

#[cold]
#[inline(never)]
fn natural_runs_i10k_cold(data: &mut [i64], first_e: usize, mut desc: u64) -> bool {
    let n = data.len();
    let mut bounds = [0usize; 65];
    let mut runs = 1usize;
    let mut s = first_e;
    while s < n {
        if runs == 64 {
            if desc & 1 == 0 && first_e * 4 >= n * 3 {
                let tail = &mut data[first_e..];
                if tail.len() <= 32 {
                    insertion(tail);
                } else {
                    let (mn, mx) = min_max(tail);
                    let rng = (mx as u64).wrapping_sub(mn as u64);
                    if rng >= 64 {
                        bucket_sort(tail, mn, rng);
                    } else {
                        count_compact::<64>(tail, mn, rng as usize + 1);
                    }
                }
                // Merge sorted prefix [0..first_e] and sorted tail [first_e..n]
                let mut buf = [data[0]; 1280];
                let tlen = n - first_e;
                buf[..tlen].copy_from_slice(&data[first_e..n]);
                let (mut i, mut j, mut w) = (first_e, tlen, n);
                while i > 0 && j > 0 {
                    w -= 1;
                    if data[i - 1] > buf[j - 1] {
                        i -= 1;
                        data[w] = data[i];
                    } else {
                        j -= 1;
                        data[w] = buf[j];
                    }
                }
                if j > 0 {
                    data[..j].copy_from_slice(&buf[..j]);
                }
                return true;
            }
            return false;
        }
        let mut e = s + 1;
        let mut prev = data[s];
        if e < n && data[e] < prev {
            while e < n && data[e] < prev {
                prev = data[e];
                e += 1;
            }
            desc |= 1 << runs;
        } else {
            while e < n && data[e] >= prev {
                prev = data[e];
                e += 1;
            }
        }
        bounds[runs] = s;
        runs += 1;
        s = e;
        if runs == 4 && s < 64 {
            return false;
        }
    }
    bounds[runs] = n;
    let mut buf = [data[0]; 1280];
    for r in 0..runs {
        let (lo, hi) = (bounds[r], bounds[r + 1]);
        if (desc >> r) & 1 != 0 {
            for (d, &x) in buf[lo..hi].iter_mut().zip(data[lo..hi].iter().rev()) {
                *d = x;
            }
        } else {
            buf[lo..hi].copy_from_slice(&data[lo..hi]);
        }
    }
    let mut in_buf = true;
    let mut width = 1usize;
    while width < runs {
        let mut r = 0usize;
        while r < runs {
            let lo = bounds[r];
            let mid = bounds[(r + width).min(runs)];
            let hi = bounds[(r + 2 * width).min(runs)];
            let (src, dst) = if in_buf { (&buf[..n], &mut data[..n]) } else { (&data[..n], &mut buf[..n]) };
            let (mut i, mut j, mut k) = (lo, mid, lo);
            while i + 8 <= mid && j + 8 <= hi {
                if src[i + 7] <= src[j] {
                    if i + 16 <= mid && src[i + 15] <= src[j] {
                        if i + 32 <= mid && src[i + 31] <= src[j] {
                            dst[k..k + 32].copy_from_slice(&src[i..i + 32]);
                            i += 32; k += 32;
                        } else {
                            dst[k..k + 16].copy_from_slice(&src[i..i + 16]);
                            i += 16; k += 16;
                        }
                    } else {
                        dst[k..k + 8].copy_from_slice(&src[i..i + 8]);
                        i += 8; k += 8;
                    }
                } else if src[j + 7] < src[i] {
                    if j + 16 <= hi && src[j + 15] < src[i] {
                        if j + 32 <= hi && src[j + 31] < src[i] {
                            dst[k..k + 32].copy_from_slice(&src[j..j + 32]);
                            j += 32; k += 32;
                        } else {
                            dst[k..k + 16].copy_from_slice(&src[j..j + 16]);
                            j += 16; k += 16;
                        }
                    } else {
                        dst[k..k + 8].copy_from_slice(&src[j..j + 8]);
                        j += 8; k += 8;
                    }
                } else if src[i + 3] <= src[j] {
                    dst[k..k + 4].copy_from_slice(&src[i..i + 4]);
                    i += 4; k += 4;
                } else if src[j + 3] < src[i] {
                    dst[k..k + 4].copy_from_slice(&src[j..j + 4]);
                    j += 4; k += 4;
                } else if src[j] < src[i] {
                    dst[k] = src[j]; j += 1; k += 1;
                } else {
                    dst[k] = src[i]; i += 1; k += 1;
                }
            }
            while i < mid && j < hi {
                if src[j] < src[i] {
                    dst[k] = src[j]; j += 1;
                } else {
                    dst[k] = src[i]; i += 1;
                }
                k += 1;
            }
            if i < mid { dst[k..hi].copy_from_slice(&src[i..mid]); }
            else if j < hi { dst[k..hi].copy_from_slice(&src[j..hi]); }
            r += 2 * width;
        }
        in_buf = !in_buf;
        width <<= 1;
    }
    if in_buf {
        data.copy_from_slice(&buf[..n]);
    }
    true
}

const BLOCK: usize = 16;

#[inline(never)]
fn sort_pairs(pairs: &mut [(i64, u16); 128], m: usize) {
    const RUN: usize = BLOCK;
    let mut lo = 0;
    while lo < m {
        let hi = (lo + RUN).min(m);
        for i in lo + 1..hi {
            let cur = pairs[i];
            let mut j = i;
            while j > lo && cur.0 < pairs[j - 1].0 {
                pairs[j] = pairs[j - 1];
                j -= 1;
            }
            pairs[j] = cur;
        }
        lo = hi;
    }
    if m <= RUN {
        return;
    }
    let mut tmp = [(0i64, 0u16); 128];
    let mut width = RUN;
    let mut in_tmp = false;
    while width < m {
        let (src, dst) = if in_tmp { (&tmp, &mut *pairs) } else { (&*pairs, &mut tmp) };
        let mut lo = 0;
        while lo < m {
            let mid = (lo + width).min(m);
            let hi = (lo + 2 * width).min(m);
            let (mut a, mut b, mut o) = (lo, mid, lo);
            while a < mid && b < hi {
                let take_b = src[b].0 < src[a].0;
                dst[o] = if take_b { src[b] } else { src[a] };
                b += take_b as usize;
                a += (!take_b) as usize;
                o += 1;
            }
            dst[o..o + mid - a].copy_from_slice(&src[a..mid]);
            o += mid - a;
            dst[o..hi].copy_from_slice(&src[b..hi]);
            lo = hi;
        }
        in_tmp = !in_tmp;
        width *= 2;
    }
    if in_tmp {
        pairs[..m].copy_from_slice(&tmp[..m]);
    }
}

#[cold]
fn nfu_try_i10k(data: &mut [i64]) -> bool {
    let n = data.len();
    let mut keys = [0i64; 256];
    let mut cnt = [0u16; 256];
    let mut used = 0usize;
    let mut p = n;
    let mut last_k = data[0];
    let mut last_s = usize::MAX;
    let probe_end = (n >> 1).min(128);
    for i in 0..probe_end {
        let k = data[i];
        if last_s != usize::MAX && k == last_k {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = ((k as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 56) as usize;
        while cnt[s] != 0 && keys[s] != k {
            s = (s + 1) & 255;
        }
        if cnt[s] == 0 {
            if used == 128 {
                return false;
            }
            keys[s] = k;
            used += 1;
        }
        cnt[s] += 1;
        last_k = k;
        last_s = s;
    }
    'scan: for i in probe_end..n {
        let k = data[i];
        if last_s != usize::MAX && k == last_k {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = ((k as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 56) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 128 {
                    p = i;
                    break 'scan;
                }
                keys[s] = k;
                cnt[s] = 1;
                used += 1;
                last_k = k;
                last_s = s;
                break;
            }
            if keys[s] == k {
                cnt[s] += 1;
                last_k = k;
                last_s = s;
                break;
            }
            s = (s + 1) & 255;
        }
    }
    if p < n - (n >> 2) {
        return false;
    }
    let mut pairs = [(0i64, 0u16); 128];
    let mut m = 0usize;
    for s in 0..256 {
        if cnt[s] != 0 {
            pairs[m] = (keys[s], cnt[s]);
            m += 1;
        }
    }
    sort_pairs(&mut pairs, m);
    if p == n {
        let mut w = 0usize;
        for &(k, c) in &pairs[..m] {
            let cu = c as usize;
            data[w..w + cu].fill(k);
            w += cu;
        }
        return true;
    }
    let tail = &mut data[p..n];
    if tail.len() <= 32 {
        insertion(tail);
    } else {
        let (mn, mx) = min_max(tail);
        let rng = (mx as u64).wrapping_sub(mn as u64);
        if rng >= 64 {
            bucket_sort(tail, mn, rng);
        } else {
            count_compact::<64>(tail, mn, rng as usize + 1);
        }
    }
    let mut w = 0usize;
    let mut t = p;
    for &(k, c) in &pairs[..m] {
        while t < n && data[t] < k {
            data[w] = data[t];
            w += 1;
            t += 1;
        }
        let cu = c as usize;
        data[w..w + cu].fill(k);
        w += cu;
    }
    while t < n {
        data[w] = data[t];
        w += 1;
        t += 1;
    }
    true
}

#[inline(always)]
fn brp_gate(data: &[i64]) -> bool {
    const STARTS: [usize; 15] = [640, 426, 320, 256, 213, 182, 160, 142, 128, 116, 106, 98, 91, 85, 80];
    if data.len() != 1280 {
        return true;
    }
    let x = data[0];
    let mut hit = false;
    for &b in STARTS.iter() {
        hit |= data[b] == x;
    }
    hit
}

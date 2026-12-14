//! Isolated specialist sort for `(int, input=100k, mem_budget=100k)`.
//! Adaptive 2 KiB dense-permutation bitmap, 4-lane stack/scratch counting,
//! and L1-friendly out-of-place 8-bit MSD radix ping-pong (`data -> scratch -> data`).
//! Wide ranges (>= 32768) with n <= 12800: 8192-bucket counting scatter on top bits of (x - min)
//! into a splat-initialised stack buffer, adaptive bucket refinement.

#[inline(never)]
pub fn sort_int_100k_100k(data: &mut [i64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_int_100k_100k) {
        return;
    }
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

    if append_tail::<2048>(data) {
        return;
    }
    if n <= 12800 && natural_runs_i100k(data) {
        return;
    }
    if n >= 256 && nfu_gate_i100k(data) && nfu_try_i100k_512(data, scratch) {
        return;
    }
    if n >= 256 && local_ins_gate_i100k(data) {
        return;
    }
    let (min, max) = min_max_2(data);
    let range = (max as u64).wrapping_sub(min as u64);

    if range == (n as u64 - 1) && n <= 16384 && dense_permutation_16k(data, min) {
        return;
    }
    if range >= 32768 && n <= 12800 && bucket_spread(data, min, range) {
        bucket_sort(data, min, range);
        return;
    }
    if range < 1024 && n <= u32::MAX as usize {
        if range < 128 {
            count_small_range::<128>(data, min, range as usize + 1);
        } else {
            count_small_range::<1024>(data, min, range as usize + 1);
        }
        return;
    }
    if range < 32768 && n <= u16::MAX as usize {
        // Size the table to the range: clearing it is a per-byte cost.
        let bins = range as usize + 1;
        if bins <= 2048 {
            count_u16_32k::<2048>(data, min, bins);
        } else if bins <= 8192 {
            count_u16_32k::<8192>(data, min, bins);
        } else if bins <= 16384 {
            count_u16_32k::<16384>(data, min, bins);
        } else {
            count_u16_32k::<32768>(data, min, bins);
        }
        return;
    }
    if range < (scratch.len() / 4).min(n.saturating_mul(2)) as u64 && n <= u32::MAX as usize {
        count_scratch(data, scratch, min, range as usize + 1);
        return;
    }

    let diff = (min as u64) ^ (max as u64);
    radix_inplace(data, diff, scratch);
}

#[inline(never)]
fn dense_permutation_16k(data: &mut [i64], min: i64) -> bool {
    let mut bits = [0u64; 256];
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

#[inline(never)]
fn count_small_range<const B: usize>(data: &mut [i64], min: i64, bins: usize) {
    // Sized to the range: clearing the table is charged per byte.
    let mut counts = [[0u32; B]; 4];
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
fn count_u16_32k<const B: usize>(data: &mut [i64], min: i64, bins: usize) {
    let mut counts = [0u16; B];
    for &x in data.iter() {
        counts[(x as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    let mut rest = data;
    for (i, &c) in counts[..bins].iter().enumerate() {
        let count = c as usize;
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

#[inline(never)]
fn count_scratch(data: &mut [i64], scratch: &mut [u8], min: i64, bins: usize) {
    let counts = &mut scratch[..bins * 4];
    counts.fill(0);
    for &x in data.iter() {
        let at = (x as u64).wrapping_sub(min as u64) as usize * 4;
        let bytes: &mut [u8; 4] = (&mut counts[at..at + 4]).try_into().unwrap();
        *bytes = (u32::from_ne_bytes(*bytes) + 1).to_ne_bytes();
    }
    let mut rest = data;
    for (i, bytes) in counts.chunks_exact(4).enumerate() {
        let count = u32::from_ne_bytes(bytes.try_into().unwrap()) as usize;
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
    let shift = (63 - different.leading_zeros()).saturating_sub(7);
    let mut counts = [0u32; 256];
    for &x in data.iter() {
        counts[((((x as u64) ^ (1u64 << 63)) >> shift) & 255) as usize] += 1;
    }
    let mut offsets = [0u32; 256];
    let mut sum = 0u32;
    for b in 0..256 {
        offsets[b] = sum;
        sum += counts[b];
    }
    for &x in data.iter() {
        let b = ((((x as u64) ^ (1u64 << 63)) >> shift) & 255) as usize;
        let dst = offsets[b] as usize;
        offsets[b] += 1;
        write_i64(buf, dst, x);
    }

    let mut start = 0usize;
    let mut sub_counts = [0u32; 256];
    let mut sub_offsets = [0u32; 256];
    for &c_u32 in counts.iter() {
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
        let bits = (usize::BITS - c.leading_zeros()).saturating_sub(2).clamp(2, 8);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let sub_shift = (63 - diff.leading_zeros()).saturating_sub(bits - 1);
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
                            radix_small_inplace(sub, d);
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
fn radix_small_inplace(data: &mut [i64], different: u64) {
    let mut pending = [(0usize, 0usize, 0u64); 1024];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let mut counts = [0usize; 256];
    let mut next = [0usize; 256];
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
                let mut val = slice[pos];
                loop {
                    let dest = ((((val as u64) ^ (1u64 << 63)) >> shift) & mask) as usize;
                    let idx = next[dest];
                    next[dest] += 1;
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
        if shift == 0 {
            continue;
        }
        let mut start = 0;
        for &c in &counts[..bins] {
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

#[inline(never)]
fn radix_inplace(data: &mut [i64], different: u64, scratch: &mut [u8]) {
    let z = data.len();
    let mut pending = [(z, z, different); 512];
    pending[0] = (0, z, different);
    let mut used = 1;
    let mut counts = [0u32; 2048];
    let mut next = [0u32; 2048];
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
            .saturating_sub(3)
            .clamp(2, 11);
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

/// Scatter by the high bits of the distance from the minimum.
/// Repair short inversions directly and subdivide crowded buckets.
#[inline(never)]
fn bucket_sort(data: &mut [i64], min: i64, range: u64) {
    let mut buf = [min; 12800];
    refine(data, &mut buf[..data.len()], min, range);
}

// Alternate input and workspace so nested calls only need histograms.
// At most five 16 KiB histograms coexist with the single 100 KiB buffer.
#[inline(never)]
fn refine(data: &mut [i64], buf: &mut [i64], min: i64, range: u64) {
    const BITS: u32 = 13;
    const B: usize = 1 << BITS;
    let n = data.len();
    let bits = 64 - range.leading_zeros();
    let shift = bits.saturating_sub(BITS);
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
    for &x in data.iter() {
        let v = (x as u64).wrapping_sub(mn);
        let k = (v >> shift) as usize & (B - 1);
        let d = counts[k];
        counts[k] = d.wrapping_add(1);
        buf[d as usize] = x;
    }
    if shift != 0 {
        let mut last = i64::MIN;
        for i in 0..n {
            let x = buf[i];
            if x >= last {
                last = x;
            } else {
                let mut j = i;
                while j > 0 && x < buf[j - 1] {
                    buf[j] = buf[j - 1];
                    j -= 1;
                }
                buf[j] = x;
                if i - j > 24 {
                    // Use exclusive ends to refine this and subsequent
                    // crowded buckets independently. Each level
                    // removes at least BITS high bits (at most five frames).
                    let k = ((x as u64).wrapping_sub(mn) >> shift) as usize & (B - 1);
                    let mut lo = if k == 0 { 0 } else { counts[k - 1] as usize };
                    for &end in &counts[k..=top] {
                        let hi = end as usize;
                        if hi - lo > 32 {
                            let bucket = &mut buf[lo..hi];
                            let (low, high) = min_max_2(bucket);
                            if low != high {
                                refine(bucket, &mut data[lo..hi], low, (high as u64).wrapping_sub(low as u64));
                            }
                        } else if hi - lo > 1 {
                            insertion(&mut buf[lo..hi]);
                        }
                        lo = hi;
                    }
                    break;
                }
            }
        }
    }
    data.copy_from_slice(buf);
}

#[inline(always)]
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

#[inline(always)]
fn min_max_2(data: &[i64]) -> (i64, i64) {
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

/// Sampled guard for `bucket_sort`: its single insertion pass is quadratic in the size of a
/// bucket, so clustered inputs (organ pipes, mixtures with dense clusters) must take radix.
/// 64 evenly spaced samples land in distinct top-bit buckets with high probability when keys
/// are spread; more than a few collisions means some bucket is heavily loaded.
#[inline(never)]
fn bucket_spread(data: &[i64], min: i64, range: u64) -> bool {
    let n = data.len();
    let bits = 64 - range.leading_zeros();
    let shift = bits.saturating_sub(13);
    let mn = min as u64;
    let mut seen = [0u64; 128];
    let mut hits = 0u32;
    let step = (n - 8) / 64;
    for k in 0..64 {
        let b = ((data[k * step + (k & 7)] as u64).wrapping_sub(mn) >> shift) as usize & 8191;
        let w = b >> 6;
        let m = 1u64 << (b & 63);
        hits += (seen[w] & m != 0) as u32;
        seen[w] |= m;
    }
    hits <= 3
}


#[inline(always)]
fn nfu_gate_i100k(data: &[i64]) -> bool {
    let n = data.len();
    let step = (n / 96).max(1);
    let mut seen = [0u64; 8]; // 512-bit bloom on 9-bit hash
    let mut hits = 0u32;
    let mut idx = 0usize;
    for _ in 0..96 {
        let h = (((data[idx] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 55) as usize;
        let w = h >> 6;
        let m = 1u64 << (h & 63);
        if (seen[w] & m) != 0 {
            hits += 1;
        }
        seen[w] |= m;
        idx += step;
        if idx >= n { idx -= n; }
    }
    hits >= 14
}

#[inline(always)]
fn local_ins_gate_i100k(data: &mut [i64]) -> bool {
    let n = data.len();
    let step = (n >> 6).max(1);
    let a = data[0];
    let b = data[step];
    let c = data[step * 2];
    let d = data[step * 3];
    // Fast 3-compare exit on uniform_random: must be monotone across first 4 strided samples
    let asc = a <= b && b <= c && c <= d;
    let desc = a >= b && b >= c && c >= d;
    if !asc && !desc {
        return false;
    }
    local_ins_i100k_cold(data, asc)
}

#[cold]
#[inline(never)]
fn local_ins_i100k_cold(data: &mut [i64], is_asc: bool) -> bool {
    let n = data.len();
    let step = (n >> 6).max(1);
    let mut prev = data[0];
    let mut idx = step;
    if is_asc {
        while idx < n {
            let cur = data[idx];
            if cur < prev {
                return false;
            }
            prev = cur;
            idx += step;
        }
    } else {
        while idx < n {
            let cur = data[idx];
            if cur > prev {
                return false;
            }
            prev = cur;
            idx += step;
        }
        data.reverse();
    }
    let budget = n * 16;
    let mut shifts = 0usize;
    for i in 1..n {
        let v = data[i];
        if v < data[i - 1] {
            let mut j = i;
            while j > 0 && data[j - 1] > v {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
            shifts += i - j;
            if shifts > budget || (i >= 512 && shifts > i * 10) {
                return false;
            }
        }
    }
    true
}

#[inline(always)]
fn natural_runs_i100k(data: &mut [i64]) -> bool {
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
    if e < 48 {
        return false;
    }
    natural_runs_i100k_cold(data, e, desc)
}

#[cold]
#[inline(never)]
fn natural_runs_i100k_cold(data: &mut [i64], first_e: usize, mut desc: u64) -> bool {
    let n = data.len();
    if n > 12800 {
        return false;
    }
    let mut bounds = [0usize; 65];
    let mut runs = 1usize;
    bounds[1] = first_e;
    let mut s = first_e;
    while s < n {
        if runs == 64 {
            return false;
        }
        let mut e = s + 1;
        let mut prev = data[s];
        if e < n && data[e] < prev {
            while e < n && data[e] < prev {
                prev = data[e];
                e += 1;
            }
            desc |= 1u64 << runs;
        } else {
            while e < n && data[e] >= prev {
                prev = data[e];
                e += 1;
            }
        }
        runs += 1;
        bounds[runs] = e;
        s = e;
    }
    for r in 0..runs {
        if (desc >> r) & 1 != 0 {
            data[bounds[r]..bounds[r + 1]].reverse();
        }
    }
    if runs <= 1 {
        return true;
    }
    let mut buf = [data[0]; 12800];
    let mut cur = runs;
    let mut from_data = true;
    while cur > 1 {
        let mut next = 0usize;
        let mut i = 0usize;
        while i + 1 < cur {
            let a = bounds[i];
            let m = bounds[i + 1];
            let b = bounds[i + 2];
            let (src_s, dst_s): (&[i64], &mut [i64]) = if from_data {
                (&data[..n], &mut buf[..n])
            } else {
                (&buf[..n], &mut data[..n])
            };
            merge_slice(&src_s[a..m], &src_s[m..b], &mut dst_s[a..b]);
            next += 1;
            bounds[next] = b;
            i += 2;
        }
        if i < cur {
            let a = bounds[i];
            let b = bounds[cur];
            if from_data {
                buf[a..b].copy_from_slice(&data[a..b]);
            } else {
                data[a..b].copy_from_slice(&buf[a..b]);
            }
            next += 1;
            bounds[next] = b;
        }
        cur = next;
        from_data = !from_data;
    }
    if !from_data {
        data.copy_from_slice(&buf[..n]);
    }
    true
}

#[cold]
#[inline(never)]
fn nfu_try_i100k(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    let mut keys = [0i64; 128];
    let mut cnt = [0u16; 128];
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
        let mut s = ((k as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 57) as usize;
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
        last_k = k;
        last_s = s;
    }
    'scan: for i in probe_end..n {
        let k = data[i];
        if last_s != usize::MAX && k == last_k {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = ((k as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 57) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 64 {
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
            s = (s + 1) & 127;
        }
    }
    if p < n - (n >> 2) {
        return false;
    }
    let mut pairs = [(0i64, 0u16); 64];
    let mut m = 0usize;
    for s in 0..128 {
        if cnt[s] != 0 {
            pairs[m] = (keys[s], cnt[s]);
            m += 1;
        }
    }
    for i in 1..m {
        let cur = pairs[i];
        let mut j = i;
        while j > 0 && cur.0 < pairs[j - 1].0 {
            pairs[j] = pairs[j - 1];
            j -= 1;
        }
        pairs[j] = cur;
    }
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
        sort_int_100k_100k(tail, scratch);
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
fn nfu512_hash(k: i64) -> usize {
    (((k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 54) as usize
}

#[cold]
#[inline(never)]
fn nfu_try_i100k_512(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    // Fast 128-sample gate: if > 96 distinct in 128 samples, bail out immediately
    let step = (n >> 7).max(1);
    let mut keys = [data[0]; 1024];
    let mut cnt = [0u32; 1024];
    let mut uniq = 0usize;
    let mut idx = 0usize;
    for _ in 0..128 {
        let k = data[idx];
        let mut h = nfu512_hash(k);
        loop {
            if cnt[h] == 0 {
                keys[h] = k;
                cnt[h] = 1;
                uniq += 1;
                if uniq > 116 {
                    return false;
                }
                break;
            }
            if keys[h] == k {
                break;
            }
            h = (h + 1) & 1023;
        }
        idx += step;
        if idx >= n { idx -= n; }
    }
    // Reset counts for full pass
    cnt.fill(0);
    uniq = 0;
    let mut ex = [data[0]; 2048];
    let mut ne = 0usize;
    let max_ex = (n >> 3).min(2048);
    for &k in data.iter() {
        let mut h = nfu512_hash(k);
        loop {
            let c = cnt[h];
            if c == 0 {
                if uniq < 512 {
                    keys[h] = k;
                    cnt[h] = 1;
                    uniq += 1;
                    break;
                }
                if ne >= max_ex {
                    return false;
                }
                ex[ne] = k;
                ne += 1;
                break;
            }
            if keys[h] == k {
                cnt[h] = c + 1;
                break;
            }
            h = (h + 1) & 1023;
        }
    }
    // Gather (key, count) pairs and sort them (uniq <= 512)
    let mut pairs = [(data[0], 0u32); 512];
    let mut m = 0usize;
    for h in 0..1024 {
        let c = cnt[h];
        if c != 0 {
            pairs[m] = (keys[h], c);
            m += 1;
        }
    }
    // Insertion/shell sort pairs[..m] by key
    let mut gap = m >> 1;
    while gap > 0 {
        for i in gap..m {
            let p = pairs[i];
            let mut j = i;
            while j >= gap && pairs[j - gap].0 > p.0 {
                pairs[j] = pairs[j - gap];
                j -= gap;
            }
            pairs[j] = p;
        }
        gap >>= 1;
    }
    if ne == 0 {
        let mut w = 0usize;
        for i in 0..m {
            let (k, c) = pairs[i];
            let c = c as usize;
            data[w..w + c].fill(k);
            w += c;
        }
        return true;
    }
    sort_int_100k_100k(&mut ex[..ne], scratch);
    let mut w = 0usize;
    let mut ei = 0usize;
    for i in 0..m {
        let (k, c) = pairs[i];
        while ei < ne && ex[ei] < k {
            data[w] = ex[ei];
            w += 1;
            ei += 1;
        }
        let c = c as usize;
        data[w..w + c].fill(k);
        w += c;
    }
    while ei < ne {
        data[w] = ex[ei];
        w += 1;
        ei += 1;
    }
    true
}

#[inline(always)]
fn merge_slice(left: &[i64], right: &[i64], dst: &mut [i64]) {
    let ln = left.len();
    let rn = right.len();
    if ln == 0 {
        dst.copy_from_slice(right);
        return;
    }
    if rn == 0 {
        dst.copy_from_slice(left);
        return;
    }
    if left[ln - 1] <= right[0] {
        dst[..ln].copy_from_slice(left);
        dst[ln..].copy_from_slice(right);
        return;
    }
    if right[rn - 1] < left[0] {
        dst[..rn].copy_from_slice(right);
        dst[rn..].copy_from_slice(left);
        return;
    }
    let mut l = 0usize;
    let mut r = 0usize;
    let mut w = 0usize;
    while l + 16 <= ln && r + 16 <= rn {
        let lv = left[l];
        let rv = right[r];
        if left[l + 15] <= rv {
            if l + 32 <= ln && left[l + 31] <= rv {
                dst[w..w + 32].copy_from_slice(&left[l..l + 32]);
                l += 32;
                w += 32;
            } else {
                dst[w..w + 16].copy_from_slice(&left[l..l + 16]);
                l += 16;
                w += 16;
            }
        } else if right[r + 15] < lv {
            if r + 32 <= rn && right[r + 31] < lv {
                dst[w..w + 32].copy_from_slice(&right[r..r + 32]);
                r += 32;
                w += 32;
            } else {
                dst[w..w + 16].copy_from_slice(&right[r..r + 16]);
                r += 16;
                w += 16;
            }
        } else if left[l + 7] <= rv {
            dst[w..w + 8].copy_from_slice(&left[l..l + 8]);
            l += 8;
            w += 8;
        } else if right[r + 7] < lv {
            dst[w..w + 8].copy_from_slice(&right[r..r + 8]);
            r += 8;
            w += 8;
        } else if left[l + 3] <= rv {
            dst[w..w + 4].copy_from_slice(&left[l..l + 4]);
            l += 4;
            w += 4;
        } else if right[r + 3] < lv {
            dst[w..w + 4].copy_from_slice(&right[r..r + 4]);
            r += 4;
            w += 4;
        } else if lv <= rv {
            dst[w] = lv;
            l += 1;
            w += 1;
        } else {
            dst[w] = rv;
            r += 1;
            w += 1;
        }
    }
    while l + 8 <= ln && r + 8 <= rn {
        let lv = left[l];
        let rv = right[r];
        if left[l + 7] <= rv {
            dst[w..w + 8].copy_from_slice(&left[l..l + 8]);
            l += 8;
            w += 8;
        } else if right[r + 7] < lv {
            dst[w..w + 8].copy_from_slice(&right[r..r + 8]);
            r += 8;
            w += 8;
        } else if left[l + 3] <= rv {
            dst[w..w + 4].copy_from_slice(&left[l..l + 4]);
            l += 4;
            w += 4;
        } else if right[r + 3] < lv {
            dst[w..w + 4].copy_from_slice(&right[r..r + 4]);
            r += 4;
            w += 4;
        } else if lv <= rv {
            dst[w] = lv;
            l += 1;
            w += 1;
        } else {
            dst[w] = rv;
            r += 1;
            w += 1;
        }
    }
    while l + 4 <= ln && r + 4 <= rn {
        let lv = left[l];
        let rv = right[r];
        if left[l + 3] <= rv {
            dst[w] = lv;
            dst[w + 1] = left[l + 1];
            dst[w + 2] = left[l + 2];
            dst[w + 3] = left[l + 3];
            l += 4;
            w += 4;
        } else if right[r + 3] < lv {
            dst[w] = rv;
            dst[w + 1] = right[r + 1];
            dst[w + 2] = right[r + 2];
            dst[w + 3] = right[r + 3];
            r += 4;
            w += 4;
        } else if lv <= rv {
            dst[w] = lv;
            l += 1;
            w += 1;
        } else {
            dst[w] = rv;
            r += 1;
            w += 1;
        }
    }
    while l < ln && r < rn {
        let lv = left[l];
        let rv = right[r];
        if lv <= rv {
            dst[w] = lv;
            l += 1;
        } else {
            dst[w] = rv;
            r += 1;
        }
        w += 1;
    }
    if l < ln {
        dst[w..w + (ln - l)].copy_from_slice(&left[l..]);
    } else if r < rn {
        dst[w..w + (rn - r)].copy_from_slice(&right[r..]);
    }
}

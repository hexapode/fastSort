//! Isolated specialist sort for `(int, input=1m, mem_budget=1k)`.
//! Adaptive dense-permutation bitmap, 4-lane stack/scratch counting, natural-run
//! merging, and L1-friendly MSD radix with scratch-buffered sub-bucket ping-pong.

#[inline(never)]
#[inline(never)]
fn sort_int_1m_100k_neon_cg_core(data: &mut [i64], scratch: &mut [u8]) {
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

    // Cheap signed-magnitude probe for small ranges around zero (e.g. FewUnique16/Sqrt).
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

    let counting_limit = (scratch.len() / 4).max(16384).min(n.saturating_mul(2)) as u64;
    let probe_min = data[0].min(data[n - 1]);
    let probe_max = data[0].max(data[n - 1]);
    let mut range = u64::MAX;
    let mut min = 0i64;
    let mut diff_hint = 0u64;

    if (probe_max as u64).wrapping_sub(probe_min as u64) < counting_limit.max(n as u64 + 1) {
        let first = data[0] as u64;
        let mut varying = 0u64;
        for &x in data.iter() {
            varying |= (x as u64) ^ first;
        }
        diff_hint = varying;
        range = varying;
        min = (first & !varying) as i64;
        if range >= counting_limit && range != (n as u64 - 1) {
            min = data[0];
            let mut max = data[0];
            for &x in data.iter() {
                min = min.min(x);
                max = max.max(x);
            }
            range = (max as u64).wrapping_sub(min as u64);
        }
    }

    if range == (n as u64 - 1) && n <= 65536 && dense_permutation(data, min) {
        return;
    }
    // An OR-span of exactly n - 1 that is not a permutation (organ pipes over
    // 0..=n/2) still needs its true range for the counting paths below.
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
        if range < (scratch.len() / 4) as u64 {
            count_scratch(data, scratch, min, range as usize + 1);
            return;
        }
        if range < 16384 {
            count_stack16k(data, min, range as usize + 1);
            return;
        }
    }
    // <= so organ pipes over 0..=n/2 (range exactly 65536) still count.
    if range <= 65536 && n >= 1024 && count_u16_range(data, min, range as usize + 1) {
        return;
    }

    // Ranges up to 2^17 (e.g. Zipf keys over 0..n): byte counts on the stack.
    if range < 131072 && n >= 4096 && count_u8_spill(data, min, range as usize + 1) {
        return;
    }
    if append_tail::<16384>(data) {
        return;
    }
    // Few strictly ascending runs over a moderate range: 4-bit stack counts.
    if nibble_runs(data) {
        return;
    }
    // Natural runs (OrganPipe, Sawtooth, SortedRuns) when scratch is available.
    if false && scratch.len() >= 1024 && natural_merge(data, scratch) {
        return;
    }

    if diff_hint == 0 {
        let first = (data[0] as u64) ^ (1u64 << 63);
        for &x in data.iter() {
            diff_hint |= ((x as u64) ^ (1u64 << 63)) ^ first;
        }
    }
    radix(data, diff_hint, scratch);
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
fn count_stack16k(data: &mut [i64], min: i64, bins: usize) {
    let mut counts = [0u32; 16384];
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

#[inline(never)]
fn count_u16_range(data: &mut [i64], min: i64, bins: usize) -> bool {
    let mut counts = [0u16; 65537];
    for &x in data.iter() {
        let idx = (x as u64).wrapping_sub(min as u64) as usize;
        if counts[idx] == u16::MAX {
            return false;
        }
        counts[idx] += 1;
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
    true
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
fn read_i64(buf: &[u8], i: usize) -> i64 {
    let at = i * 8;
    i64::from_ne_bytes(buf[at..at + 8].try_into().unwrap())
}

#[inline(always)]
fn write_i64(buf: &mut [u8], i: usize, v: i64) {
    let at = i * 8;
    buf[at..at + 8].copy_from_slice(&v.to_ne_bytes());
}

#[inline(never)]
fn natural_merge(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let mut ends = [0usize; 17];
    let mut runs = 0;
    let mut start = 0;
    while start < data.len() {
        if runs == 16 {
            return false;
        }
        let mut end = start + 1;
        if end < data.len() {
            let down = data[start] > data[end];
            end += 1;
            while end < data.len() && (data[end - 1] > data[end]) == down {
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
            merge_runs(&mut data[start..end], mid - start, scratch);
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
fn merge_runs(data: &mut [i64], mid: usize, scratch: &mut [u8]) {
    let capacity = scratch.len() / 8;
    let mut tasks = [(0usize, 0usize, 0usize); 128];
    tasks[0] = (0, mid, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, mid, hi) = tasks[used];
        if lo == mid || mid == hi || data[mid - 1] <= data[mid] {
            continue;
        }
        if mid - lo <= capacity {
            for (&v, chunk) in data[lo..mid].iter().zip(scratch.chunks_exact_mut(8)) {
                chunk.copy_from_slice(&v.to_ne_bytes());
            }
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a < mid - lo && b < hi {
                let x = read_i64(scratch, a);
                let y = data[b];
                if y < x {
                    data[out] = y;
                    b += 1;
                } else {
                    data[out] = x;
                    a += 1;
                }
                out += 1;
            }
            while a < mid - lo {
                data[out] = read_i64(scratch, a);
                a += 1;
                out += 1;
            }
            continue;
        }
        if hi - mid <= capacity {
            for (&v, chunk) in data[mid..hi].iter().zip(scratch.chunks_exact_mut(8)) {
                chunk.copy_from_slice(&v.to_ne_bytes());
            }
            let mut a = mid;
            let mut b = hi - mid;
            let mut out = hi;
            while a > lo && b > 0 {
                let x = data[a - 1];
                let y = read_i64(scratch, b - 1);
                out -= 1;
                if x > y {
                    a -= 1;
                    data[out] = x;
                } else {
                    b -= 1;
                    data[out] = y;
                }
            }
            while b > 0 {
                b -= 1;
                out -= 1;
                data[out] = read_i64(scratch, b);
            }
            continue;
        }
        let (first, second);
        if mid - lo > hi - mid {
            first = lo + (mid - lo) / 2;
            let val = data[first];
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m] < val {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            second = a;
        } else {
            second = mid + (hi - mid) / 2;
            let val = data[second];
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if val < data[m] {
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

#[inline(never)]
fn msd_buffered(data: &mut [i64], scratch: &mut [u8], different: u64) {
    let n = data.len();
    if different == 0 || n < 2 {
        return;
    }
    if n <= 32 {
        insertion(data);
        return;
    }
    let buf = &mut scratch[..n * 8];
    let bits = (usize::BITS - n.leading_zeros()).saturating_sub(2).clamp(2, 8);
    let bins = 1usize << bits;
    let mask = bins as u64 - 1;
    let shift = (63 - different.leading_zeros()).saturating_sub(bits - 1);
    let mut counts = [0u32; 256];
    for &x in data.iter() {
        let k = (x as u64) ^ (1u64 << 63);
        counts[((k >> shift) & mask) as usize] += 1;
    }
    let mut offsets = [0u32; 256];
    let mut sum = 0u32;
    for b in 0..bins {
        offsets[b] = sum;
        sum += counts[b];
    }
    for &x in data.iter() {
        let k = (x as u64) ^ (1u64 << 63);
        let b = ((k >> shift) & mask) as usize;
        let dst = offsets[b] as usize;
        offsets[b] += 1;
        write_i64(buf, dst, x);
    }
    for (dst, chunk) in data.iter_mut().zip(buf.chunks_exact(8)) {
        *dst = i64::from_ne_bytes(chunk.try_into().unwrap());
    }
    if shift == 0 {
        return;
    }
    let mut start = 0usize;
    for &c_u32 in &counts[..bins] {
        let c = c_u32 as usize;
        if c > 1 {
            let end = start + c;
            if c <= 32 {
                insertion(&mut data[start..end]);
            } else {
                let sub = &mut data[start..end];
                let first = (sub[0] as u64) ^ (1u64 << 63);
                let mut diff = 0u64;
                for &x in sub.iter() {
                    diff |= ((x as u64) ^ (1u64 << 63)) ^ first;
                }
                if diff != 0 {
                    msd_buffered(sub, scratch, diff);
                }
            }
        }
        start += c;
    }
}

#[inline(never)]
fn radix(data: &mut [i64], different: u64, scratch: &mut [u8]) {
    // Written before read: an opaque fill avoids a per-byte memset.
    let z = data.len();
    let mut pending = [(z, z, 0u64); 2048];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let mut counts = [0u32; 2048];
    let mut next = [0u32; 2048];
    let mut buf = [data[0]; 1024];
    while used > 0 {
        used -= 1;
        let (base, limit, different) = pending[used];
        let slice = &mut data[base..limit];
        if different == 0 || slice.len() < 2 {
            continue;
        }
        if slice.len() <= 32 {
            insertion(slice);
            continue;
        }
        if false && slice.len() <= scratch.len() / 8 && slice.len() <= u32::MAX as usize {
            msd_buffered(slice, scratch, different);
            continue;
        }
        let top_cap = if slice.len() > 32768 { top_bits(slice, different, 80, 11) } else { 8 };
        let bits = (usize::BITS - slice.len().leading_zeros())
            .saturating_sub(1)
            .clamp(2, top_cap);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let shift = (63 - different.leading_zeros()).saturating_sub(bits - 1);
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
            for &value in slice.iter() {
                let dest = ((((value as u64) ^ (1u64 << 63)) >> shift) & mask) as usize;
                let idx = next[dest] as usize;
                next[dest] = (idx + 1) as u32;
                buf[idx] = value;
            }
            slice.copy_from_slice(&buf[..slice.len()]);
        } else {
            let mut start = 0u32;
            for b in 0..bins {
                let end = start + counts[b];
                while next[b] < end {
                    let pos = next[b] as usize;
                    let mut value = slice[pos];
                    loop {
                        let dest = ((((value as u64) ^ (1u64 << 63)) >> shift) & mask) as usize;
                        let index = next[dest] as usize;
                        next[dest] = (index + 1) as u32;
                        let displaced = slice[index];
                        slice[index] = value;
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
            if count > 1 {
                if count <= 32 {
                    insertion(&mut slice[start..end]);
                } else {
                    let bucket = &slice[start..end];
                    let first = (bucket[0] as u64) ^ (1u64 << 63);
                    let mut diff = 0u64;
                    for &x in bucket.iter() {
                        diff |= ((x as u64) ^ (1u64 << 63)) ^ first;
                    }
                    if diff != 0 {
                        if used < pending.len() {
                            pending[used] = (base + start, base + end, diff);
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

// A few strictly ascending runs (at most 15) mean each key occurs at most 15
// times, so 4-bit counts over the key range fit in half a byte per key.
// Counting then rebuilds the output in two linear passes. Anything else
// (a repeated key inside a run, too many runs, too wide a range) returns
// false before the slice is modified.
#[inline(never)]
fn nibble_runs(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    // Run-structured inputs have almost no descents: one sampled descent
    // rejects organ pipes, appended tails and random data without a scan.
    let step = n / 129;
    for s in 1..129 {
        let i = s * step;
        if data[i + 1] <= data[i] {
            return false;
        }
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
    const NB: usize = 98304;
    // Narrower ranges are cheaper for the 16-bit counting path.
    if range < 65536 || range >= 2 * NB as u64 - 2 || range >= 4 * n as u64 {
        return false;
    }
    let bytes = (range as usize) / 2 + 1;
    // 96 KiB of stack nibbles: no caller scratch is needed for the counts.
    let mut table = [0u8; NB];
    let counts = &mut table[..bytes];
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


/// Counting for ranges up to 131072 keys without scratch: one byte per key,
/// with keys that pass 255 occurrences spilled (in steps of 256) into a small
/// hash. Returns false, before the slice is modified, if too many keys spill.
#[inline(never)]
fn count_u8_spill(data: &mut [i64], min: i64, bins: usize) -> bool {
    const BINS: usize = 131072;
    const H: usize = 1024;
    if bins > BINS || data.len() > u32::MAX as usize {
        return false;
    }
    let mut c8 = [0u8; BINS];
    let mut heavy = [0u64; BINS / 64];
    let z = data.len() as u32;
    let mut hk = [z; H];
    let mut hv = [0u32; H];
    let mut spilled = 0;
    for &x in data.iter() {
        let at = (x as u64).wrapping_sub(min as u64) as usize & (BINS - 1);
        let c = c8[at];
        if c == 255 {
            // Spill 256 occurrences into the hash and restart the byte.
            let word = &mut heavy[at >> 6];
            let bit = 1u64 << (at & 63);
            let mut h = (at.wrapping_mul(0x9E37_79B9) >> 7) & (H - 1);
            if *word & bit == 0 {
                if spilled == H / 2 {
                    return false;
                }
                spilled += 1;
                *word |= bit;
                while hv[h] != 0 {
                    h = (h + 1) & (H - 1);
                }
                hk[h] = at as u32;
            } else {
                while hk[h] != at as u32 || hv[h] == 0 {
                    h = (h + 1) & (H - 1);
                }
            }
            hv[h] += 256;
            c8[at] = 0;
        } else {
            c8[at] = c + 1;
        }
    }
    let mut rest = data;
    for i in 0..bins {
        let mut count = c8[i] as usize;
        if heavy[i >> 6] >> (i & 63) & 1 != 0 {
            let mut h = (i.wrapping_mul(0x9E37_79B9) >> 7) & (H - 1);
            while hk[h] != i as u32 || hv[h] == 0 {
                h = (h + 1) & (H - 1);
            }
            count += hv[h] as usize;
        }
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


#[inline(never)]
fn sort_int_1m_100k_brp(data: &mut [i64], scratch: &mut [u8]) {
    if neon_adaptive_runs_i(data, scratch) {
        return;
    }
    if let Some(mid) = neon_few_unique_hash_i(data) {
        if mid < data.len() {
            sort_int_1m_100k_neon_cg_core(&mut data[mid..], scratch);
            neon_merge_two(data, mid);
        }
        return;
    }
    sort_int_1m_100k_neon_cg_core(data, scratch);
}

#[inline(never)]
fn neon_adaptive_runs_i(data: &mut [i64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    let dir = neon_sampled_nearly_sorted(data);
    if dir != 0 {
        if dir < 0 {
            if is_ordered_blk::<true>(data) {
                data.reverse();
                return true;
            }
            data.reverse();
        } else if is_ordered_blk::<false>(data) {
            return true;
        }
        if neon_partial_insertion(data, n * 4) {
            return true;
        }
    }
    let mut ends = [n; 129];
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
        sort_int_1m_100k_neon_cg_core(&mut data[first_asc_end..], scratch);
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
            while a + 8 <= left_len && b + 8 <= hi {
                let bv = buf[a];
                let dv = data[b];
                if buf[a + 7] <= dv {
                    if a + 16 <= left_len && buf[a + 15] <= dv {
                        if a + 32 <= left_len && buf[a + 31] <= dv {
                            data[out..out + 32].copy_from_slice(&buf[a..a + 32]);
                            a += 32;
                            out += 32;
                        } else {
                            data[out..out + 16].copy_from_slice(&buf[a..a + 16]);
                            a += 16;
                            out += 16;
                        }
                    } else {
                        data[out..out + 8].copy_from_slice(&buf[a..a + 8]);
                        a += 8;
                        out += 8;
                    }
                } else if data[b + 7] < bv {
                    if b + 16 <= hi && data[b + 15] < bv {
                        if b + 32 <= hi && data[b + 31] < bv {
                            data.copy_within(b..b + 32, out);
                            b += 32;
                            out += 32;
                        } else {
                            data.copy_within(b..b + 16, out);
                            b += 16;
                            out += 16;
                        }
                    } else {
                        data.copy_within(b..b + 8, out);
                        b += 8;
                        out += 8;
                    }
                } else if buf[a + 3] <= dv {
                    data[out..out + 4].copy_from_slice(&buf[a..a + 4]);
                    a += 4;
                    out += 4;
                } else if data[b + 3] < bv {
                    data.copy_within(b..b + 4, out);
                    b += 4;
                    out += 4;
                } else if dv < bv {
                    data[out] = dv;
                    b += 1;
                    out += 1;
                } else {
                    data[out] = bv;
                    a += 1;
                    out += 1;
                }
            }
            while a + 4 <= left_len && b + 4 <= hi {
                let bv = buf[a];
                let dv = data[b];
                if buf[a + 3] <= dv {
                    data[out] = bv;
                    data[out + 1] = buf[a + 1];
                    data[out + 2] = buf[a + 2];
                    data[out + 3] = buf[a + 3];
                    a += 4;
                    out += 4;
                } else if data[b + 3] < bv {
                    data[out] = dv;
                    data[out + 1] = data[b + 1];
                    data[out + 2] = data[b + 2];
                    data[out + 3] = data[b + 3];
                    b += 4;
                    out += 4;
                } else if dv < bv {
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
            while a >= lo + 8 && b >= 8 {
                let dv = data[a - 1];
                let bv = buf[b - 1];
                if data[a - 8] > bv {
                    if a >= lo + 16 && data[a - 16] > bv {
                        if a >= lo + 32 && data[a - 32] > bv {
                            data.copy_within(a - 32..a, out - 32);
                            a -= 32;
                            out -= 32;
                        } else {
                            data.copy_within(a - 16..a, out - 16);
                            a -= 16;
                            out -= 16;
                        }
                    } else {
                        data.copy_within(a - 8..a, out - 8);
                        a -= 8;
                        out -= 8;
                    }
                } else if buf[b - 8] >= dv {
                    if b >= 16 && buf[b - 16] >= dv {
                        if b >= 32 && buf[b - 32] >= dv {
                            data[out - 32..out].copy_from_slice(&buf[b - 32..b]);
                            b -= 32;
                            out -= 32;
                        } else {
                            data[out - 16..out].copy_from_slice(&buf[b - 16..b]);
                            b -= 16;
                            out -= 16;
                        }
                    } else {
                        data[out - 8..out].copy_from_slice(&buf[b - 8..b]);
                        b -= 8;
                        out -= 8;
                    }
                } else if data[a - 4] > bv {
                    data.copy_within(a - 4..a, out - 4);
                    a -= 4;
                    out -= 4;
                } else if buf[b - 4] >= dv {
                    data[out - 4..out].copy_from_slice(&buf[b - 4..b]);
                    b -= 4;
                    out -= 4;
                } else if dv > bv {
                    a -= 1;
                    out -= 1;
                    data[out] = dv;
                } else {
                    b -= 1;
                    out -= 1;
                    data[out] = bv;
                }
            }
            while a >= lo + 4 && b >= 4 {
                let dv = data[a - 1];
                let bv = buf[b - 1];
                if data[a - 4] > bv {
                    data[out - 1] = dv;
                    data[out - 2] = data[a - 2];
                    data[out - 3] = data[a - 3];
                    data[out - 4] = data[a - 4];
                    a -= 4;
                    out -= 4;
                } else if buf[b - 4] >= dv {
                    data[out - 1] = bv;
                    data[out - 2] = buf[b - 2];
                    data[out - 3] = buf[b - 3];
                    data[out - 4] = buf[b - 4];
                    b -= 4;
                    out -= 4;
                } else if dv > bv {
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

fn neon_sampled_nearly_sorted(data: &[i64]) -> i8 {
    let n = data.len();
    if n < 512 {
        return 0;
    }
    let stride = (n - 1) / 64;
    let mut asc_bad = 0usize;
    let mut desc_bad = 0usize;
    let mut prev = data[0];
    for sample in 1..=64 {
        let cur = data[sample * stride];
        if prev > cur {
            asc_bad += 1;
        }
        if prev < cur {
            desc_bad += 1;
        }
        if asc_bad > 0 && desc_bad > 0 {
            return 0;
        }
        prev = cur;
    }
    if asc_bad == 0 { 1 } else if desc_bad == 0 { -1 } else { 0 }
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
pub fn sort_int_1m_100k(data: &mut [i64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_int_1m_100k_brp) {
        return;
    }
    sort_int_1m_100k_brp(data, scratch);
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


/// Sample the 8-bit top digit of 64 evenly spaced keys. Random input spreads
/// over ~56 distinct digits; clustered input (few occupied digits) gets a
/// wider first pass so its crowded buckets split further.
#[inline(never)]
fn top_bits(slice: &[i64], different: u64, thr: u32, wide: u32) -> u32 {
    let shift = (63 - different.leading_zeros()).saturating_sub(7);
    let step = slice.len() >> 7;
    let mut seen = [0u64; 4];
    for t in 0..128 {
        let d = ((((slice[t * step] as u64) ^ (1u64 << 63)) >> shift) & 255) as usize;
        seen[d >> 6] |= 1u64 << (d & 63);
    }
    let distinct = seen[0].count_ones() + seen[1].count_ones() + seen[2].count_ones() + seen[3].count_ones();
    if distinct <= thr { wide } else { 8 }
}

//! Isolated integer specialist: adaptive counting and in-place MSD radix sorting.
//! Bounded ranges use caller-scratch counting when they fit.
//! Scratch-fitting partitions use buffered LSD passes; shorter scratch falls back
//! to in-place partitioning. No allocation and bounded stack independent of input length.

#[inline(never)]
pub fn sort_int_10g_100m(data: &mut [i64], scratch: &mut [u8]) {
    if data.len() < 2 || is_ordered_blk::<false>(data) {
        return;
    }
    if is_ordered_blk::<true>(data) {
        data.reverse();
        return;
    }
    if nibble_runs(data, scratch) {
        return;
    }
    if data.len() <= 32 {
        insertion(data);
        return;
    }
    if data.len() >= 4096 && sampled_nearly_sorted(data) && partial_insertion(data, data.len() / 2) {
        return;
    }
    let mut min = data[0];
    let mut max = min;
    for &x in data.iter() {
        min = min.min(x);
        max = max.max(x);
    }
    // Unsigned subtraction represents even the full signed span without overflow.
    let range = (max as u64).wrapping_sub(min as u64);
    // Exactly n consecutive values: place each key at its own offset. Mostly
    // ordered permutations move only displaced keys. A duplicate proves the
    // range is not a permutation; the multiset is unchanged for the fallback.
    if range == data.len() as u64 - 1 && place_dense(data, min) {
        return;
    }
    if range < 16384 && data.len() <= u32::MAX as usize {
        count_range(data, min, range as usize + 1);
    } else if data.len() <= u32::MAX as usize
        && range < (scratch.len() / 4).min(data.len().saturating_mul(2)) as u64
    {
        count_scratch(data, scratch, min, range as usize + 1);
    } else {
        radix(data, scratch);
    }
}

#[inline(always)]
fn count_range(data: &mut [i64], min: i64, range: usize) {
    // 64 KiB bounds the counting fast path; the caller guards counter overflow.
    let mut counts = [0u32; 16384];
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
fn count_scratch(data: &mut [i64], scratch: &mut [u8], min: i64, bins: usize) {
    // The entry guard bounds the count range by caller scratch and every
    // frequency by u32::MAX. Byte encoding accepts unaligned scratch safely.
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
        let (out, tail) = rest.split_at_mut(count);
        out.fill((min as u64).wrapping_add(i as u64) as i64);
        rest = tail;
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
fn radix(data: &mut [i64], scratch: &mut [u8]) {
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
        if slice.len() <= scratch.len() / 8 && slice.len() <= u32::MAX as usize {
            buffered_radix(slice, scratch, different);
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
            let digit = |value: i64| ((((value as u64) ^ (1 << 63)) >> shift) & 255) as usize;
            while next[bucket] < ends[bucket] && digit(slice[next[bucket]]) == bucket {
                next[bucket] += 1;
            }
            if ends[bucket] - next[bucket] >= 16 {
                // Reserve source slots before starting independent carried
                // cycles. Refill a finished lane from the unclaimed suffix.
                let start = next[bucket];
                let mut values = [0i64; 16];
                values.copy_from_slice(&slice[start..start + 16]);
                let mut holes: [usize; 16] = core::array::from_fn(|lane| start + lane);
                let digit = |value: i64| ((((value as u64) ^ (1 << 63)) >> shift) & 255) as usize;
                let mut destinations = values.map(digit);
                next[bucket] += 16;
                let mut active = 16;
                while active != 0 {
                    for lane in 0..16 {
                        if holes[lane] == usize::MAX {
                            continue;
                        }
                        let dest = destinations[lane];
                        if dest == bucket {
                            slice[holes[lane]] = values[lane];
                            while next[bucket] < ends[bucket]
                                && digit(slice[next[bucket]]) == bucket
                            {
                                next[bucket] += 1;
                            }
                            if next[bucket] < ends[bucket] {
                                holes[lane] = next[bucket];
                                values[lane] = slice[next[bucket]];
                                next[bucket] += 1;
                                destinations[lane] = digit(values[lane]);
                            } else {
                                holes[lane] = usize::MAX;
                                active -= 1;
                            }
                        } else {
                            let slot = next[dest];
                            values[lane] = core::mem::replace(&mut slice[slot], values[lane]);
                            destinations[lane] = digit(values[lane]);
                            next[dest] += 1;
                        }
                    }
                }
            }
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

#[inline(always)]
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

#[inline(always)]
// The caller bounds the partition by scratch capacity and u32 counter range.
// Histogram offsets use signed-order keys; inactive bytes need no scatter pass.
fn buffered_radix(data: &mut [i64], scratch: &mut [u8], different: u64) {
    let mut counts = [[0u32; 256]; 8];
    for &x in data.iter() {
        let key = (x as u64) ^ (1u64 << 63);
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
                let bucket = ((((x as u64) ^ (1u64 << 63)) >> shift) & 255) as usize;
                let dst = counts[pass][bucket] as usize * 8;
                counts[pass][bucket] += 1;
                scratch[dst..dst + 8].copy_from_slice(&x.to_ne_bytes());
            }
        } else {
            for bytes in scratch.chunks_exact(8) {
                let x = i64::from_ne_bytes(bytes.try_into().unwrap());
                let bucket = ((((x as u64) ^ (1u64 << 63)) >> shift) & 255) as usize;
                let dst = counts[pass][bucket] as usize;
                counts[pass][bucket] += 1;
                data[dst] = x;
            }
        }
        in_scratch = !in_scratch;
    }
    if in_scratch {
        for (x, bytes) in data.iter_mut().zip(scratch.chunks_exact(8)) {
            *x = i64::from_ne_bytes(bytes.try_into().unwrap());
        }
    }
}

#[inline(always)]
fn sampled_nearly_sorted(data: &[i64]) -> bool {
    // Sampling selects a bounded repair attempt; it never establishes sortedness.
    let stride = (data.len() - 1) / 256;
    let mut inversions = 0;
    for sample in 0..256 {
        let i = 1 + sample * stride;
        // Repeated ascending runs can have few adjacent inversions. Reject
        // sampled decreases or ties across runs before paying for repair.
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
#[inline(always)]
fn partial_insertion(data: &mut [i64], budget: usize) -> bool {
    let mut moves = 0;
    for i in 1..data.len() {
        let value = data[i];
        let mut j = i;
        while j > 0 && value < data[j - 1] {
            data[j] = data[j - 1];
            j -= 1;
            moves += 1;
        }
        data[j] = value;
        // Complete each insertion before aborting, preserving every input value.
        // Work is bounded by the budget plus at most one input-length insertion.
        if moves > budget {
            return false;
        }
    }
    true
}

#[inline(never)]
fn place_dense(data: &mut [i64], min: i64) -> bool {
    for i in 0..data.len() {
        loop {
            let v = data[i];
            let at = (v as u64).wrapping_sub(min as u64) as usize;
            if at == i {
                break;
            }
            if data[at] == v {
                return false;
            }
            data.swap(i, at);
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

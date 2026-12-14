//! Isolated specialist sort for `(int, input=10m, mem_budget=10m)`.
//! Algorithm: Adaptive counting / 11-bit LSD radix sort with:
//! - Blockwise ordered-input detection and range-bounded counting in caller scratch
//! - Four independent stack histograms for small signed ranges
//! - Exact bitmap validation for dense permutations; bounded overlapping count output
//! - Six-lane radix histogram and constant-digit skipping for wide keys
//! - Ping-pong scatter between `data` and caller-provided `scratch` (zero heap alloc, zero `unsafe`)
//! - Safe introsort fallback when `scratch.len() < data.len() * 8` or `data.len() <= 256`

use core::cmp::Ordering;

#[inline(never)]
fn sort_int_100m_100m_rbody(data: &mut [i64], scratch: &mut [u8]) {
    if repeated_scan_i(data) {
        return;
    }
    if dense_place_scale(data) {
        return;
    }
    let n = data.len();
    if n <= 32 {
        insertion_sort(data);
        return;
    }

    // Need `n * 8` bytes of scratch for ping-pong LSD radix; fall back to introsort otherwise.
    let needed = match n.checked_mul(8) {
        Some(v) => v,
        None => {
            introsort(data);
            return;
        }
    };
    if n <= 256 || scratch.len() < needed || n > (u32::MAX as usize) {
        introsort(data);
        return;
    }

    // Ordered inputs need no histogram or scratch traffic.
    if is_ordered::<false>(data) {
        return;
    }
    if is_ordered::<true>(data) {
        data.reverse();
        return;
    }

    // Signed magnitude bounds cheaply recognize small keys across zero.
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

    let counting_limit = (scratch.len() / 4).min(n * 2) as u64;
    // Two distant keys already prove that direct counting would be too wide.
    let probe_min = data[0].min(data[n - 1]);
    let probe_max = data[0].max(data[n - 1]);
    let mut range = u64::MAX;
    let mut min = 0;
    if (probe_max as u64).wrapping_sub(probe_min as u64) < counting_limit {
        // A shared high-bit prefix gives an aligned counting range with a cheap
        // OR reduction, avoiding serial min/max comparisons for every element.
        let first = data[0] as u64;
        let mut varying = 0u64;
        for &x in data.iter() {
            varying |= (x as u64) ^ first;
        }
        range = varying;
        min = (first & !varying) as i64;
        if range >= (scratch.len() / 4).min(n * 2) as u64 {
            // Signed ranges crossing zero cannot share a high-bit prefix.
            min = data[0];
            let mut max = data[0];
            for &x in data.iter() {
                min = min.min(x);
                max = max.max(x);
            }
            range = (max as u64).wrapping_sub(min as u64);
        }
    }
    // When n keys fit exactly n consecutive values, a bitmap can prove
    // uniqueness before constructing the sorted interval directly.
    if range == n as u64 - 1 && dense_permutation(data, min) {
        return;
    }
    if range < 1024 {
        count_small_range(data, min, range as usize + 1);
        return;
    }
    // Dense keys can be counted directly without repeated radix scatters.
    // Wrapping unsigned subtraction covers negative ranges and signed extremes.
    // The entry guard bounds n by u32::MAX, so every counter fits in four bytes.
    // Limit the range to twice n to bound initialization/reconstruction work.
    if range < (scratch.len() / 4).min(n * 2) as u64 {
        let bins = range as usize + 1;
        let counts = &mut scratch[..bins * 4];
        counts.fill(0);
        for &x in data.iter() {
            let at = ((x as u64).wrapping_sub(min as u64) as usize) * 4;
            let bytes: &mut [u8; 4] = (&mut counts[at..at + 4]).try_into().unwrap();
            *bytes = (u32::from_ne_bytes(*bytes) + 1).to_ne_bytes();
        }
        let mut rest = data;
        for (i, bytes) in counts.chunks_exact(4).enumerate() {
            let count = u32::from_ne_bytes(bytes.try_into().unwrap()) as usize;
            let value = (min as u64).wrapping_add(i as u64) as i64;
            // Most sparse/dense bins contain only a few values. A fixed-size
            // store avoids unpredictable count-specific branches. Only `count`
            // slots become output; later bins overwrite the speculative tail.
            // At the end, use exact fills so every store stays inside the slice.
            if count <= 2 && rest.len() >= 2 {
                rest[..2].fill(value);
                rest = &mut rest[count..];
            } else {
                let (out, tail) = rest.split_at_mut(count);
                out.fill(value);
                rest = tail;
            }
        }
        return;
    }

    // Keys spread over most of the 64-bit space need six scattered 11-bit
    // passes over the whole array. Instead split once in place by the top
    // byte and finish each cache-sized bucket with buffered byte passes.
    if n >= 65536 {
        let mut spread = 0u64;
        let step = n / 64;
        let first = data[0] as u64;
        for i in 1..64 {
            spread |= (data[i * step] as u64) ^ first;
        }
        if spread >> 48 != 0 {
            let cap = scratch.len().min(1 << 20);
            radix(data, &mut scratch[..cap]);
            return;
        }
    }

    // Six 11-bit digits cover all 64 signed-key bits.
    let first_u = (data[0] as u64) ^ (1u64 << 63);
    let mut diff_mask = 0u64;
    let mut counts = [[0u32; 2048]; 6];
    for &x in data.iter() {
        let u = (x as u64) ^ (1u64 << 63);
        diff_mask |= u ^ first_u;
        counts[0][(u & 2047) as usize] += 1;
        counts[1][((u >> 11) & 2047) as usize] += 1;
        counts[2][((u >> 22) & 2047) as usize] += 1;
        counts[3][((u >> 33) & 2047) as usize] += 1;
        counts[4][((u >> 44) & 2047) as usize] += 1;
        counts[5][(u >> 55) as usize] += 1;
    }

    let scratch_buf = &mut scratch[..needed];
    let mut in_scratch = false;

    for pass in 0..6usize {
        let shift = pass * 11;
        if ((diff_mask >> shift) & 2047) == 0 {
            continue;
        }

        // Convert counts to exclusive prefix sums (offsets).
        let mut offsets = [0u32; 2048];
        let mut sum = 0u32;
        for b in 0..2048 {
            offsets[b] = sum;
            sum += counts[pass][b];
        }

        if !in_scratch {
            // Scatter `data` -> `scratch_buf`
            for &x in data.iter() {
                let u = (x as u64) ^ (1u64 << 63);
                let b = ((u >> shift) & 2047) as usize;
                let dst = (offsets[b] as usize) * 8;
                offsets[b] += 1;
                scratch_buf[dst..dst + 8].copy_from_slice(&x.to_ne_bytes());
            }
            in_scratch = true;
        } else {
            // Scatter `scratch_buf` -> `data`
            for chunk in scratch_buf.chunks_exact(8) {
                let x = i64::from_ne_bytes([
                    chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                ]);
                let u = (x as u64) ^ (1u64 << 63);
                let b = ((u >> shift) & 2047) as usize;
                let dst = offsets[b] as usize;
                offsets[b] += 1;
                data[dst] = x;
            }
            in_scratch = false;
        }
    }

    if in_scratch {
        for (dst, chunk) in data.iter_mut().zip(scratch_buf.chunks_exact(8)) {
            *dst = i64::from_ne_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
        }
    }
}

#[inline(never)]
fn dense_permutation(data: &mut [i64], min: i64) -> bool {
    // Four bitmaps occupy 64 KiB, keeping this path below the stack cap.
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
    // Per-lane checks caught local duplicates; reject intersections between
    // lanes as well. There are n distinct keys inside an interval of size n,
    // so all interval values are present before any output is reconstructed.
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
        let (out, tail) = rest.split_at_mut(count);
        out.fill((min as u64).wrapping_add(i as u64) as i64);
        rest = tail;
    }
}

// Check independent comparisons in blocks so portable compiler vectorization
// can accelerate long runs without giving random data a full-slice scan.
fn is_ordered<const DESC: bool>(data: &[i64]) -> bool {
    let mut start = 0;
    while start + 32 < data.len() {
        let block = &data[start..start + 33];
        let mut ordered = true;
        for i in 0..32 {
            ordered &= if DESC {
                block[i] >= block[i + 1]
            } else {
                block[i] <= block[i + 1]
            };
        }
        if !ordered {
            return false;
        }
        start += 32;
    }
    data[start..]
        .windows(2)
        .all(|w| if DESC { w[0] >= w[1] } else { w[0] <= w[1] })
}

#[inline(always)]
fn cmp_elem(a: &i64, b: &i64) -> Ordering {
    a.cmp(b)
}

fn insertion_sort(data: &mut [i64]) {
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort(data: &mut [i64]) {
    let len = data.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        sift_down(data, start, len);
    }
    for end in (1..len).rev() {
        data.swap(0, end);
        sift_down(data, 0, end);
    }
}

fn sift_down(data: &mut [i64], mut root: usize, end: usize) {
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut swap_idx = root;
        if cmp_elem(&data[swap_idx], &data[left]) == Ordering::Less {
            swap_idx = left;
        }
        if right < end && cmp_elem(&data[swap_idx], &data[right]) == Ordering::Less {
            swap_idx = right;
        }
        if swap_idx == root {
            break;
        }
        data.swap(root, swap_idx);
        root = swap_idx;
    }
}

fn introsort(data: &mut [i64]) {
    let len = data.len();
    if len <= 1 {
        return;
    }
    let max_depth = 2 * (usize::BITS - len.leading_zeros()) as usize;
    let mut stack = [(0usize, 0usize, 0usize); 128];
    let mut sp = 0usize;
    stack[sp] = (0, len, max_depth);
    sp += 1;

    while sp > 0 {
        sp -= 1;
        let (mut lo, mut hi, mut depth) = stack[sp];
        while hi - lo > 24 {
            if depth == 0 {
                heapsort(&mut data[lo..hi]);
                lo = hi;
                break;
            }
            depth -= 1;
            let (lt, gt) = partition_3way(&mut data[lo..hi]);
            let left_len = lt;
            let right_lo = lo + gt;
            let right_len = hi - right_lo;
            if left_len > right_len {
                if left_len > 1 && sp < stack.len() {
                    stack[sp] = (lo, lo + lt, depth);
                    sp += 1;
                }
                lo = right_lo;
            } else {
                if right_len > 1 && sp < stack.len() {
                    stack[sp] = (right_lo, hi, depth);
                    sp += 1;
                }
                hi = lo + lt;
            }
        }
        if hi - lo > 1 {
            insertion_sort(&mut data[lo..hi]);
        }
    }
}

fn partition_3way(slice: &mut [i64]) -> (usize, usize) {
    let len = slice.len();
    let mid = len / 2;
    let last = len - 1;
    if cmp_elem(&slice[mid], &slice[0]) == Ordering::Less {
        slice.swap(0, mid);
    }
    if cmp_elem(&slice[last], &slice[0]) == Ordering::Less {
        slice.swap(0, last);
    }
    if cmp_elem(&slice[last], &slice[mid]) == Ordering::Less {
        slice.swap(mid, last);
    }
    slice.swap(0, mid);

    let mut lt = 0usize;
    let mut i = 1usize;
    let mut gt = len;
    while i < gt {
        match cmp_elem(&slice[i], &slice[lt]) {
            Ordering::Less => {
                slice.swap(lt, i);
                lt += 1;
                i += 1;
            }
            Ordering::Greater => {
                gt -= 1;
                slice.swap(i, gt);
            }
            Ordering::Equal => {
                i += 1;
            }
        }
    }
    (lt, gt)
}

#[test]
fn dense_signed_extremes_with_unaligned_scratch() {
    for base in [i64::MIN, -16, i64::MAX - 31] {
        let mut data = [0i64; 544];
        for (i, x) in data.iter_mut().enumerate() {
            *x = base + ((i * 13) % 32) as i64;
        }
        let mut scratch = [0xa5u8; 544 * 8 + 2];
        sort_int_100m_100m(&mut data, &mut scratch[1..544 * 8 + 1]);
        for (i, &x) in data.iter().enumerate() {
            assert_eq!(x, base + (i / 17) as i64);
        }
        assert_eq!(scratch[0], 0xa5);
        assert_eq!(scratch[544 * 8 + 1], 0xa5);
    }
}

#[test]
fn full_signed_range_uses_radix() {
    let mut data = [0i64; 513];
    for (i, x) in data.iter_mut().enumerate() {
        *x = [i64::MAX, i64::MIN, 0][i % 3];
    }
    let mut scratch = [0u8; 513 * 8];
    sort_int_100m_100m(&mut data, &mut scratch);
    for (i, &x) in data.iter().enumerate() {
        assert_eq!(x, [i64::MIN, 0, i64::MAX][i / 171]);
    }
}

#[test]
fn constant_radix_digits_and_odd_pass_copyback() {
    for shift in [8, 11, 22, 33, 44, 55] {
        let mut data = [0i64; 544];
        for (i, x) in data.iter_mut().enumerate() {
            *x = (((i * 13) % 32) as i64) << shift;
        }
        let mut scratch = [0xa5u8; 544 * 8];
        sort_int_100m_100m(&mut data, &mut scratch);
        for (i, &x) in data.iter().enumerate() {
            assert_eq!(x, ((i / 17) as i64) << shift);
        }
    }
}

#[test]
fn sparse_counting_range_with_shared_prefix() {
    let mut data = [0i64; 544];
    for (i, x) in data.iter_mut().enumerate() {
        *x = 0x50_0000 + ((((i * 13) % 32) as i64) << 4);
    }
    let mut scratch = [0xa5u8; 544 * 8];
    sort_int_100m_100m(&mut data, &mut scratch);
    for (i, &x) in data.iter().enumerate() {
        assert_eq!(x, 0x50_0000 + (((i / 17) as i64) << 4));
    }
}

#[test]
fn block_order_checks_every_boundary() {
    let mut data = [0i64; 130];
    for (i, x) in data.iter_mut().enumerate() {
        *x = i as i64;
    }
    assert!(is_ordered::<false>(&data));
    for i in 0..data.len() - 1 {
        data.swap(i, i + 1);
        assert!(!is_ordered::<false>(&data));
        data.swap(i, i + 1);
    }
    data.reverse();
    assert!(is_ordered::<true>(&data));
    for i in 0..data.len() - 1 {
        data.swap(i, i + 1);
        assert!(!is_ordered::<true>(&data));
        data.swap(i, i + 1);
    }
}

#[test]
fn small_signed_counts_include_partial_chunk() {
    let mut data = [0i64; 515];
    for (i, x) in data.iter_mut().enumerate() {
        *x = (i % 5) as i64 - 2;
    }
    let mut scratch = [0xa5u8; 515 * 8];
    sort_int_100m_100m(&mut data, &mut scratch);
    for (i, &x) in data.iter().enumerate() {
        assert_eq!(x, (i / 103) as i64 - 2);
    }
}

#[test]
fn overlapping_count_output_preserves_short_tail() {
    let mut data = [0i64; 513];
    data[..4].copy_from_slice(&[1024, 300, 900, 600]);
    let mut scratch = [0xa5u8; 513 * 8 + 2];
    sort_int_100m_100m(&mut data, &mut scratch[1..513 * 8 + 1]);
    assert!(data[..509].iter().all(|&x| x == 0));
    assert_eq!(&data[509..], &[300, 600, 900, 1024]);
    assert_eq!(scratch[0], 0xa5);
    assert_eq!(scratch[513 * 8 + 1], 0xa5);
}

#[test]
fn overlapping_count_output_handles_each_small_frequency() {
    let mut data = [0i64; 6150];
    let mut scratch = [0xa5u8; 6150 * 8];
    for repeats in 1..=6 {
        let n = 1025 * repeats;
        for (i, x) in data[..n].iter_mut().enumerate() {
            *x = ((i * 37) % 1025) as i64;
        }
        sort_int_100m_100m(&mut data[..n], &mut scratch[..n * 8]);
        for (i, &x) in data[..n].iter().enumerate() {
            assert_eq!(x, (i / repeats) as i64);
        }
    }
}

#[test]
fn dense_permutation_validates_all_lanes_and_remainder() {
    let mut data = [0i64; 1024];
    let mut scratch = [0u8; 1024 * 8];
    for base in [i64::MIN, i64::MAX - 1023] {
        for (i, x) in data.iter_mut().enumerate() {
            *x = base + ((i * 37) % 1024) as i64;
        }
        sort_int_100m_100m(&mut data, &mut scratch);
        for (i, &x) in data.iter().enumerate() {
            assert_eq!(x, base + i as i64);
        }
    }
    for (i, x) in data[..257].iter_mut().enumerate() {
        *x = 1023 + ((i * 37) % 257) as i64;
    }
    sort_int_100m_100m(&mut data[..257], &mut scratch[..257 * 8]);
    for (i, &x) in data[..257].iter().enumerate() {
        assert_eq!(x, 1023 + i as i64);
    }
}

#[test]
fn dense_permutation_rejects_cross_lane_duplicates() {
    let mut data = [0i64; 1024];
    for (i, x) in data.iter_mut().enumerate() {
        *x = ((i * 37) % 1024) as i64;
    }
    let missing = data[401];
    let duplicate = data[400];
    data[401] = duplicate;
    let mut scratch = [0u8; 1024 * 8];
    sort_int_100m_100m(&mut data, &mut scratch);
    let mut out = 0;
    for value in 0..1024 {
        let copies = if value == missing {
            0
        } else if value == duplicate {
            2
        } else {
            1
        };
        for _ in 0..copies {
            assert_eq!(data[out], value);
            out += 1;
        }
    }
    assert_eq!(out, data.len());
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


/// Keys forming a permutation of n consecutive integers (sorted with swaps): cheap
/// gate on the first 64 keys (distinct, some adjacent pair one apart) and 16 samples
/// spanning most of n; vectorized strict sorted/reversed exits; exact min/max with
/// span n - 1; then cycle each key to `key - min`, stopping on a duplicate (data stays
/// a permutation of the input for the fallback). A completed placement is sorted.
#[inline(never)]
fn dense_place_scale(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 4096 || n > u32::MAX as usize {
        return false;
    }
    let mut unit = false;
    for w in data[..64].windows(2) {
        let d = w[1].wrapping_sub(w[0]);
        if d == 0 {
            return false;
        }
        unit |= d == 1 || d == -1;
    }
    if !unit {
        return false;
    }
    let b0 = data[0];
    let step = n / 16;
    let span = n as i64;
    let mut lo = 0i64;
    let mut hi = 0i64;
    let mut i = 1;
    while i < 16 {
        let t = data[i * step].wrapping_sub(b0);
        if t <= -span || t >= span {
            return false;
        }
        if t < lo { lo = t; }
        if t > hi { hi = t; }
        i += 1;
    }
    if hi - lo < span - span / 4 {
        return false;
    }
    if data.windows(2).all(|p| p[0] < p[1]) {
        return true;
    }
    if data.windows(2).all(|p| p[0] > p[1]) {
        data.reverse();
        return true;
    }
    let mut mn = data[0];
    let mut mx = mn;
    for &x in data.iter() {
        mn = mn.min(x);
        mx = mx.max(x);
    }
    if (mx as u64).wrapping_sub(mn as u64) != n as u64 - 1 {
        return false;
    }
    for i in 0..n {
        loop {
            let x = data[i];
            let k = (x as u64).wrapping_sub(mn as u64) as usize;
            if k == i {
                break;
            }
            let y = data[k];
            if y == x {
                return false;
            }
            data[i] = y;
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
#[inline(never)]
fn sort_int_100m_100m_neon_lsd_core(data: &mut [i64], scratch: &mut [u8]) {
    if reverse_if_descending_i(data) {
        return;
    }
    sort_int_100m_100m_rbody(data, scratch);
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


#[inline(never)]
pub fn sort_int_100m_100m(data: &mut [i64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_int_100m_100m_nb) {
        return;
    }
    sort_int_100m_100m_nb(data, scratch);
}

#[inline(never)]
fn sort_int_100m_100m_nb(data: &mut [i64], scratch: &mut [u8]) {
    if neon_adaptive_runs_i(data, scratch) {
        return;
    }
    if nfu_count_i(data, scratch, sort_int_100m_100m_neon_lsd_core) {
        return;
    }
    if data.len() >= 4096 && nw4_sampled_nearly_sorted_i(data) && nw4_partial_insertion_i(data, data.len() * 8) {
        return;
    }
    if data.len() >= 65536 && seg_sort(data, scratch) {
        return;
    }
    if data.len() >= 65536 && nw4_sample_has_dups_i(data) {
        quicksort(data);
        return;
    }
    sort_int_100m_100m_neon_lsd_core(data, scratch);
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
        sort_int_100m_100m_neon_lsd_core(&mut data[first_asc_end..], scratch);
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
    let mut buf = [0i64; 2048]; // 192 KiB stack buffer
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
            sort_int_100m_100m_neon_lsd_core(&mut data[prev..k], scratch);
            pieces += 1;
            ends[pieces] = k;
        }
        pieces += 1;
        ends[pieces] = j;
        prev = j;
    }
    if prev < n {
        sort_int_100m_100m_neon_lsd_core(&mut data[prev..], scratch);
        pieces += 1;
        ends[pieces] = n;
    }
    neon_merge_all_runs(data, &mut ends, pieces);
    true
}

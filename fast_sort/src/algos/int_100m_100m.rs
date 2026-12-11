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
pub fn sort_int_100m_100m(data: &mut [i64], scratch: &mut [u8]) {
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

    // Compute varying bit mask in one vectorized scan.
    let first_u = (data[0] as u64) ^ (1u64 << 63);
    let mut diff_mask = 0u64;
    for &x in data.iter() {
        diff_mask |= ((x as u64) ^ (1u64 << 63)) ^ first_u;
    }
    if diff_mask == 0 {
        return;
    }

    // Fast 64-way (6-bit) L1-dTLB-friendly out-of-place MSD scatter into caller scratch,
    // followed by 1-pass L2-resident 8-bit buffered MSD on each <= 24576 bucket!
    msd_scratch_64way(data, &mut scratch[..needed], diff_mask);
}

#[inline(never)]
fn msd_scratch_64way(all: &mut [i64], scratch: &mut [u8], root_diff: u64) {
    let mut stack = [(0usize, 0usize, 0u64); 1024];
    stack[0] = (0, all.len(), root_diff);
    let mut sp = 1usize;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff) = stack[sp];
        let data = &mut all[lo..hi];
        let n = data.len();
        if n <= 32 {
            insertion_sort(data);
            continue;
        }
        if diff == 0 {
            let first = (data[0] as u64) ^ (1u64 << 63);
            for &x in data.iter() {
                diff |= ((x as u64) ^ (1u64 << 63)) ^ first;
            }
            if diff == 0 {
                continue;
            }
        }
        if n <= 24576 {
            msd_stack_buffered(data, diff);
            continue;
        }
        let highest = 63 - diff.leading_zeros();
        let shift = highest.saturating_sub(5);
        let next_diff = diff & !((0x3fu64) << shift);

        let mut c0 = [0usize; 64];
        let mut c1 = [0usize; 64];
        let mut c2 = [0usize; 64];
        let mut c3 = [0usize; 64];
        let chunks = data.chunks_exact(4);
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
        let mut offsets = [0usize; 64];
        let mut ends = [0usize; 64];
        let mut sum = 0usize;
        let mut non_empty = 0usize;
        for b in 0..64 {
            let cnt = c0[b] + c1[b] + c2[b] + c3[b];
            offsets[b] = sum;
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
        let sc = &mut scratch[..n * 8];
        for &x in data.iter() {
            let b = ((((x as u64) ^ (1u64 << 63)) >> shift) & 0x3f) as usize;
            let dst = offsets[b] * 8;
            offsets[b] += 1;
            sc[dst..dst + 8].copy_from_slice(&x.to_ne_bytes());
        }
        for (dst, chunk) in data.iter_mut().zip(sc.chunks_exact(8)) {
            *dst = i64::from_ne_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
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
                    insertion_sort(&mut data[start..end]);
                } else if len <= 24576 {
                    msd_stack_buffered(&mut data[start..end], next_diff);
                } else if sp < stack.len() {
                    stack[sp] = (lo + start, lo + end, 0);
                    sp += 1;
                } else {
                    introsort(&mut data[start..end]);
                }
            }
            start = end;
        }
    }
}

#[inline(never)]
fn msd_stack_buffered(all: &mut [i64], root_diff: u64) {
    let mut buf = [0i64; 24576];
    let mut stack = [(0usize, 0usize, 0u64); 512];
    stack[0] = (0, all.len(), root_diff);
    let mut sp = 1usize;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff) = stack[sp];
        let slice = &mut all[lo..hi];
        let n = slice.len();
        if n <= 32 {
            insertion_sort(slice);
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
                    insertion_sort(&mut slice[start..end]);
                } else if sp < stack.len() {
                    stack[sp] = (lo + start, lo + end, next_diff);
                    sp += 1;
                } else {
                    introsort(&mut slice[start..end]);
                }
            }
            start = end;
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
        sort_int_10m_10m(&mut data, &mut scratch[1..544 * 8 + 1]);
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
    sort_int_10m_10m(&mut data, &mut scratch);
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
        sort_int_10m_10m(&mut data, &mut scratch);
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
    sort_int_10m_10m(&mut data, &mut scratch);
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
    sort_int_10m_10m(&mut data, &mut scratch);
    for (i, &x) in data.iter().enumerate() {
        assert_eq!(x, (i / 103) as i64 - 2);
    }
}

#[test]
fn overlapping_count_output_preserves_short_tail() {
    let mut data = [0i64; 513];
    data[..4].copy_from_slice(&[1024, 300, 900, 600]);
    let mut scratch = [0xa5u8; 513 * 8 + 2];
    sort_int_10m_10m(&mut data, &mut scratch[1..513 * 8 + 1]);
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
        sort_int_10m_10m(&mut data[..n], &mut scratch[..n * 8]);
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
        sort_int_10m_10m(&mut data, &mut scratch);
        for (i, &x) in data.iter().enumerate() {
            assert_eq!(x, base + i as i64);
        }
    }
    for (i, x) in data[..257].iter_mut().enumerate() {
        *x = 1023 + ((i * 37) % 257) as i64;
    }
    sort_int_10m_10m(&mut data[..257], &mut scratch[..257 * 8]);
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
    sort_int_10m_10m(&mut data, &mut scratch);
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

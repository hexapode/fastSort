//! Isolated specialist sort for `(int, input=1g, mem_budget=1g)`.
//! Algorithm: Adaptive counting / 11-bit LSD radix sort with:
//! - Blockwise ordered-input detection and range-bounded counting in caller scratch
//! - Four independent stack histograms for small signed ranges
//! - Exact bitmap validation for dense permutations; bounded overlapping count output
//! - Six-lane radix histogram and constant-digit skipping for wide keys
//! - Ping-pong scatter between `data` and caller-provided `scratch` (zero heap alloc, zero `unsafe`)
//! - Safe introsort fallback when `scratch.len() < data.len() * 8` or `data.len() <= 256`

use core::cmp::Ordering;

#[inline(never)]
fn sort_int_1g_1g_nbody(data: &mut [i64], scratch: &mut [u8]) {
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

    // Duplicate-heavy keys (zipf, few distinct values) re-scatter equal keys in every
    // pass; a quicksort with equal-key partitioning finishes them in a few levels.
    if n >= 65536 && sample_has_dups(data) {
        quicksort(data);
        return;
    }
    if n >= (1 << 22) {
        let (mut lo, mut hi) = (data[0], data[0]);
        for &x in data.iter() {
            lo = lo.min(x);
            hi = hi.max(x);
        }
        oop_msd(data, scratch, lo, hi);
        return;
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
        sort_int_1g_1g(&mut data, &mut scratch[1..544 * 8 + 1]);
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
    sort_int_1g_1g(&mut data, &mut scratch);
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
        sort_int_1g_1g(&mut data, &mut scratch);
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
    sort_int_1g_1g(&mut data, &mut scratch);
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
    sort_int_1g_1g(&mut data, &mut scratch);
    for (i, &x) in data.iter().enumerate() {
        assert_eq!(x, (i / 103) as i64 - 2);
    }
}

#[test]
fn overlapping_count_output_preserves_short_tail() {
    let mut data = [0i64; 513];
    data[..4].copy_from_slice(&[1024, 300, 900, 600]);
    let mut scratch = [0xa5u8; 513 * 8 + 2];
    sort_int_1g_1g(&mut data, &mut scratch[1..513 * 8 + 1]);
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
        sort_int_1g_1g(&mut data[..n], &mut scratch[..n * 8]);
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
        sort_int_1g_1g(&mut data, &mut scratch);
        for (i, &x) in data.iter().enumerate() {
            assert_eq!(x, base + i as i64);
        }
    }
    for (i, x) in data[..257].iter_mut().enumerate() {
        *x = 1023 + ((i * 37) % 257) as i64;
    }
    sort_int_1g_1g(&mut data[..257], &mut scratch[..257 * 8]);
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
    sort_int_1g_1g(&mut data, &mut scratch);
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

#[inline(never)]
#[inline(never)]
fn sort_int_1g_1g_neon_core(data: &mut [i64], scratch: &mut [u8]) {
    if neon_reverse_if_descending_i(data) || neon_repeated_scan_i(data) {
        return;
    }
    sort_int_1g_1g_nbody(data, scratch);
}

#[inline(never)]
fn neon_reverse_if_descending_i(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 65536 || data[0] < data[1] || data[n - 2] < data[n - 1] || data[0] < data[n - 1] {
        return false;
    }
    let (mut i, mut j) = (0usize, n - 1);
    while i < j {
        if data[i] < data[i + 1] || data[j - 1] < data[j] {
            let (mut p, mut q) = (0usize, n - 1);
            while p < i {
                data.swap(p, q);
                p += 1;
                q -= 1;
            }
            return false;
        }
        data.swap(i, j);
        i += 1;
        j -= 1;
    }
    true
}

#[inline(never)]
fn neon_repeated_scan_i(data: &mut [i64]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let first = data[0];
    let mut len = 0usize;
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
    let runs = (n + len - 1) / len;
    if runs < 2 {
        return false;
    }
    let last = n - (runs - 1) * len;
    if last > len {
        return false;
    }
    let (head, rest) = data.split_at(len);
    for c in rest.chunks(len) {
        if c.iter().zip(head.iter()).any(|(a, b)| a != b) {
            return false;
        }
    }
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

/// Out-of-place MSD radix through caller scratch: one global 8..12-bit scatter
/// of `x - min` into scratch, then a cache-resident 8-bit scatter of each bucket
/// back into place, then tiny leaves.
#[inline(never)]
fn oop_msd(data: &mut [i64], scratch: &mut [u8], min: i64, max: i64) {
    let n = data.len();
    // Wider first digits keep second-level buckets cache-resident as n grows.
    let b1: u32 = (usize::BITS - 1 - n.leading_zeros()).saturating_sub(13).clamp(8, 12);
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
                insertion_sort(dst);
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
                insertion_sort(sub);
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
        insertion_sort(v);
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
            insertion_sort(s);
        } else {
            oop_leaf(s, rest, buf);
        }
    }
}



#[inline(never)]
pub fn sort_int_1g_1g(data: &mut [i64], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_int_1g_1g) {
        return;
    }
    if neon_adaptive_runs_i(data, scratch) {
        return;
    }
    if nfu_count_i(data, scratch, sort_int_1g_1g_neon_core) {
        return;
    }
    sort_int_1g_1g_neon_core(data, scratch);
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
        sort_int_1g_1g_neon_core(&mut data[first_asc_end..], scratch);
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
    let max_exc = n / 16;

    for (fux_pos, &k) in data.iter().enumerate() {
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
                if exc_cnt > max_exc || (fux_pos >= 65536 && exc_cnt * 16 > fux_pos) {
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

//! Isolated specialist sort for `(int, input=1m, mem_budget=1m)`.
//! Algorithm: Adaptive 8-bit LSD Radix Sort with:
//! - Fused single-pass sorted/reversed pre-check + 8-lane histogram + constant-byte skip mask
//! - Ping-pong scatter between `data` and caller-provided `scratch` (zero heap alloc, zero `unsafe`)
//! - Safe introsort fallback when `scratch.len() < data.len() * 8` or `data.len() <= 256`

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_int_1m_1m(data: &mut [i64], scratch: &mut [u8]) {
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

    // Fused pass: detect already-sorted / reverse-sorted AND compute all 8 byte histograms
    // + `diff_mask` to skip any byte lane that is constant across the entire slice.
    let mut is_asc = true;
    let mut is_desc = true;
    let mut prev = data[0];
    let first_u = (prev as u64) ^ (1u64 << 63);
    let mut diff_mask = 0u64;
    let mut counts = [[0u32; 256]; 8];

    counts[0][(first_u & 0xff) as usize] += 1;
    counts[1][((first_u >> 8) & 0xff) as usize] += 1;
    counts[2][((first_u >> 16) & 0xff) as usize] += 1;
    counts[3][((first_u >> 24) & 0xff) as usize] += 1;
    counts[4][((first_u >> 32) & 0xff) as usize] += 1;
    counts[5][((first_u >> 40) & 0xff) as usize] += 1;
    counts[6][((first_u >> 48) & 0xff) as usize] += 1;
    counts[7][((first_u >> 56) & 0xff) as usize] += 1;

    for &x in &data[1..] {
        if x < prev {
            is_asc = false;
        } else if x > prev {
            is_desc = false;
        }
        prev = x;

        let u = (x as u64) ^ (1u64 << 63);
        diff_mask |= u ^ first_u;

        counts[0][(u & 0xff) as usize] += 1;
        counts[1][((u >> 8) & 0xff) as usize] += 1;
        counts[2][((u >> 16) & 0xff) as usize] += 1;
        counts[3][((u >> 24) & 0xff) as usize] += 1;
        counts[4][((u >> 32) & 0xff) as usize] += 1;
        counts[5][((u >> 40) & 0xff) as usize] += 1;
        counts[6][((u >> 48) & 0xff) as usize] += 1;
        counts[7][((u >> 56) & 0xff) as usize] += 1;
    }

    if is_asc {
        return;
    }
    if is_desc {
        data.reverse();
        return;
    }

    let scratch_buf = &mut scratch[..needed];
    let mut in_scratch = false;

    for pass in 0..8usize {
        let shift = pass * 8;
        if ((diff_mask >> shift) & 0xff) == 0 {
            continue;
        }

        // Convert counts to exclusive prefix sums (offsets).
        let mut offsets = [0u32; 256];
        let mut sum = 0u32;
        for b in 0..256 {
            offsets[b] = sum;
            sum += counts[pass][b];
        }

        if !in_scratch {
            // Scatter `data` -> `scratch_buf`
            for &x in data.iter() {
                let u = (x as u64) ^ (1u64 << 63);
                let b = ((u >> shift) & 0xff) as usize;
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
                let b = ((u >> shift) & 0xff) as usize;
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
    if cmp_elem(&slice[mid], &slice[0]) == Ordering::Less { slice.swap(0, mid); }
    if cmp_elem(&slice[last], &slice[0]) == Ordering::Less { slice.swap(0, last); }
    if cmp_elem(&slice[last], &slice[mid]) == Ordering::Less { slice.swap(mid, last); }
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

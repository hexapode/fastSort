//! Isolated specialist sort for `(float, input=1m, mem_budget=1m)`.
//! Algorithm: Adaptive 8-bit LSD Radix Sort over IEEE-754 `total_cmp` bit bijection:
//! - Maps `f64` -> `u64` preserving exact `f64::total_cmp` order (-NaN < -inf < ... < -0.0 < +0.0 < ... < +inf < +NaN)
//! - Fused single-pass sorted/reversed pre-check + 8-lane histogram + constant-byte skip mask
//! - Zero heap alloc, zero `unsafe`, `#![no_std]`

use core::cmp::Ordering;

#[inline(always)]
fn float_to_sortable_u64(x: f64) -> u64 {
    let bits = x.to_bits();
    let mask = ((bits as i64) >> 63) as u64 | (1u64 << 63);
    bits ^ mask
}

#[inline(never)]
pub fn sort_float_1m_1m(data: &mut [f64], scratch: &mut [u8]) {
    let n = data.len();
    if n <= 32 {
        insertion_sort(data);
        return;
    }

    let needed = match n.checked_mul(8) {
        Some(v) => v,
        None => {
            pdqsort(data);
            return;
        }
    };
    if n <= 256 || scratch.len() < needed || n > (u32::MAX as usize) {
        pdqsort(data);
        return;
    }

    let mut is_asc = true;
    let mut is_desc = true;
    let mut prev_u = float_to_sortable_u64(data[0]);
    let first_u = prev_u;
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
        let u = float_to_sortable_u64(x);
        if u < prev_u {
            is_asc = false;
        } else if u > prev_u {
            is_desc = false;
        }
        prev_u = u;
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

        let mut offsets = [0u32; 256];
        let mut sum = 0u32;
        for b in 0..256 {
            offsets[b] = sum;
            sum += counts[pass][b];
        }

        if !in_scratch {
            for &x in data.iter() {
                let u = float_to_sortable_u64(x);
                let b = ((u >> shift) & 0xff) as usize;
                let dst = (offsets[b] as usize) * 8;
                offsets[b] += 1;
                scratch_buf[dst..dst + 8].copy_from_slice(&x.to_ne_bytes());
            }
            in_scratch = true;
        } else {
            for chunk in scratch_buf.chunks_exact(8) {
                let x = f64::from_ne_bytes([
                    chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                ]);
                let u = float_to_sortable_u64(x);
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
            *dst = f64::from_ne_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
        }
    }
}

#[inline(always)]
fn is_less(a: &f64, b: &f64) -> bool {
    a.total_cmp(b) == Ordering::Less
}

fn insertion_sort(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && is_less(&x, &v[j - 1]) {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

fn heapsort(v: &mut [f64]) {
    let len = v.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        sift_down(v, start, len);
    }
    for end in (1..len).rev() {
        v.swap(0, end);
        sift_down(v, 0, end);
    }
}

fn sift_down(v: &mut [f64], mut root: usize, end: usize) {
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut child = left;
        if right < end && is_less(&v[left], &v[right]) {
            child = right;
        }
        if !is_less(&v[root], &v[child]) {
            break;
        }
        v.swap(root, child);
        root = child;
    }
}

fn pdqsort(v: &mut [f64]) {
    let len = v.len();
    if len <= 24 {
        insertion_sort(v);
        return;
    }
    let limit = (usize::BITS - len.leading_zeros()) as usize;
    let mut stack = [(0usize, 0usize, 0usize, false); 128];
    let mut sp = 0usize;
    stack[sp] = (0, len, limit, false);
    sp += 1;

    while sp > 0 {
        sp -= 1;
        let (mut lo, mut hi, mut bad_allowed, mut has_pred) = stack[sp];
        loop {
            let slice = &mut v[lo..hi];
            let slen = slice.len();
            if slen <= 24 {
                insertion_sort(slice);
                break;
            }
            if bad_allowed == 0 {
                heapsort(slice);
                break;
            }
            let mid = slen / 2;
            let last = slen - 1;
            if is_less(&slice[mid], &slice[0]) { slice.swap(0, mid); }
            if is_less(&slice[last], &slice[0]) { slice.swap(0, last); }
            if is_less(&slice[last], &slice[mid]) { slice.swap(mid, last); }
            slice.swap(0, mid);

            if has_pred && !is_less(&v[lo - 1], &v[lo]) {
                let p = partition_equal(&mut v[lo..hi]);
                lo += p;
                has_pred = true;
                continue;
            }

            let (pivot_idx, already_partitioned) = partition_hoare(&mut v[lo..hi]);
            if already_partitioned && partial_insertion_sort(&mut v[lo..lo + pivot_idx])
                && partial_insertion_sort(&mut v[lo + pivot_idx + 1..hi])
            {
                break;
            }

            let left_len = pivot_idx;
            let right_lo = lo + pivot_idx + 1;
            let right_len = hi - right_lo;
            if left_len < slen / 8 || right_len < slen / 8 {
                bad_allowed = bad_allowed.saturating_sub(1);
                if left_len >= 24 {
                    v.swap(lo, lo + left_len / 4);
                    v.swap(lo + pivot_idx - 1, lo + pivot_idx - left_len / 4);
                }
                if right_len >= 24 {
                    v.swap(right_lo, right_lo + right_len / 4);
                    v.swap(hi - 1, hi - 1 - right_len / 4);
                }
            }

            if left_len > right_len {
                if left_len > 1 && sp < stack.len() {
                    stack[sp] = (lo, lo + pivot_idx, bad_allowed, has_pred);
                    sp += 1;
                }
                lo = right_lo;
                has_pred = true;
            } else {
                if right_len > 1 && sp < stack.len() {
                    stack[sp] = (right_lo, hi, bad_allowed, true);
                    sp += 1;
                }
                hi = lo + pivot_idx;
            }
        }
    }
}

fn partition_equal(v: &mut [f64]) -> usize {
    let pivot = v[0];
    let mut l = 1usize;
    let mut r = v.len();
    loop {
        while l < r && !is_less(&pivot, &v[l]) { l += 1; }
        while l < r && is_less(&pivot, &v[r - 1]) { r -= 1; }
        if l >= r { break; }
        r -= 1;
        v.swap(l, r);
        l += 1;
    }
    l
}

fn partition_hoare(v: &mut [f64]) -> (usize, bool) {
    let pivot = v[0];
    let mut l = 1usize;
    let mut r = v.len();
    while l < r && is_less(&v[l], &pivot) { l += 1; }
    while l < r && !is_less(&v[r - 1], &pivot) { r -= 1; }
    let already_partitioned = l >= r;
    while l < r {
        r -= 1;
        v.swap(l, r);
        l += 1;
        while l < r && is_less(&v[l], &pivot) { l += 1; }
        while l < r && !is_less(&v[r - 1], &pivot) { r -= 1; }
    }
    let pivot_pos = l - 1;
    v.swap(0, pivot_pos);
    (pivot_pos, already_partitioned)
}

fn partial_insertion_sort(v: &mut [f64]) -> bool {
    const MAX_STEPS: usize = 8;
    let mut steps = 0usize;
    for i in 1..v.len() {
        if is_less(&v[i], &v[i - 1]) {
            let x = v[i];
            let mut j = i;
            while j > 0 && is_less(&x, &v[j - 1]) {
                v[j] = v[j - 1];
                j -= 1;
                steps += 1;
                if steps > MAX_STEPS {
                    v[j] = x;
                    return false;
                }
            }
            v[j] = x;
        }
    }
    true
}

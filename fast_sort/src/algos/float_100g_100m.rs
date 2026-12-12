//! Isolated specialist sort for `(float, input=100g, mem_budget=100m)`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_float_100g_100m(data: &mut [f64], _scratch: &mut [u8])
{
    if arith_place_scale(data) {
        return;
    }
    introsort(data);
}

#[inline(always)]
fn cmp_elem(a: &f64, b: &f64) -> Ordering {
    a.total_cmp(b)
}

fn insertion_sort(data: &mut [f64])
{
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort(data: &mut [f64])
{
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

fn sift_down(data: &mut [f64], mut root: usize, end: usize)
{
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

fn introsort(data: &mut [f64])
{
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

fn partition_3way(slice: &mut [f64]) -> (usize, usize)
{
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

/// Keys forming a permutation of evenly spaced values map to distinct integer slots.
/// Gate: the smallest gap among the first 64 keys (all distinct) as the step, sampled
/// keys at integer multiples of it spanning most of the slots. One pass then takes the
/// exact min/max and notes strict order (already sorted: done; strictly descending:
/// reverse); the span must be n - 1 steps. Finally cycle each key into its slot,
/// stopping on a duplicate (data stays a permutation of the input for the fallback).
/// Every position ends holding the key of its own slot and the slot map is monotone,
/// so a completed placement is sorted.
#[inline(never)]
fn arith_place_scale(data: &mut [f64]) -> bool {
    const M: f64 = 4503599627370496.0;
    const M15: f64 = 6755399441055744.0;
    let n = data.len();
    if n < 4096 || n > u32::MAX as usize {
        return false;
    }
    let mut c = f64::INFINITY;
    for w in data[..64].windows(2) {
        let d = w[1] - w[0];
        if !(d != 0.0) {
            return false;
        }
        if d > 0.0 && d < c {
            c = d;
        }
        if d < 0.0 && -d < c {
            c = -d;
        }
    }
    if !(c < f64::INFINITY) {
        return false;
    }
    let inv = 1.0 / c;
    let b0 = data[0];
    let step = n / 16;
    let mut lo = 0.0f64;
    let mut hi = 0.0f64;
    let mut i = 1;
    while i < 16 {
        let t = (data[i * step] - b0) * inv;
        let d = t - ((t + M) - M);
        if !(d < 1e-3 && d > -1e-3) {
            return false;
        }
        if t < lo { lo = t; }
        if t > hi { hi = t; }
        i += 1;
    }
    if !(hi - lo > (n - n / 4) as f64) {
        return false;
    }
    if data.windows(2).all(|p| p[0] < p[1]) {
        return true;
    }
    if data.windows(2).all(|p| p[0] > p[1]) {
        data.reverse();
        return true;
    }
    let mut mn0 = data[0];
    let mut mx0 = mn0;
    let mut mn1 = mn0;
    let mut mx1 = mn0;
    let mut it = data.chunks_exact(2);
    for p in &mut it {
        let a = p[0];
        let b = p[1];
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
        if b < mn1 { mn1 = b; }
        if b > mx1 { mx1 = b; }
    }
    for &a in it.remainder() {
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
    }
    let mn = if mn1 < mn0 { mn1 } else { mn0 };
    let mx = if mx1 > mx0 { mx1 } else { mx0 };
    if !(mx > mn) {
        return false;
    }
    let r = (mx - mn) * inv;
    if !(r > (n - 1) as f64 - 0.5 && r < (n - 1) as f64 + 0.5) {
        return false;
    }
    let off = M15 - mn * inv;
    let base = M15.to_bits();
    let lim = n as u64;
    for i in 0..n {
        loop {
            let x = data[i];
            let k = (x * inv + off).to_bits().wrapping_sub(base);
            if k as usize == i {
                break;
            }
            if k >= lim {
                return false;
            }
            let y = data[k as usize];
            if (y * inv + off).to_bits().wrapping_sub(base) == k {
                return false;
            }
            data[i] = y;
            data[k as usize] = x;
        }
    }
    true
}

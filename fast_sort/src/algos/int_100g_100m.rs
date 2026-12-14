//! Isolated specialist sort for `(int, input=100g, mem_budget=100m)`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_int_100g_100m(data: &mut [i64], _scratch: &mut [u8])
{
    if dense_place_scale(data) {
        return;
    }
    introsort(data);
}

#[inline(always)]
fn cmp_elem(a: &i64, b: &i64) -> Ordering {
    a.cmp(b)
}

fn insertion_sort(data: &mut [i64])
{
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort(data: &mut [i64])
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

fn sift_down(data: &mut [i64], mut root: usize, end: usize)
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

fn introsort(data: &mut [i64])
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

fn partition_3way(slice: &mut [i64]) -> (usize, usize)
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

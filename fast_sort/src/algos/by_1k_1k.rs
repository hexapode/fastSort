//! Isolated specialist sort for `(by, input=1k, mem_budget=1k)`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_by_1k_1k<T, F>(data: &mut [T], _scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    if data.len() <= 32 {
        insertion_sort(data, compare);
    } else {
        introsort(data, compare);
    }
}

fn insertion_sort<T, F>(data: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && compare(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort<T, F>(data: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = data.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        sift_down(data, start, len, compare);
    }
    for end in (1..len).rev() {
        data.swap(0, end);
        sift_down(data, 0, end, compare);
    }
}

fn sift_down<T, F>(data: &mut [T], mut root: usize, end: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut swap_idx = root;
        if compare(&data[swap_idx], &data[left]) == Ordering::Less {
            swap_idx = left;
        }
        if right < end && compare(&data[swap_idx], &data[right]) == Ordering::Less {
            swap_idx = right;
        }
        if swap_idx == root {
            break;
        }
        data.swap(root, swap_idx);
        root = swap_idx;
    }
}

fn introsort<T, F>(data: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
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
                heapsort(&mut data[lo..hi], compare);
                lo = hi;
                break;
            }
            depth -= 1;
            let (lt, gt) = partition_3way(&mut data[lo..hi], compare);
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
            insertion_sort(&mut data[lo..hi], compare);
        }
    }
}

fn partition_3way<T, F>(slice: &mut [T], compare: &mut F) -> (usize, usize)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = slice.len();
    let mid = len / 2;
    let last = len - 1;
    if compare(&slice[mid], &slice[0]) == Ordering::Less { slice.swap(0, mid); }
    if compare(&slice[last], &slice[0]) == Ordering::Less { slice.swap(0, last); }
    if compare(&slice[last], &slice[mid]) == Ordering::Less { slice.swap(mid, last); }
    slice.swap(0, mid);

    let mut lt = 0usize;
    let mut i = 1usize;
    let mut gt = len;
    while i < gt {
        match compare(&slice[i], &slice[lt]) {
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

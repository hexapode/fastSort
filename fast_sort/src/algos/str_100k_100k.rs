//! Isolated specialist sort for `(str, input=100k, mem_budget=100k)`.
//! Stable MSD radix sorting of scratch-backed u32 indices, followed by one
//! permutation of the references. Shared prefixes are skipped in word-sized
//! chunks. Zero heap allocations; bounded stack and an introsort fallback.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_str_100k_100k(data: &mut [&str], scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n > u32::MAX as usize || scratch.len() / 8 < n {
        introsort(data);
        return;
    }
    // Two compact index buffers require eight scratch bytes per reference.
    // Keeping the references untouched until the final permutation makes a
    // whole-input fallback safe even after some index buckets are sorted.
    let (indices, remaining) = scratch.split_at_mut(n * 4);
    let temporary = &mut remaining[..n * 4];
    for i in 0..n {
        set_index(indices, i, i);
    }
    let mut stack = [(0usize, 0usize, 0usize); 1024];
    stack[0] = (0, n, 0);
    let mut sp = 1;
    while sp != 0 {
        sp -= 1;
        let (lo, hi, mut depth) = stack[sp];
        if hi - lo <= 24 {
            for i in lo + 1..hi {
                let value = get_index(indices, i);
                let mut j = i;
                while j > lo
                    && data[value].as_bytes()[depth..]
                        < data[get_index(indices, j - 1)].as_bytes()[depth..]
                {
                    set_index(indices, j, get_index(indices, j - 1));
                    j -= 1;
                }
                set_index(indices, j, value);
            }
            continue;
        }
        // Shrink the first string's common prefix against the entire bucket.
        // Every string reaches `depth`, because end-of-string buckets stop.
        let first = data[get_index(indices, lo)].as_bytes();
        let mut common = first.len();
        for i in lo + 1..hi {
            let bytes = data[get_index(indices, i)].as_bytes();
            common = common.min(bytes.len());
            let mut p = depth;
            while p + 8 <= common && first[p..p + 8] == bytes[p..p + 8] {
                p += 8;
            }
            while p < common && first[p] == bytes[p] {
                p += 1;
            }
            common = p;
            if common == depth {
                break;
            }
        }
        depth = common;
        let mut counts = [0usize; 257];
        let mut min_bucket = 256;
        let mut max_bucket = 0;
        for i in lo..hi {
            let bucket = digit(data[get_index(indices, i)], depth);
            counts[bucket] += 1;
            min_bucket = min_bucket.min(bucket);
            max_bucket = max_bucket.max(bucket);
        }
        if max_bucket == 0 {
            continue;
        }
        let mut ends = [0usize; 257];
        let mut position = lo;
        for bucket in min_bucket..=max_bucket {
            ends[bucket] = position;
            position += counts[bucket];
        }
        for i in lo..hi {
            let value = get_index(indices, i);
            let bucket = digit(data[value], depth);
            set_index(temporary, ends[bucket], value);
            ends[bucket] += 1;
        }
        indices[lo * 4..hi * 4].copy_from_slice(&temporary[lo * 4..hi * 4]);
        for bucket in min_bucket.max(1)..=max_bucket {
            if counts[bucket] > 1 {
                if sp == stack.len() {
                    introsort(data);
                    return;
                }
                stack[sp] = (ends[bucket] - counts[bucket], ends[bucket], depth + 1);
                sp += 1;
            }
        }
    }
    // Each sorted position names its original source. Walk permutation cycles
    // with swaps and mark visited indices in the scratch buffer.
    for i in 0..n {
        let mut current = i;
        let mut next = get_index(indices, current);
        while next != i {
            data.swap(current, next);
            set_index(indices, current, current);
            current = next;
            next = get_index(indices, current);
        }
        set_index(indices, current, current);
    }
}

#[inline(always)]
fn digit(value: &str, depth: usize) -> usize {
    // Zero is the terminator; an embedded NUL occupies its own bucket (one).
    value
        .as_bytes()
        .get(depth)
        .map_or(0, |byte| *byte as usize + 1)
}

#[inline(always)]
fn get_index(indices: &[u8], i: usize) -> usize {
    u32::from_ne_bytes(indices[i * 4..i * 4 + 4].try_into().unwrap()) as usize
}

#[inline(always)]
fn set_index(indices: &mut [u8], i: usize, value: usize) {
    indices[i * 4..i * 4 + 4].copy_from_slice(&(value as u32).to_ne_bytes());
}

#[inline(always)]
fn cmp_elem<'a>(a: &&'a str, b: &&'a str) -> Ordering {
    a.cmp(b)
}

fn insertion_sort<'a>(data: &mut [&'a str]) {
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort<'a>(data: &mut [&'a str]) {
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

fn sift_down<'a>(data: &mut [&'a str], mut root: usize, end: usize) {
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

fn introsort<'a>(data: &mut [&'a str]) {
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

fn partition_3way<'a>(slice: &mut [&'a str]) -> (usize, usize) {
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

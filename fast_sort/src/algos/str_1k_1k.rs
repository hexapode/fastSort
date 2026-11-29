//! Isolated specialist sort for `(str, input=1k, mem_budget=1k)`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_str_1k_1k<'a>(data: &mut [&'a str], _scratch: &mut [u8])
{
    if data.len() == 16 {
        prefix_insertion(data.try_into().unwrap());
    } else if data.len() <= 32 {
        insertion_sort(data);
    } else {
        introsort(data);
    }
}

#[inline(always)]
fn prefix_insertion(data: &mut [&str; 16]) {
    // Equal padded prefixes always fall back to full lexicographic comparison.
    let mut keys: [u64; 16] = core::array::from_fn(|i| {
        let bytes = data[i].as_bytes();
        if bytes.len() >= 8 {
            u64::from_be_bytes(bytes[..8].try_into().unwrap())
        } else {
            let mut prefix = [0u8; 8];
            prefix[..bytes.len()].copy_from_slice(bytes);
            u64::from_be_bytes(prefix)
        }
    });
    // Fixed insertion positions let the compiler remove loop/index overhead.
    insert_at::<1>(data, &mut keys);
    insert_at::<2>(data, &mut keys);
    insert_at::<3>(data, &mut keys);
    insert_at::<4>(data, &mut keys);
    insert_at::<5>(data, &mut keys);
    insert_at::<6>(data, &mut keys);
    insert_at::<7>(data, &mut keys);
    insert_at::<8>(data, &mut keys);
    insert_at::<9>(data, &mut keys);
    insert_at::<10>(data, &mut keys);
    insert_at::<11>(data, &mut keys);
    insert_at::<12>(data, &mut keys);
    insert_at::<13>(data, &mut keys);
    insert_at::<14>(data, &mut keys);
    insert_at::<15>(data, &mut keys);

}

#[inline(always)]
fn cmp_elem<'a>(a: &&'a str, b: &&'a str) -> Ordering {
    a.cmp(b)
}

fn insertion_sort<'a>(data: &mut [&'a str])
{
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort<'a>(data: &mut [&'a str])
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

fn sift_down<'a>(data: &mut [&'a str], mut root: usize, end: usize)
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

fn introsort<'a>(data: &mut [&'a str])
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

fn partition_3way<'a>(slice: &mut [&'a str]) -> (usize, usize)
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

#[inline(always)]
fn insert_at<const I: usize>(data: &mut [&str; 16], keys: &mut [u64; 16]) {
    let value = data[I];
    let key = keys[I];
    let mut j = I;
    while j > 0 && (key < keys[j - 1] || (key == keys[j - 1] && value < data[j - 1])) {
        data[j] = data[j - 1];
        keys[j] = keys[j - 1];
        j -= 1;
    }
    data[j] = value;
    keys[j] = key;
}

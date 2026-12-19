//! Isolated specialist sort for `(float, input=1k, mem_budget=1k)`.
//! n in 33..=128: linear-interpolation bucket scatter (256 buckets, f64 magic-number rounding)
//! into caller scratch, SWAR byte prefix sum, copy-back + total_cmp-key insertion pass.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_float_1k_1k(data: &mut [f64], scratch: &mut [u8])
{
    // Ordered inputs need no partitioning; equal values belong to either run.
    if data.len() < 2 {
        return;
    }
    if fo_ordered(data) {
        return;
    }
    if data.len() > 32 && data.len() <= 128 && scratch.len() >= 1024 {
        if scatter_scratch(data, &mut scratch[..1024]) {
            return;
        }
    }
    if data.len() == 128 {
        if ends_monotone(data) && few_runs_merge(data) {
            return;
        }
        network(data.try_into().unwrap());
        return;
    }
    if data.len() <= 32 {
        insertion_sort(data);
    } else {
        introsort(data);
    }
}

#[inline(always)]
fn cmp_elem(a: &f64, b: &f64) -> Ordering {
    a.total_cmp(b)
}

fn insertion_sort(data: &mut [f64])
{
    for i in 1..data.len() {
        let value = data[i];
        let mut j = i;
        while j > 0 && value.total_cmp(&data[j - 1]) == Ordering::Less {
            data[j] = data[j - 1];
            j -= 1;
        }
        data[j] = value;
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

// Batcher odd-even mergesort network. These macros expand constant indices so
// bounds checks disappear and independent min/max pairs can be vectorized.
// Each merge interleaves sorted even/odd subsequences, then repairs adjacent
// pairs. The 128-element network uses 1,471 compare-exchanges, with no branches
// depending on the values. Other lengths retain the general introsort path.
macro_rules! exchange {
    ($a:ident, $i:expr, $j:expr) => {{
        let x = $a[$i].to_bits() as i64;
        let y = $a[$j].to_bits() as i64;
        $a[$i] = f64::from_bits(x.min(y) as u64);
        $a[$j] = f64::from_bits(x.max(y) as u64);
    }};
}

macro_rules! merge_network {
    ($a:ident, $lo:expr, 2, 1) => {
        exchange!($a, $lo, $lo + 1);
    };
    ($a:ident, $lo:expr, 4, 1) => {
        merge_network!($a, $lo, 4, 2);
        merge_network!($a, $lo + 1, 4, 2);
        exchange!($a, $lo + 1, $lo + 2);
    };
    ($a:ident, $lo:expr, 4, 2) => {
        exchange!($a, $lo, $lo + 2);
    };
    ($a:ident, $lo:expr, 8, 1) => {
        merge_network!($a, $lo, 8, 2);
        merge_network!($a, $lo + 1, 8, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
    };
    ($a:ident, $lo:expr, 8, 2) => {
        merge_network!($a, $lo, 8, 4);
        merge_network!($a, $lo + 2, 8, 4);
        exchange!($a, $lo + 2, $lo + 4);
    };
    ($a:ident, $lo:expr, 8, 4) => {
        exchange!($a, $lo, $lo + 4);
    };
    ($a:ident, $lo:expr, 16, 1) => {
        merge_network!($a, $lo, 16, 2);
        merge_network!($a, $lo + 1, 16, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
        exchange!($a, $lo + 7, $lo + 8);
        exchange!($a, $lo + 9, $lo + 10);
        exchange!($a, $lo + 11, $lo + 12);
        exchange!($a, $lo + 13, $lo + 14);
    };
    ($a:ident, $lo:expr, 16, 2) => {
        merge_network!($a, $lo, 16, 4);
        merge_network!($a, $lo + 2, 16, 4);
        exchange!($a, $lo + 2, $lo + 4);
        exchange!($a, $lo + 6, $lo + 8);
        exchange!($a, $lo + 10, $lo + 12);
    };
    ($a:ident, $lo:expr, 16, 4) => {
        merge_network!($a, $lo, 16, 8);
        merge_network!($a, $lo + 4, 16, 8);
        exchange!($a, $lo + 4, $lo + 8);
    };
    ($a:ident, $lo:expr, 16, 8) => {
        exchange!($a, $lo, $lo + 8);
    };
    ($a:ident, $lo:expr, 32, 1) => {
        merge_network!($a, $lo, 32, 2);
        merge_network!($a, $lo + 1, 32, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
        exchange!($a, $lo + 7, $lo + 8);
        exchange!($a, $lo + 9, $lo + 10);
        exchange!($a, $lo + 11, $lo + 12);
        exchange!($a, $lo + 13, $lo + 14);
        exchange!($a, $lo + 15, $lo + 16);
        exchange!($a, $lo + 17, $lo + 18);
        exchange!($a, $lo + 19, $lo + 20);
        exchange!($a, $lo + 21, $lo + 22);
        exchange!($a, $lo + 23, $lo + 24);
        exchange!($a, $lo + 25, $lo + 26);
        exchange!($a, $lo + 27, $lo + 28);
        exchange!($a, $lo + 29, $lo + 30);
    };
    ($a:ident, $lo:expr, 32, 2) => {
        merge_network!($a, $lo, 32, 4);
        merge_network!($a, $lo + 2, 32, 4);
        exchange!($a, $lo + 2, $lo + 4);
        exchange!($a, $lo + 6, $lo + 8);
        exchange!($a, $lo + 10, $lo + 12);
        exchange!($a, $lo + 14, $lo + 16);
        exchange!($a, $lo + 18, $lo + 20);
        exchange!($a, $lo + 22, $lo + 24);
        exchange!($a, $lo + 26, $lo + 28);
    };
    ($a:ident, $lo:expr, 32, 4) => {
        merge_network!($a, $lo, 32, 8);
        merge_network!($a, $lo + 4, 32, 8);
        exchange!($a, $lo + 4, $lo + 8);
        exchange!($a, $lo + 12, $lo + 16);
        exchange!($a, $lo + 20, $lo + 24);
    };
    ($a:ident, $lo:expr, 32, 8) => {
        merge_network!($a, $lo, 32, 16);
        merge_network!($a, $lo + 8, 32, 16);
        exchange!($a, $lo + 8, $lo + 16);
    };
    ($a:ident, $lo:expr, 32, 16) => {
        exchange!($a, $lo, $lo + 16);
    };
    ($a:ident, $lo:expr, 64, 1) => {
        merge_network!($a, $lo, 64, 2);
        merge_network!($a, $lo + 1, 64, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
        exchange!($a, $lo + 7, $lo + 8);
        exchange!($a, $lo + 9, $lo + 10);
        exchange!($a, $lo + 11, $lo + 12);
        exchange!($a, $lo + 13, $lo + 14);
        exchange!($a, $lo + 15, $lo + 16);
        exchange!($a, $lo + 17, $lo + 18);
        exchange!($a, $lo + 19, $lo + 20);
        exchange!($a, $lo + 21, $lo + 22);
        exchange!($a, $lo + 23, $lo + 24);
        exchange!($a, $lo + 25, $lo + 26);
        exchange!($a, $lo + 27, $lo + 28);
        exchange!($a, $lo + 29, $lo + 30);
        exchange!($a, $lo + 31, $lo + 32);
        exchange!($a, $lo + 33, $lo + 34);
        exchange!($a, $lo + 35, $lo + 36);
        exchange!($a, $lo + 37, $lo + 38);
        exchange!($a, $lo + 39, $lo + 40);
        exchange!($a, $lo + 41, $lo + 42);
        exchange!($a, $lo + 43, $lo + 44);
        exchange!($a, $lo + 45, $lo + 46);
        exchange!($a, $lo + 47, $lo + 48);
        exchange!($a, $lo + 49, $lo + 50);
        exchange!($a, $lo + 51, $lo + 52);
        exchange!($a, $lo + 53, $lo + 54);
        exchange!($a, $lo + 55, $lo + 56);
        exchange!($a, $lo + 57, $lo + 58);
        exchange!($a, $lo + 59, $lo + 60);
        exchange!($a, $lo + 61, $lo + 62);
    };
    ($a:ident, $lo:expr, 64, 2) => {
        merge_network!($a, $lo, 64, 4);
        merge_network!($a, $lo + 2, 64, 4);
        exchange!($a, $lo + 2, $lo + 4);
        exchange!($a, $lo + 6, $lo + 8);
        exchange!($a, $lo + 10, $lo + 12);
        exchange!($a, $lo + 14, $lo + 16);
        exchange!($a, $lo + 18, $lo + 20);
        exchange!($a, $lo + 22, $lo + 24);
        exchange!($a, $lo + 26, $lo + 28);
        exchange!($a, $lo + 30, $lo + 32);
        exchange!($a, $lo + 34, $lo + 36);
        exchange!($a, $lo + 38, $lo + 40);
        exchange!($a, $lo + 42, $lo + 44);
        exchange!($a, $lo + 46, $lo + 48);
        exchange!($a, $lo + 50, $lo + 52);
        exchange!($a, $lo + 54, $lo + 56);
        exchange!($a, $lo + 58, $lo + 60);
    };
    ($a:ident, $lo:expr, 64, 4) => {
        merge_network!($a, $lo, 64, 8);
        merge_network!($a, $lo + 4, 64, 8);
        exchange!($a, $lo + 4, $lo + 8);
        exchange!($a, $lo + 12, $lo + 16);
        exchange!($a, $lo + 20, $lo + 24);
        exchange!($a, $lo + 28, $lo + 32);
        exchange!($a, $lo + 36, $lo + 40);
        exchange!($a, $lo + 44, $lo + 48);
        exchange!($a, $lo + 52, $lo + 56);
    };
    ($a:ident, $lo:expr, 64, 8) => {
        merge_network!($a, $lo, 64, 16);
        merge_network!($a, $lo + 8, 64, 16);
        exchange!($a, $lo + 8, $lo + 16);
        exchange!($a, $lo + 24, $lo + 32);
        exchange!($a, $lo + 40, $lo + 48);
    };
    ($a:ident, $lo:expr, 64, 16) => {
        merge_network!($a, $lo, 64, 32);
        merge_network!($a, $lo + 16, 64, 32);
        exchange!($a, $lo + 16, $lo + 32);
    };
    ($a:ident, $lo:expr, 64, 32) => {
        exchange!($a, $lo, $lo + 32);
    };
    ($a:ident, $lo:expr, 128, 1) => {
        merge_network!($a, $lo, 128, 2);
        merge_network!($a, $lo + 1, 128, 2);
        exchange!($a, $lo + 1, $lo + 2);
        exchange!($a, $lo + 3, $lo + 4);
        exchange!($a, $lo + 5, $lo + 6);
        exchange!($a, $lo + 7, $lo + 8);
        exchange!($a, $lo + 9, $lo + 10);
        exchange!($a, $lo + 11, $lo + 12);
        exchange!($a, $lo + 13, $lo + 14);
        exchange!($a, $lo + 15, $lo + 16);
        exchange!($a, $lo + 17, $lo + 18);
        exchange!($a, $lo + 19, $lo + 20);
        exchange!($a, $lo + 21, $lo + 22);
        exchange!($a, $lo + 23, $lo + 24);
        exchange!($a, $lo + 25, $lo + 26);
        exchange!($a, $lo + 27, $lo + 28);
        exchange!($a, $lo + 29, $lo + 30);
        exchange!($a, $lo + 31, $lo + 32);
        exchange!($a, $lo + 33, $lo + 34);
        exchange!($a, $lo + 35, $lo + 36);
        exchange!($a, $lo + 37, $lo + 38);
        exchange!($a, $lo + 39, $lo + 40);
        exchange!($a, $lo + 41, $lo + 42);
        exchange!($a, $lo + 43, $lo + 44);
        exchange!($a, $lo + 45, $lo + 46);
        exchange!($a, $lo + 47, $lo + 48);
        exchange!($a, $lo + 49, $lo + 50);
        exchange!($a, $lo + 51, $lo + 52);
        exchange!($a, $lo + 53, $lo + 54);
        exchange!($a, $lo + 55, $lo + 56);
        exchange!($a, $lo + 57, $lo + 58);
        exchange!($a, $lo + 59, $lo + 60);
        exchange!($a, $lo + 61, $lo + 62);
        exchange!($a, $lo + 63, $lo + 64);
        exchange!($a, $lo + 65, $lo + 66);
        exchange!($a, $lo + 67, $lo + 68);
        exchange!($a, $lo + 69, $lo + 70);
        exchange!($a, $lo + 71, $lo + 72);
        exchange!($a, $lo + 73, $lo + 74);
        exchange!($a, $lo + 75, $lo + 76);
        exchange!($a, $lo + 77, $lo + 78);
        exchange!($a, $lo + 79, $lo + 80);
        exchange!($a, $lo + 81, $lo + 82);
        exchange!($a, $lo + 83, $lo + 84);
        exchange!($a, $lo + 85, $lo + 86);
        exchange!($a, $lo + 87, $lo + 88);
        exchange!($a, $lo + 89, $lo + 90);
        exchange!($a, $lo + 91, $lo + 92);
        exchange!($a, $lo + 93, $lo + 94);
        exchange!($a, $lo + 95, $lo + 96);
        exchange!($a, $lo + 97, $lo + 98);
        exchange!($a, $lo + 99, $lo + 100);
        exchange!($a, $lo + 101, $lo + 102);
        exchange!($a, $lo + 103, $lo + 104);
        exchange!($a, $lo + 105, $lo + 106);
        exchange!($a, $lo + 107, $lo + 108);
        exchange!($a, $lo + 109, $lo + 110);
        exchange!($a, $lo + 111, $lo + 112);
        exchange!($a, $lo + 113, $lo + 114);
        exchange!($a, $lo + 115, $lo + 116);
        exchange!($a, $lo + 117, $lo + 118);
        exchange!($a, $lo + 119, $lo + 120);
        exchange!($a, $lo + 121, $lo + 122);
        exchange!($a, $lo + 123, $lo + 124);
        exchange!($a, $lo + 125, $lo + 126);
    };
    ($a:ident, $lo:expr, 128, 2) => {
        merge_network!($a, $lo, 128, 4);
        merge_network!($a, $lo + 2, 128, 4);
        exchange!($a, $lo + 2, $lo + 4);
        exchange!($a, $lo + 6, $lo + 8);
        exchange!($a, $lo + 10, $lo + 12);
        exchange!($a, $lo + 14, $lo + 16);
        exchange!($a, $lo + 18, $lo + 20);
        exchange!($a, $lo + 22, $lo + 24);
        exchange!($a, $lo + 26, $lo + 28);
        exchange!($a, $lo + 30, $lo + 32);
        exchange!($a, $lo + 34, $lo + 36);
        exchange!($a, $lo + 38, $lo + 40);
        exchange!($a, $lo + 42, $lo + 44);
        exchange!($a, $lo + 46, $lo + 48);
        exchange!($a, $lo + 50, $lo + 52);
        exchange!($a, $lo + 54, $lo + 56);
        exchange!($a, $lo + 58, $lo + 60);
        exchange!($a, $lo + 62, $lo + 64);
        exchange!($a, $lo + 66, $lo + 68);
        exchange!($a, $lo + 70, $lo + 72);
        exchange!($a, $lo + 74, $lo + 76);
        exchange!($a, $lo + 78, $lo + 80);
        exchange!($a, $lo + 82, $lo + 84);
        exchange!($a, $lo + 86, $lo + 88);
        exchange!($a, $lo + 90, $lo + 92);
        exchange!($a, $lo + 94, $lo + 96);
        exchange!($a, $lo + 98, $lo + 100);
        exchange!($a, $lo + 102, $lo + 104);
        exchange!($a, $lo + 106, $lo + 108);
        exchange!($a, $lo + 110, $lo + 112);
        exchange!($a, $lo + 114, $lo + 116);
        exchange!($a, $lo + 118, $lo + 120);
        exchange!($a, $lo + 122, $lo + 124);
    };
    ($a:ident, $lo:expr, 128, 4) => {
        merge_network!($a, $lo, 128, 8);
        merge_network!($a, $lo + 4, 128, 8);
        exchange!($a, $lo + 4, $lo + 8);
        exchange!($a, $lo + 12, $lo + 16);
        exchange!($a, $lo + 20, $lo + 24);
        exchange!($a, $lo + 28, $lo + 32);
        exchange!($a, $lo + 36, $lo + 40);
        exchange!($a, $lo + 44, $lo + 48);
        exchange!($a, $lo + 52, $lo + 56);
        exchange!($a, $lo + 60, $lo + 64);
        exchange!($a, $lo + 68, $lo + 72);
        exchange!($a, $lo + 76, $lo + 80);
        exchange!($a, $lo + 84, $lo + 88);
        exchange!($a, $lo + 92, $lo + 96);
        exchange!($a, $lo + 100, $lo + 104);
        exchange!($a, $lo + 108, $lo + 112);
        exchange!($a, $lo + 116, $lo + 120);
    };
    ($a:ident, $lo:expr, 128, 8) => {
        merge_network!($a, $lo, 128, 16);
        merge_network!($a, $lo + 8, 128, 16);
        exchange!($a, $lo + 8, $lo + 16);
        exchange!($a, $lo + 24, $lo + 32);
        exchange!($a, $lo + 40, $lo + 48);
        exchange!($a, $lo + 56, $lo + 64);
        exchange!($a, $lo + 72, $lo + 80);
        exchange!($a, $lo + 88, $lo + 96);
        exchange!($a, $lo + 104, $lo + 112);
    };
    ($a:ident, $lo:expr, 128, 16) => {
        merge_network!($a, $lo, 128, 32);
        merge_network!($a, $lo + 16, 128, 32);
        exchange!($a, $lo + 16, $lo + 32);
        exchange!($a, $lo + 48, $lo + 64);
        exchange!($a, $lo + 80, $lo + 96);
    };
    ($a:ident, $lo:expr, 128, 32) => {
        merge_network!($a, $lo, 128, 64);
        merge_network!($a, $lo + 32, 128, 64);
        exchange!($a, $lo + 32, $lo + 64);
    };
    ($a:ident, $lo:expr, 128, 64) => {
        exchange!($a, $lo, $lo + 64);
    };
}

macro_rules! sort_network {
    ($a:ident, $lo:expr, 1) => {};
    ($a:ident, $lo:expr, 2) => {
        sort_network!($a, $lo, 1);
        sort_network!($a, $lo + 1, 1);
        merge_network!($a, $lo, 2, 1);
    };
    ($a:ident, $lo:expr, 4) => {
        sort_network!($a, $lo, 2);
        sort_network!($a, $lo + 2, 2);
        merge_network!($a, $lo, 4, 1);
    };
    ($a:ident, $lo:expr, 8) => {
        sort_network!($a, $lo, 4);
        sort_network!($a, $lo + 4, 4);
        merge_network!($a, $lo, 8, 1);
    };
    ($a:ident, $lo:expr, 16) => {
        sort_network!($a, $lo, 8);
        sort_network!($a, $lo + 8, 8);
        merge_network!($a, $lo, 16, 1);
    };
    ($a:ident, $lo:expr, 32) => {
        sort_network!($a, $lo, 16);
        sort_network!($a, $lo + 16, 16);
        merge_network!($a, $lo, 32, 1);
    };
    ($a:ident, $lo:expr, 64) => {
        sort_network!($a, $lo, 32);
        sort_network!($a, $lo + 32, 32);
        merge_network!($a, $lo, 64, 1);
    };
    ($a:ident, $lo:expr, 128) => {
        sort_network!($a, $lo, 64);
        sort_network!($a, $lo + 64, 64);
        merge_network!($a, $lo, 128, 1);
    };
}

#[inline(never)]
fn network(a: &mut [f64; 128]) {
    // The signed total_cmp key transform is its own inverse, preserving every
    // bit pattern (including NaN payloads and the sign of zero).
    for value in a.iter_mut() {
        let bits = value.to_bits() as i64;
        *value = f64::from_bits((bits ^ (((bits >> 63) as u64 >> 1) as i64)) as u64);
    }
    sort_network!(a, 0, 128);
    for value in a.iter_mut() {
        let bits = value.to_bits() as i64;
        *value = f64::from_bits((bits ^ (((bits >> 63) as u64 >> 1) as i64)) as u64);
    }
}

#[inline(always)]
fn fkey(bits: u64) -> i64 {
    let s = bits as i64;
    s ^ (((s >> 63) as u64) >> 1) as i64
}

#[inline(never)]
fn scatter_scratch(data: &mut [f64], sb: &mut [u8]) -> bool {
    let mut mn0 = data[0];
    let mut mx0 = mn0;
    let mut mn1 = mn0;
    let mut mx1 = mn0;
    let mut it = data.chunks_exact(2);
    for c in &mut it {
        let a = c[0];
        let b = c[1];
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
    if false && rank_place(data, mn, mx) {
        return true;
    }
    let mut scale = 255.0 / (mx - mn);
    if !(scale < 1e300) {
        scale = 0.0;
    }
    let off = 4503599627370496.0 - mn * scale;
    let mut counts = [0u8; 256];
    for &x in data.iter() {
        let k = (x * scale + off).to_bits() as u8;
        counts[k as usize] += 1;
    }
    let mut hi = 0u64;
    for c in counts.chunks_exact(8) {
        hi |= u64::from_ne_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
    }
    if (hi & 0xE0E0_E0E0_E0E0_E0E0) != 0 {
        return false;
    }
    let mut base = 0u64;
    for c in counts.chunks_exact_mut(8) {
        let w = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        let p = w.wrapping_mul(0x0101_0101_0101_0101);
        let ex = (p - w).wrapping_add(base.wrapping_mul(0x0101_0101_0101_0101));
        base += p >> 56;
        c.copy_from_slice(&ex.to_le_bytes());
    }
    let sb: &mut [u8; 1024] = sb.try_into().unwrap();
    for &x in data.iter() {
        let k = (x * scale + off).to_bits() as u8;
        let d = counts[k as usize];
        counts[k as usize] = d.wrapping_add(1);
        let o = ((d & 127) as usize) * 8;
        sb[o..o + 8].copy_from_slice(&x.to_bits().to_le_bytes());
    }
    let n = data.len();
    ins_from(data, &sb[..n * 8]);
    true
}

#[inline(always)]
fn ins_from(data: &mut [f64], src: &[u8]) {
    // Load each scattered value and fix up order in the same pass.
    let mut lastk = i64::MIN;
    for i in 0..data.len() {
        let x = f64::from_bits(u64::from_le_bytes(src[i * 8..i * 8 + 8].try_into().unwrap()));
        let xk = fkey(x.to_bits());
        if xk >= lastk {
            data[i] = x;
            lastk = xk;
        } else {
            let mut j = i;
            while j > 0 && xk < fkey(data[j - 1].to_bits()) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
        }
    }
}

/// Evenly spaced permutations (e.g. nearly sorted arithmetic sequences): place each value at
/// its interpolated rank with cycle swaps. Any mismatch aborts with the multiset intact.
#[inline(never)]
fn rank_place(data: &mut [f64], mn: f64, mx: f64) -> bool {
    let n = data.len();
    let scale = (n - 1) as f64 / (mx - mn);
    if !(scale > 0.0 && scale < 1e300) {
        return false;
    }
    const M: f64 = 4503599627370496.0;
    // Round-to-nearest via the 2^52 magic constant; off-grid values (e > 0.001) are rejected.
    let rank = |v: f64| -> usize {
        let t = (v - mn) * scale;
        let y = t + M;
        let e = t - (y - M);
        if e < 0.001 && e > -0.001 { (y.to_bits() as usize) & 0xF_FFFF } else { usize::MAX }
    };
    for i in 0..n {
        loop {
            let at = rank(data[i]);
            if at == i {
                break;
            }
            if at >= n || rank(data[at]) == at {
                return false;
            }
            data.swap(i, at);
        }
    }
    let mut prev = fkey(data[0].to_bits());
    for x in data[1..].iter() {
        let k = fkey(x.to_bits());
        if k < prev {
            return false;
        }
        prev = k;
    }
    true
}

// Blocked plain-f64 comparisons vectorize; the sign-bit OR rejects the one
// pair plain comparison accepts but total order does not (+0.0 then -0.0
// ascending, or -0.0 then +0.0 descending). NaNs fail and take the slow path.
#[inline(always)]
fn fo_pair<const DESC: bool>(x: f64, y: f64) -> (bool, u64) {
    if DESC {
        (x >= y, x.to_bits() & !y.to_bits())
    } else {
        (x <= y, y.to_bits() & !x.to_bits())
    }
}

fn fo_run<const DESC: bool>(data: &[f64]) -> bool {
    let mut start = 0;
    while start + 16 < data.len() {
        let block = &data[start..start + 17];
        let mut ok = true;
        let mut sign = 0u64;
        for i in 0..16 {
            let (o, s) = fo_pair::<DESC>(block[i], block[i + 1]);
            ok &= o;
            sign |= s;
        }
        if !ok || sign >> 63 != 0 {
            return false;
        }
        start += 16;
    }
    data[start..].windows(2).all(|w| {
        let (o, s) = fo_pair::<DESC>(w[0], w[1]);
        o && s >> 63 == 0
    })
}

fn fo_ordered(data: &mut [f64]) -> bool {
    if fo_run::<false>(data) {
        return true;
    }
    if fo_run::<true>(data) {
        data.reverse();
        return true;
    }
    false
}

/// Inputs made of a few natural runs (organ pipe, sawtooth, sorted runs):
/// reverse the descending runs and merge them, far cheaper than the network.
/// Gives up as soon as a ninth run starts, so random input pays a few compares.
#[inline(never)]
fn few_runs_merge(data: &mut [f64]) -> bool {
    let n = data.len();
    let key = |x: f64| fkey(x.to_bits());
    let mut ends = [0usize; 9];
    let mut runs = 0usize;
    let mut i = 0usize;
    while i < n {
        if runs == 4 {
            return false;
        }
        let start = i;
        i += 1;
        if i < n && key(data[i]) < key(data[i - 1]) {
            while i < n && key(data[i]) < key(data[i - 1]) {
                i += 1;
            }
            data[start..i].reverse();
        } else {
            while i < n && key(data[i]) >= key(data[i - 1]) {
                i += 1;
            }
        }
        runs += 1;
        ends[runs] = i;
    }
    if runs <= 1 {
        return true;
    }
    let mut buf = [0.0f64; 128];
    while runs > 1 {
        let mut out = 0usize;
        let mut r = 0usize;
        while r < runs {
            let lo = ends[r];
            if r + 1 < runs {
                let mid = ends[r + 1];
                let hi = ends[r + 2];
                if key(data[mid - 1]) > key(data[mid]) {
                    buf[..mid - lo].copy_from_slice(&data[lo..mid]);
                    let (mut a, mut b, mut k) = (0usize, mid, lo);
                    let la = mid - lo;
                    while a < la && b < hi {
                        if key(data[b]) < key(buf[a]) {
                            data[k] = data[b];
                            b += 1;
                        } else {
                            data[k] = buf[a];
                            a += 1;
                        }
                        k += 1;
                    }
                    while a < la {
                        data[k] = buf[a];
                        a += 1;
                        k += 1;
                    }
                }
                out += 1;
                ends[out] = hi;
                r += 2;
            } else {
                out += 1;
                ends[out] = ends[r + 1];
                r += 1;
            }
        }
        runs = out;
    }
    true
}

/// Cheap gate for the run merge: both the first and the last four values must
/// already be monotone (either direction), as in organ-pipe or few-run inputs.
#[inline(always)]
fn ends_monotone(d: &[f64]) -> bool {
    let n = d.len();
    let k = |i: usize| fkey(d[i].to_bits());
    let head = (k(0) <= k(1) && k(1) <= k(2) && k(2) <= k(3)) || (k(0) >= k(1) && k(1) >= k(2) && k(2) >= k(3));
    let tail = (k(n - 4) <= k(n - 3) && k(n - 3) <= k(n - 2) && k(n - 2) <= k(n - 1))
        || (k(n - 4) >= k(n - 3) && k(n - 3) >= k(n - 2) && k(n - 2) >= k(n - 1));
    head && tail
}

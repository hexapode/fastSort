//! Isolated specialist sort for `(int, input=1k, mem_budget=1k)`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_int_1k_1k(data: &mut [i64], _scratch: &mut [u8])
{
    // Ordered inputs need no partitioning; equal values belong to either run.
    if data.len() < 2 {
        return;
    }
    if data.windows(2).all(|pair| pair[0] <= pair[1]) {
        return;
    }
    if data.windows(2).all(|pair| pair[0] >= pair[1]) {
        data.reverse();
        return;
    }
    if data.len() == 128 {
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
fn cmp_elem(a: &i64, b: &i64) -> Ordering {
    a.cmp(b)
}

fn insertion_sort(data: &mut [i64])
{
    for i in 1..data.len() {
        let value = data[i];
        let mut j = i;
        while j > 0 && value < data[j - 1] {
            data[j] = data[j - 1];
            j -= 1;
        }
        data[j] = value;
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

// Batcher odd-even mergesort network. These macros expand constant indices so
// bounds checks disappear and independent min/max pairs can be vectorized.
// Each merge interleaves sorted even/odd subsequences, then repairs adjacent
// pairs. The 128-element network uses 1,471 compare-exchanges, with no branches
// depending on the values. Other lengths retain the general introsort path.
macro_rules! exchange {
    ($a:ident, $i:expr, $j:expr) => {{
        let x = $a[$i];
        let y = $a[$j];
        $a[$i] = x.min(y);
        $a[$j] = x.max(y);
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

// Share the 32-element sort and 64-element merge bodies across blocks.
// Expanding the complete 128-element network exceeds the evaluator's 32 KiB
// instruction cache; these loops retain the same worst-case comparisons.
// Monotone blocks and already ordered adjacent runs can skip their networks.
#[inline(always)]
fn network(a: &mut [i64; 128]) {
    for chunk in a.chunks_exact_mut(32) {
        if chunk.windows(2).all(|p| p[0] <= p[1]) { continue; }
        if chunk.windows(2).all(|p| p[0] >= p[1]) { chunk.reverse(); continue; }
        let a: &mut [i64; 32] = chunk.try_into().unwrap();
        sort_network!(a, 0, 32);
    }
    for chunk in a.chunks_exact_mut(64) {
        if chunk[31] <= chunk[32] { continue; }
        let a: &mut [i64; 64] = chunk.try_into().unwrap();
        merge_network!(a, 0, 64, 1);
    }
    if a[63] > a[64] { merge_network!(a, 0, 128, 1); }
}

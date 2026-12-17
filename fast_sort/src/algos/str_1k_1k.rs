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
fn cswap_u64(k: &mut [u64; 16], i: usize, j: usize) {
    let a = k[i];
    let b = k[j];
    k[i] = a.min(b);
    k[j] = a.max(b);
}

#[cold]
#[inline(never)]
fn sort_common_prefix_16(data: &mut [&str; 16]) {
    // Fast word-wise common-prefix skip across all 16 strings
    let mut min_len = data[0].len();
    for i in 1..16 {
        let l = data[i].len();
        if l < min_len { min_len = l; }
    }
    let b0 = data[0].as_bytes();
    let mut off = 0usize;
    while off + 8 <= min_len {
        let w = u64::from_ne_bytes(b0[off..off + 8].try_into().unwrap());
        let mut all_eq = true;
        for i in 1..16 {
            let bi = data[i].as_bytes();
            if u64::from_ne_bytes(bi[off..off + 8].try_into().unwrap()) != w {
                all_eq = false;
                break;
            }
        }
        if !all_eq { break; }
        off += 8;
    }
    // Load 8-byte BE keys starting at `off`
    let mut k = [0u64; 16];
    for i in 0..16 {
        let b = &data[i].as_bytes()[off..];
        k[i] = if b.len() >= 8 {
            u64::from_be_bytes(b[..8].try_into().unwrap())
        } else {
            let mut a = [0u8; 8];
            a[..b.len()].copy_from_slice(b);
            u64::from_be_bytes(a)
        };
    }
    // Fast sorted / reversed check using cached u64 keys
    let mut sorted = true;
    for i in 1..16 {
        if k[i] < k[i - 1] || (k[i] == k[i - 1] && data[i].as_bytes()[off..] < data[i - 1].as_bytes()[off..]) {
            sorted = false;
            break;
        }
    }
    if sorted {
        return;
    }
    let mut rev = true;
    for i in 1..16 {
        if k[i] > k[i - 1] || (k[i] == k[i - 1] && data[i].as_bytes()[off..] > data[i - 1].as_bytes()[off..]) {
            rev = false;
            break;
        }
    }
    if rev {
        data.reverse();
        return;
    }
    // Insertion sort with cached u64 keys at `off`
    for i in 1..16 {
        let kv = k[i];
        let v = data[i];
        if kv < k[i - 1] || (kv == k[i - 1] && v.as_bytes()[off..] < data[i - 1].as_bytes()[off..]) {
            let mut j = i;
            while j > 0 && (kv < k[j - 1] || (kv == k[j - 1] && v.as_bytes()[off..] < data[j - 1].as_bytes()[off..])) {
                k[j] = k[j - 1];
                data[j] = data[j - 1];
                j -= 1;
            }
            k[j] = kv;
            data[j] = v;
        }
    }
}

#[inline(always)]
fn load_prefix7(s: &str) -> u64 {
    let bytes = s.as_bytes();
    if bytes.len() >= 8 {
        u64::from_be_bytes(bytes[..8].try_into().unwrap()) & !0xffu64
    } else {
        let mut prefix = [0u8; 8];
        prefix[..bytes.len()].copy_from_slice(bytes);
        u64::from_be_bytes(prefix) & !0xffu64
    }
}

#[inline(always)]
fn prefix_insertion(data: &mut [&str; 16]) {
    let p0 = load_prefix7(data[0]);
    let p15 = load_prefix7(data[15]);
    if p0 == p15 {
        sort_common_prefix_16(data);
        return;
    }
    let mut k = [0u64; 16];
    k[0] = p0;
    k[15] = p15 | 15;
    for i in 1..15 {
        k[i] = load_prefix7(data[i]) | (i as u64);
    }
    let mut desc = 0u32;
    for i in 1..16 {
        desc += (k[i] < k[i - 1]) as u32;
    }
    if desc == 0 {
        tie_fix(data, &k);
        return;
    }
    {

    cswap_u64(&mut k, 0, 1);   cswap_u64(&mut k, 2, 3);   cswap_u64(&mut k, 4, 5);   cswap_u64(&mut k, 6, 7);
    cswap_u64(&mut k, 8, 9);   cswap_u64(&mut k, 10, 11); cswap_u64(&mut k, 12, 13); cswap_u64(&mut k, 14, 15);
    cswap_u64(&mut k, 0, 2);   cswap_u64(&mut k, 1, 3);   cswap_u64(&mut k, 4, 6);   cswap_u64(&mut k, 5, 7);
    cswap_u64(&mut k, 8, 10);  cswap_u64(&mut k, 9, 11);  cswap_u64(&mut k, 12, 14); cswap_u64(&mut k, 13, 15);
    cswap_u64(&mut k, 0, 4);   cswap_u64(&mut k, 1, 5);   cswap_u64(&mut k, 2, 6);   cswap_u64(&mut k, 3, 7);
    cswap_u64(&mut k, 8, 12);  cswap_u64(&mut k, 9, 13);  cswap_u64(&mut k, 10, 14); cswap_u64(&mut k, 11, 15);
    cswap_u64(&mut k, 0, 8);   cswap_u64(&mut k, 1, 9);   cswap_u64(&mut k, 2, 10);  cswap_u64(&mut k, 3, 11);
    cswap_u64(&mut k, 4, 12);  cswap_u64(&mut k, 5, 13);  cswap_u64(&mut k, 6, 14);  cswap_u64(&mut k, 7, 15);
    cswap_u64(&mut k, 5, 10);  cswap_u64(&mut k, 6, 9);   cswap_u64(&mut k, 3, 12);  cswap_u64(&mut k, 13, 14);
    cswap_u64(&mut k, 7, 11);  cswap_u64(&mut k, 1, 2);   cswap_u64(&mut k, 4, 8);
    cswap_u64(&mut k, 1, 4);   cswap_u64(&mut k, 7, 13);  cswap_u64(&mut k, 2, 8);   cswap_u64(&mut k, 11, 14);
    cswap_u64(&mut k, 2, 4);   cswap_u64(&mut k, 5, 6);   cswap_u64(&mut k, 9, 10);  cswap_u64(&mut k, 11, 13);
    cswap_u64(&mut k, 3, 8);   cswap_u64(&mut k, 7, 12);
    cswap_u64(&mut k, 6, 8);   cswap_u64(&mut k, 10, 12); cswap_u64(&mut k, 3, 5);   cswap_u64(&mut k, 7, 9);
    cswap_u64(&mut k, 3, 4);   cswap_u64(&mut k, 5, 6);   cswap_u64(&mut k, 7, 8);   cswap_u64(&mut k, 9, 10);
    cswap_u64(&mut k, 11, 12); cswap_u64(&mut k, 6, 7);   cswap_u64(&mut k, 8, 9);

    }
    let orig = *data;
    for i in 0..16 {
        data[i] = orig[(k[i] & 15) as usize];
    }

    tie_fix(data, &k);
}

#[inline(always)]
fn tie_fix(data: &mut [&str; 16], k: &[u64; 16]) {
    let mut i = 1usize;
    while i < 16 {
        if (k[i] >> 8) == (k[i - 1] >> 8) {
            let start = i - 1;
            let pfx = k[i] >> 8;
            while i < 16 && (k[i] >> 8) == pfx {
                i += 1;
            }
            for a in (start + 1)..i {
                let v = data[a];
                let mut b = a;
                while b > start && v < data[b - 1] {
                    data[b] = data[b - 1];
                    b -= 1;
                }
                data[b] = v;
            }
        } else {
            i += 1;
        }
    }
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


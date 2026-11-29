//! Isolated specialist sort for `(str, input=1m, mem_budget=1k)`.
//! Algorithm: Safe `#![no_std]` Pattern-Defeating Quicksort (pdqsort):
//! - Shift-based insertion sort for small slices (<= 24)
//! - Ninther (median-of-9) pivot selection for slices > 128
//! - Hoare 2-way partition + equal-element fast-path + partial insertion sort for presorted inputs
//! - Heapsort fallback guaranteeing O(N log N) worst-case and bounded stack


#[inline(never)]
pub fn sort_str_1m_1k<'a>(data: &mut [&'a str], _scratch: &mut [u8]) {
    pdqsort(data);
}

#[inline(always)]
fn is_less<'a>(a: &&'a str, b: &&'a str) -> bool {
    *a < *b
}

fn insertion_sort<'a>(v: &mut [&'a str]) {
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

fn partial_insertion_sort<'a>(v: &mut [&'a str]) -> bool {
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

fn heapsort<'a>(v: &mut [&'a str]) {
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

fn sift_down<'a>(v: &mut [&'a str], mut root: usize, end: usize) {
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

#[inline(always)]
fn sort3<'a>(v: &mut [&'a str], a: usize, b: usize, c: usize) {
    if is_less(&v[b], &v[a]) { v.swap(a, b); }
    if is_less(&v[c], &v[b]) {
        v.swap(b, c);
        if is_less(&v[b], &v[a]) { v.swap(a, b); }
    }
}

fn choose_pivot<'a>(v: &mut [&'a str]) {
    let len = v.len();
    let mid = len / 2;
    let last = len - 1;
    if len > 128 {
        let s = len / 8;
        sort3(v, 0, s, s * 2);
        sort3(v, mid - s, mid, mid + s);
        sort3(v, last - s * 2, last - s, last);
        sort3(v, s, mid, last - s);
        v.swap(0, mid);
    } else {
        sort3(v, 0, mid, last);
        v.swap(0, mid);
    }
}

fn partition_equal<'a>(v: &mut [&'a str]) -> usize {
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

fn partition_hoare<'a>(v: &mut [&'a str]) -> (usize, bool) {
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

fn pdqsort<'a>(v: &mut [&'a str]) {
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
            let slen = hi - lo;
            if slen <= 24 {
                insertion_sort(&mut v[lo..hi]);
                break;
            }
            if bad_allowed == 0 {
                heapsort(&mut v[lo..hi]);
                break;
            }

            choose_pivot(&mut v[lo..hi]);

            if has_pred && !is_less(&v[lo - 1], &v[lo]) {
                let p = partition_equal(&mut v[lo..hi]);
                lo += p;
                has_pred = true;
                continue;
            }

            let (pivot_idx, already_partitioned) = partition_hoare(&mut v[lo..hi]);
            if already_partitioned
                && partial_insertion_sort(&mut v[lo..lo + pivot_idx])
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

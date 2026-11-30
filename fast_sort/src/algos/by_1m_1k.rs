//! Isolated specialist sort for `(by, input=1m, mem_budget=1k)`.
//! Adaptive run merging with an in-place buffer and block-partition quicksort.
//! All values stay inside the input slice; stack storage holds only bounded
//! run boundaries, partition offsets, and traversal frames.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_by_1m_1k<T, F>(data: &mut [T], _scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    if n < 2 || core::mem::size_of::<T>() == 0 {
        return;
    }
    let down = compare(&data[0], &data[1]) == Ordering::Greater;
    let mut end = 2;
    while end < n && (compare(&data[end - 1], &data[end]) == Ordering::Greater) == down {
        end += 1;
    }
    if end == n {
        if down {
            data.reverse();
        }
        return;
    }
    // A long initial run (including a descending run) needs only its tail
    // sorted, followed by one merge.
    if end >= n / 2 && n > 128 {
        if down {
            data[..end].reverse();
        }
        let tail = &mut data[end..];
        if !tail
            .windows(2)
            .all(|p| compare(&p[0], &p[1]) != Ordering::Greater)
        {
            if tail
                .windows(2)
                .all(|p| compare(&p[0], &p[1]) != Ordering::Less)
            {
                tail.reverse();
            } else {
                pdqsort_by(tail, compare);
            }
        }
        merge_runs(data, end, compare);
        return;
    }
    // For a few natural runs, reserve existing input elements as placeholders.
    // A buffered merge permutes those placeholders but restores their multiset
    // to the prefix. Sort and merge that prefix only after the remaining runs.
    if n > 1024 {
        let buffer_len = 512;
        let mut ends = [buffer_len; 17];
        let mut descending = 0u16;
        let mut runs = 0;
        let mut lo = buffer_len;
        while lo < n && runs < 16 {
            let mut hi = lo + 1;
            if hi < n {
                let down = compare(&data[hi - 1], &data[hi]) == Ordering::Greater;
                hi += 1;
                while hi < n && (compare(&data[hi - 1], &data[hi]) == Ordering::Greater) == down {
                    hi += 1;
                }
                if down {
                    descending |= 1 << runs;
                }
            }
            runs += 1;
            ends[runs] = hi;
            lo = hi;
        }
        if lo == n {
            for r in 0..runs {
                if descending & (1 << r) != 0 {
                    data[ends[r]..ends[r + 1]].reverse();
                }
            }
            let (buffer, rest) = data.split_at_mut(buffer_len);
            for end in &mut ends[..=runs] {
                *end -= buffer_len;
            }
            while runs > 1 {
                let mut out = 0;
                let mut r = 0;
                let mut lo = 0;
                while r + 1 < runs {
                    let mid = ends[r + 1];
                    let hi = ends[r + 2];
                    merge_buffered(&mut rest[lo..hi], mid - lo, buffer, compare);
                    out += 1;
                    ends[out] = hi;
                    lo = hi;
                    r += 2;
                }
                if r < runs {
                    out += 1;
                    ends[out] = rest.len();
                }
                runs = out;
            }
            pdqsort_by(buffer, compare);
            merge_runs(data, buffer_len, compare);
            return;
        }
    }
    pdqsort_by(data, compare);
}

#[inline(always)]
fn is_less<T, F>(a: &T, b: &T, compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    compare(a, b) == Ordering::Less
}

#[inline(always)]
fn insertion_sort_by<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && is_less(&v[j], &v[j - 1], compare) {
            v.swap(j, j - 1);
            j -= 1;
        }
    }
}

#[inline(always)]
fn partial_insertion_sort_by<T, F>(v: &mut [T], compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    const MAX_STEPS: usize = 8;
    let mut steps = 0usize;
    for i in 1..v.len() {
        if is_less(&v[i], &v[i - 1], compare) {
            let mut j = i;
            while j > 0 && is_less(&v[j], &v[j - 1], compare) {
                v.swap(j, j - 1);
                j -= 1;
                steps += 1;
                if steps > MAX_STEPS {
                    return false;
                }
            }
        }
    }
    true
}

#[inline(always)]
fn heapsort_by<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = v.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        sift_down(v, start, len, compare);
    }
    for end in (1..len).rev() {
        v.swap(0, end);
        sift_down(v, 0, end, compare);
    }
}

#[inline(always)]
fn sift_down<T, F>(v: &mut [T], mut root: usize, end: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut child = left;
        if right < end && is_less(&v[left], &v[right], compare) {
            child = right;
        }
        if !is_less(&v[root], &v[child], compare) {
            break;
        }
        v.swap(root, child);
        root = child;
    }
}

#[inline(always)]
fn median_index<T, F: FnMut(&T, &T) -> Ordering>(
    v: &[T],
    a: usize,
    b: usize,
    c: usize,
    compare: &mut F,
) -> usize {
    let ab = compare(&v[a], &v[b]) == Ordering::Less;
    let ac = compare(&v[a], &v[c]) == Ordering::Less;
    let bc = compare(&v[b], &v[c]) == Ordering::Less;
    if ab == ac {
        if ab == bc {
            b
        } else {
            c
        }
    } else {
        a
    }
}

#[inline(always)]
fn choose_pivot<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = v.len();
    let mid = len / 2;
    let last = len - 1;
    let pivot = if len > 128 {
        let step = len / 8;
        let a = median_index(v, 0, step, step * 2, compare);
        let b = median_index(v, mid - step, mid, mid + step, compare);
        let c = median_index(v, last - step * 2, last - step, last, compare);
        median_index(v, a, b, c, compare)
    } else {
        median_index(v, 0, mid, last, compare)
    };
    v.swap(0, pivot);
}

#[inline(always)]
fn partition_equal<T, F>(v: &mut [T], compare: &mut F) -> usize
where
    F: FnMut(&T, &T) -> Ordering,
{
    let mut l = 1usize;
    let mut r = v.len();
    loop {
        while l < r && !is_less(&v[0], &v[l], compare) {
            l += 1;
        }
        while l < r && is_less(&v[0], &v[r - 1], compare) {
            r -= 1;
        }
        if l >= r {
            break;
        }
        r -= 1;
        v.swap(l, r);
        l += 1;
    }
    l
}

#[inline(always)]
fn partition_hoare<T, F>(v: &mut [T], compare: &mut F) -> (usize, bool)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let (pivot, tail) = v.split_first_mut().unwrap();
    let mut l = 0;
    let mut r = tail.len();
    while l < r && compare(&tail[l], pivot) == Ordering::Less {
        l += 1;
    }
    while l < r && compare(&tail[r - 1], pivot) != Ordering::Less {
        r -= 1;
    }
    let already = l == r;
    // Each block contributes at most 64 offsets. Masked indexing exposes the
    // fixed bound to the optimizer; live counters never exceed that bound.
    let mut left = [0u8; 64];
    let mut right = [0u8; 64];
    let (mut nl, mut nr, mut il, mut ir) = (0, 0, 0, 0);
    while r - l >= 128 {
        if il == nl {
            nl = 0;
            il = 0;
            for (block, chunk) in tail[l..l + 64].chunks_exact(8).enumerate() {
                let chunk: &[T; 8] = chunk.try_into().unwrap();
                left[nl & 63] = (block * 8 + 0) as u8;
                nl += (compare(&chunk[0], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 1) as u8;
                nl += (compare(&chunk[1], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 2) as u8;
                nl += (compare(&chunk[2], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 3) as u8;
                nl += (compare(&chunk[3], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 4) as u8;
                nl += (compare(&chunk[4], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 5) as u8;
                nl += (compare(&chunk[5], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 6) as u8;
                nl += (compare(&chunk[6], pivot) != Ordering::Less) as usize;
                left[nl & 63] = (block * 8 + 7) as u8;
                nl += (compare(&chunk[7], pivot) != Ordering::Less) as usize;
            }
        }
        if ir == nr {
            nr = 0;
            ir = 0;
            for (block, chunk) in tail[r - 64..r].rchunks_exact(8).enumerate() {
                let chunk: &[T; 8] = chunk.try_into().unwrap();
                right[nr & 63] = (block * 8 + 0) as u8;
                nr += (compare(&chunk[7], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 1) as u8;
                nr += (compare(&chunk[6], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 2) as u8;
                nr += (compare(&chunk[5], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 3) as u8;
                nr += (compare(&chunk[4], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 4) as u8;
                nr += (compare(&chunk[3], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 5) as u8;
                nr += (compare(&chunk[2], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 6) as u8;
                nr += (compare(&chunk[1], pivot) == Ordering::Less) as usize;
                right[nr & 63] = (block * 8 + 7) as u8;
                nr += (compare(&chunk[0], pivot) == Ordering::Less) as usize;
            }
        }
        let count = (nl - il).min(nr - ir);
        let (front, back) = tail.split_at_mut(r - 64);
        let front: &mut [T; 64] = (&mut front[l..l + 64]).try_into().unwrap();
        let back: &mut [T; 64] = (&mut back[..64]).try_into().unwrap();
        if count == 64 {
            front.swap_with_slice(back);
        } else {
            for i in 0..count {
                core::mem::swap(
                    &mut front[left[(il + i) & 63] as usize & 63],
                    &mut back[63 - (right[(ir + i) & 63] as usize & 63)],
                );
            }
        }
        il += count;
        ir += count;
        if il == nl {
            l += 64;
        }
        if ir == nr {
            r -= 64;
        }
    }
    loop {
        while l < r && compare(&tail[l], pivot) == Ordering::Less {
            l += 1;
        }
        while l < r && compare(&tail[r - 1], pivot) != Ordering::Less {
            r -= 1;
        }
        if l == r {
            break;
        }
        r -= 1;
        tail.swap(l, r);
        l += 1;
    }
    v.swap(0, l);
    (l, already)
}

#[inline(always)]
fn pdqsort_by<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = v.len();
    if len <= 24 {
        insertion_sort_by(v, compare);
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
                insertion_sort_by(&mut v[lo..hi], compare);
                break;
            }
            if bad_allowed == 0 {
                heapsort_by(&mut v[lo..hi], compare);
                break;
            }

            choose_pivot(&mut v[lo..hi], compare);

            if has_pred && !is_less(&v[lo - 1], &v[lo], compare) {
                let p = partition_equal(&mut v[lo..hi], compare);
                lo += p;
                has_pred = true;
                continue;
            }

            let (pivot_idx, already_partitioned) = partition_hoare(&mut v[lo..hi], compare);
            if already_partitioned
                && partial_insertion_sort_by(&mut v[lo..lo + pivot_idx], compare)
                && partial_insertion_sort_by(&mut v[lo + pivot_idx + 1..hi], compare)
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

#[inline(always)]
fn merge_runs<T, F: FnMut(&T, &T) -> Ordering>(data: &mut [T], mid: usize, compare: &mut F) {
    // Every subdivision halves the larger run, so a child loses at least
    // roughly a quarter of its elements. Depth-first traversal keeps one
    // pending sibling per level; 192 frames cover the resulting depth bound
    // for valid slices on supported pointer widths up to 64 bits.
    let mut stack = [(0usize, 0usize, 0usize); 192];
    stack[0] = (0, mid, data.len());
    let mut count = 1;
    while count > 0 {
        count -= 1;
        let (lo, mid, hi) = stack[count];
        if lo == mid || mid == hi || compare(&data[mid - 1], &data[mid]) != Ordering::Greater {
            continue;
        }
        if hi - lo == 2 {
            data.swap(lo, mid);
            continue;
        }
        let (left_cut, right_cut);
        if mid - lo > hi - mid {
            left_cut = lo + (mid - lo) / 2;
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if compare(&data[m], &data[left_cut]) == Ordering::Less {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            right_cut = a;
        } else {
            right_cut = mid + (hi - mid) / 2;
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if compare(&data[right_cut], &data[m]) == Ordering::Less {
                    b = m;
                } else {
                    a = m + 1;
                }
            }
            left_cut = a;
        }
        data[left_cut..right_cut].rotate_left(mid - left_cut);
        let new_mid = left_cut + right_cut - mid;
        if left_cut > lo && new_mid > left_cut {
            stack[count] = (lo, left_cut, new_mid);
            count += 1;
        }
        if right_cut > new_mid && hi > right_cut {
            stack[count] = (new_mid, right_cut, hi);
            count += 1;
        }
    }
}

#[inline(always)]
fn merge_buffered<T, F: FnMut(&T, &T) -> Ordering>(
    data: &mut [T],
    mid: usize,
    buffer: &mut [T],
    compare: &mut F,
) {
    // Every subdivision halves the larger run, so a child loses at least
    // roughly a quarter of its elements. Depth-first traversal keeps one
    // pending sibling per level; 192 frames cover the resulting depth bound
    // for valid slices on supported pointer widths up to 64 bits.
    let mut stack = [(0usize, 0usize, 0usize); 192];
    stack[0] = (0, mid, data.len());
    let mut count = 1;
    while count > 0 {
        count -= 1;
        let (lo, mid, hi) = stack[count];
        if lo == mid || mid == hi || compare(&data[mid - 1], &data[mid]) != Ordering::Greater {
            continue;
        }
        if mid - lo <= buffer.len() {
            // Swapping the left run into the buffer creates a gap of reserved
            // values in [out, b). Each emitted buffered value closes one gap
            // slot and returns one reserved value to the buffer.
            let count = mid - lo;
            for i in 0..count {
                core::mem::swap(&mut data[lo + i], &mut buffer[i]);
            }
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a < count && b < hi {
                if compare(&buffer[a], &data[b]) != Ordering::Greater {
                    core::mem::swap(&mut data[out], &mut buffer[a]);
                    a += 1;
                } else {
                    data.swap(out, b);
                    b += 1;
                }
                out += 1;
            }
            while a < count {
                core::mem::swap(&mut data[out], &mut buffer[a]);
                a += 1;
                out += 1;
            }
            continue;
        }
        if hi - mid <= buffer.len() {
            // Mirror the same invariant while merging backwards.
            let count = hi - mid;
            for i in 0..count {
                core::mem::swap(&mut data[mid + i], &mut buffer[i]);
            }
            let mut a = mid;
            let mut b = count;
            let mut out = hi;
            while a > lo && b > 0 {
                out -= 1;
                if compare(&data[a - 1], &buffer[b - 1]) == Ordering::Greater {
                    a -= 1;
                    data.swap(out, a);
                } else {
                    b -= 1;
                    core::mem::swap(&mut data[out], &mut buffer[b]);
                }
            }
            while b > 0 {
                out -= 1;
                b -= 1;
                core::mem::swap(&mut data[out], &mut buffer[b]);
            }
            continue;
        }
        if hi - lo == 2 {
            data.swap(lo, mid);
            continue;
        }
        let (left_cut, right_cut);
        if mid - lo > hi - mid {
            left_cut = lo + (mid - lo) / 2;
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if compare(&data[m], &data[left_cut]) == Ordering::Less {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            right_cut = a;
        } else {
            right_cut = mid + (hi - mid) / 2;
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if compare(&data[right_cut], &data[m]) == Ordering::Less {
                    b = m;
                } else {
                    a = m + 1;
                }
            }
            left_cut = a;
        }
        data[left_cut..right_cut].rotate_left(mid - left_cut);
        let new_mid = left_cut + right_cut - mid;
        if left_cut > lo && new_mid > left_cut {
            stack[count] = (lo, left_cut, new_mid);
            count += 1;
        }
        if right_cut > new_mid && hi > right_cut {
            stack[count] = (new_mid, right_cut, hi);
            count += 1;
        }
    }
}

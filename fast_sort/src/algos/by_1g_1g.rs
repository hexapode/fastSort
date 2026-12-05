//! Isolated specialist sort for `(by, input=1g, mem_budget=1g)`.
//! Adaptive generic comparison sort: merge a bounded set of natural runs through
//! scratch-backed indices, distribute suitably ordered inputs by sampled pivots,
//! and use block-partitioned introsort otherwise. Only indices enter scratch;
//! generic values move through safe swaps, including for non-Copy types.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_by_1g_1g<T, F>(data: &mut [T], scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    if n < 2 || core::mem::size_of::<T>() == 0 {
        return;
    }
    // Large permutations can exceed cache capacity and turn linear merging
    // into scattered accesses over the entire input. Prefer buffered moves.
    let large = n > (32 << 20) / core::mem::size_of::<T>().max(1);
    // Detect a small number of monotone runs without changing the input yet.
    let mut ends = [0usize; 17];
    let mut descending = 0u16;
    let mut runs = 0;
    let mut lo = 0;
    while lo < n && runs < 16 {
        let mut hi = lo + 1;
        if hi < n {
            let down = compare(&data[hi], &data[hi - 1]) == Ordering::Less;
            hi += 1;
            if down {
                while hi < n && compare(&data[hi], &data[hi - 1]) == Ordering::Less {
                    hi += 1;
                    if hi - lo == 17 {
                        while n - hi >= 8 {
                            let values: &[T; 9] = (&data[hi - 1..hi + 8]).try_into().unwrap();
                            let ordered = (compare(&values[1], &values[0]) == Ordering::Less)
                                & (compare(&values[2], &values[1]) == Ordering::Less)
                                & (compare(&values[3], &values[2]) == Ordering::Less)
                                & (compare(&values[4], &values[3]) == Ordering::Less)
                                & (compare(&values[5], &values[4]) == Ordering::Less)
                                & (compare(&values[6], &values[5]) == Ordering::Less)
                                & (compare(&values[7], &values[6]) == Ordering::Less)
                                & (compare(&values[8], &values[7]) == Ordering::Less);
                            if !ordered { break; }
                            hi += 8;
                        }
                    }
                }
            } else {
                while hi < n && compare(&data[hi], &data[hi - 1]) != Ordering::Less {
                    hi += 1;
                    if hi - lo == 17 {
                        while n - hi >= 8 {
                            let values: &[T; 9] = (&data[hi - 1..hi + 8]).try_into().unwrap();
                            let ordered = (compare(&values[1], &values[0]) != Ordering::Less)
                                & (compare(&values[2], &values[1]) != Ordering::Less)
                                & (compare(&values[3], &values[2]) != Ordering::Less)
                                & (compare(&values[4], &values[3]) != Ordering::Less)
                                & (compare(&values[5], &values[4]) != Ordering::Less)
                                & (compare(&values[6], &values[5]) != Ordering::Less)
                                & (compare(&values[7], &values[6]) != Ordering::Less)
                                & (compare(&values[8], &values[7]) != Ordering::Less);
                            if !ordered { break; }
                            hi += 8;
                        }
                    }
                }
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
        if runs > 1 && n <= u32::MAX as usize && scratch.len() / 8 >= n {
            // Several runs benefit from a small buffer made from existing
            // input values. Its multiset is restored after each merge; sort
            // that prefix and merge it through scratch only at the end.
            let mut reserved_buffer = 0;
            if (runs >= 4 || large) && ends[1] > 512 {
                let buffer_len = 4096.min(ends[1] / 2);
                reserved_buffer = buffer_len;
                ends[0] = buffer_len;
                for end in &mut ends[..=runs] {
                    *end -= buffer_len;
                }
                let (buffer, rest) = data.split_at_mut(buffer_len);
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
                ends[0] = 0;
                ends[1] = buffer_len;
                ends[2] = n;
                runs = 2;
            }
            if large && reserved_buffer != 0 {
                merge_runs(data, reserved_buffer, compare);
            } else {
                merge_indices(data, scratch, &mut ends, runs, compare);
            }
            return;
        }
        while runs > 1 {
            let mut out = 0;
            let mut r = 0;
            let mut lo = 0;
            while r + 1 < runs {
                let mid = ends[r + 1];
                let hi = ends[r + 2];
                merge_runs(&mut data[lo..hi], mid - lo, compare);
                out += 1;
                ends[out] = hi;
                lo = hi;
                r += 2;
            }
            if r < runs {
                out += 1;
                ends[out] = n;
            }
            runs = out;
        }
        return;
    }
    if descending & 1 == 0 && ends[1] > n / 2 {
        let mid = ends[1];
        pdqsort_by(&mut data[mid..], compare);
        if large && mid > 512 {
            let buffer_len = 4096.min(mid / 2);
            let (buffer, rest) = data.split_at_mut(buffer_len);
            merge_buffered(rest, mid - buffer_len, buffer, compare);
            pdqsort_by(buffer, compare);
            merge_runs(data, buffer_len, compare);
        } else if n <= u32::MAX as usize && scratch.len() / 8 >= n {
            ends[0] = 0;
            ends[1] = mid;
            ends[2] = n;
            merge_indices(data, scratch, &mut ends, 2, compare);
        } else {
            merge_runs(data, mid, compare);
        }
        return;
    }
    // A bounded insertion pass repairs sparse local disorder in linear work.
    // Probe first so random inputs do not pay for a failed full repair pass.
    let mut partly_ordered = false;
    if n >= 4096 {
        let stride = (n - 1) / 256;
        let mut inversions = 0;
        for i in 1..=256 {
            let pos = i * stride;
            inversions += (compare(&data[pos], &data[pos - 1]) == Ordering::Less) as usize;
            if inversions > 64 {
                break;
            }
        }
        partly_ordered = inversions <= 64;
        if inversions <= 8 {
            let mut remaining = n / 2;
            let mut repaired = true;
            'repair: for i in 1..n {
                let mut j = i;
                while j > 0 && compare(&data[j], &data[j - 1]) == Ordering::Less {
                    if remaining == 0 || i - j >= 64 {
                        repaired = false;
                        break 'repair;
                    }
                    data.swap(j, j - 1);
                    j -= 1;
                    remaining -= 1;
                }
            }
            if repaired {
                return;
            }
        }
    }
    // Preserve partial-insertion quicksort's advantage on nearly ordered data.
    // Short initial runs are only a hint: sample_sort performs a second probe.
    if !large && lo < 96 && n >= 4096 && n <= u32::MAX as usize && scratch.len() / 5 >= n {
        sample_sort(data, scratch, compare);
    } else if partly_ordered {
        pdqsort_by(data, compare);
    } else {
        network_sort_by(data, compare);
    }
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
// The first pass reads positions directly, avoiding an identity-index fill.
// Later passes move u32 indices; apply the completed permutation only once.
fn merge_indices<T, F: FnMut(&T, &T) -> Ordering>(
    data: &mut [T],
    scratch: &mut [u8],
    ends: &mut [usize; 17],
    mut runs: usize,
    compare: &mut F,
) {
    let n = data.len();
    let (indices, spare) = scratch[..n * 8].split_at_mut(n * 4);
    runs = merge_pass::<T, F, true>(data, indices, spare, ends, runs, compare);
    let mut flipped = true;
    while runs > 1 {
        let (src, dst) = if flipped {
            (&mut *spare, &mut *indices)
        } else {
            (&mut *indices, &mut *spare)
        };
        runs = merge_pass::<T, F, false>(data, src, dst, ends, runs, compare);
        flipped = !flipped;
    }
    let indices = if flipped { spare } else { indices };
    for i in 0..n {
        let mut current = i;
        let mut next = get(indices, current);
        if next == i {
            continue;
        }
        while next != i {
            data.swap(current, next);
            put(indices, current, current);
            current = next;
            next = get(indices, current);
        }
        put(indices, current, current);
    }
}
#[inline(always)]
fn get(bytes: &[u8], index: usize) -> usize {
    let offset = index * 4;
    u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}
#[inline(always)]
fn put(bytes: &mut [u8], index: usize, value: usize) {
    let offset = index * 4;
    bytes[offset..offset + 4].copy_from_slice(&(value as u32).to_ne_bytes());
}

#[inline(always)]
fn sample_sort<T, F: FnMut(&T, &T) -> Ordering>(
    all: &mut [T],
    scratch: &mut [u8],
    compare: &mut F,
) {
    // Each level can leave at most 31 siblings pending; six levels fit here.
    let mut stack = [(0usize, 0usize, 0usize); 256];
    stack[0] = (0, all.len(), 6);
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, depth) = stack[sp];
        let data = &mut all[lo..hi];
        let n = data.len();
        if n < 2
            || data
                .windows(2)
                .all(|p| compare(&p[0], &p[1]) != Ordering::Greater)
        {
            continue;
        }
        if n < 128 || depth == 0 {
            pdqsort_by(data, compare);
            continue;
        }
        let mut sample = [0usize; 63];
        for i in 0..63 {
            sample[i] = (i + 1) * (n / 64);
        }
        for i in 1..63 {
            let x = sample[i];
            let mut j = i;
            while j > 0 && compare(&data[x], &data[sample[j - 1]]) == Ordering::Less {
                sample[j] = sample[j - 1];
                j -= 1;
            }
            sample[j] = x;
        }
        let tree: [&T; 31] = core::array::from_fn(|i| {
            let level = (usize::BITS - 1 - (i + 1).leading_zeros()) as usize;
            let pos = i + 1 - (1usize << level);
            &data[sample[(((2 * pos + 1) * 32) >> level) - 1]]
        });
        // Stable distribution helps when each sampled bucket is already partly
        // ordered. A bounded probe selects it without inspecting T's contents.
        if depth == 6 {
            let mut previous = [usize::MAX; 32];
            let mut pairs = 0;
            let mut inversions = 0;
            let step = (n / 2048).max(1);
            for i in (0..n).step_by(step) {
                let mut node = 0;
                for _ in 0..5 {
                    let right = compare(&data[i], tree[node]) != Ordering::Less;
                    node = node * 2 + 1 + right as usize;
                }
                let b = node - 31;
                if previous[b] != usize::MAX {
                    pairs += 1;
                    inversions +=
                        (compare(&data[previous[b]], &data[i]) == Ordering::Greater) as usize;
                }
                previous[b] = i;
            }
            if inversions * 100 > pairs * 45 {
                pdqsort_by(data, compare);
                continue;
            }
        }
        // Classification and index scatter finish before any T is moved.
        let (indices, buckets) = scratch[..n * 5].split_at_mut(n * 4);
        let mut counts = [0usize; 32];
        for i in 0..n {
            let mut node = 0;
            for _ in 0..5 {
                let right = compare(&data[i], tree[node]) != Ordering::Less;
                node = node * 2 + 1 + right as usize;
            }
            let bucket = node - 31;
            buckets[i] = bucket as u8;
            counts[bucket] += 1;
        }
        if counts.iter().any(|&count| count == n) {
            pdqsort_by(data, compare);
            continue;
        }
        let mut offsets = [0usize; 32];
        let mut ends = [0usize; 33];
        let mut sum = 0;
        for b in 0..32 {
            offsets[b] = sum;
            sum += counts[b];
            ends[b + 1] = sum;
        }
        for i in 0..n {
            let b = buckets[i] as usize;
            put(indices, offsets[b], i);
            offsets[b] += 1;
        }
        for i in 0..n {
            let mut current = i;
            let mut next = get(indices, current);
            if next == i {
                continue;
            }
            while next != i {
                data.swap(current, next);
                put(indices, current, current);
                current = next;
                next = get(indices, current);
            }
            put(indices, current, current);
        }
        for b in 0..32 {
            if ends[b + 1] > ends[b] + 1 {
                stack[sp] = (lo + ends[b], lo + ends[b + 1], depth - 1);
                sp += 1;
            }
        }
    }
}

#[inline(always)]
fn merge_pass<T, F: FnMut(&T, &T) -> Ordering, const INITIAL: bool>(
    data: &[T],
    src: &[u8],
    dst: &mut [u8],
    ends: &mut [usize; 17],
    runs: usize,
    compare: &mut F,
) -> usize {
    let n = data.len();
    let mut out_runs = 0;
    let mut r = 0;
    let mut lo = 0;
    while r + 1 < runs {
        let mid = ends[r + 1];
        let hi = ends[r + 2];
        let mut a = lo;
        let mut b = mid;
        let mut out = lo;
        while a < mid && b < hi {
            let left = if INITIAL { a } else { get(src, a) };
            let right = if INITIAL { b } else { get(src, b) };
            let take_right = compare(&data[right], &data[left]) == Ordering::Less;
            put(dst, out, if take_right { right } else { left });
            a += (!take_right) as usize;
            b += take_right as usize;
            out += 1;
        }
        if INITIAL {
            for index in a..mid {
                put(dst, out, index);
                out += 1;
            }
            for index in b..hi {
                put(dst, out, index);
                out += 1;
            }
        } else {
            let remain = mid - a;
            dst[out * 4..(out + remain) * 4].copy_from_slice(&src[a * 4..mid * 4]);
            out += remain;
            dst[out * 4..hi * 4].copy_from_slice(&src[b * 4..hi * 4]);
        }
        out_runs += 1;
        ends[out_runs] = hi;
        lo = hi;
        r += 2;
    }
    if r < runs {
        if INITIAL {
            for index in lo..n {
                put(dst, index, index);
            }
        } else {
            dst[lo * 4..n * 4].copy_from_slice(&src[lo * 4..n * 4]);
        }
        out_runs += 1;
        ends[out_runs] = n;
    }
    out_runs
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

#[inline(always)]
fn network_leaf<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    if v.len() < 2 {
        return;
    }
    let mut refs = [&v[0]; 16];
    let n = v.len();
    for i in 0..n {
        refs[i] = &v[i];
    }
    // Comparator schedules: https://bertdobbelaere.github.io/sorting_networks.html
    match n {
        2 => {
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
        }
        3 => {
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
        }
        4 => {
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
        }
        5 => {
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
        }
        6 => {
            let (x, y) = (refs[0], refs[5]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
        }
        7 => {
            let (x, y) = (refs[0], refs[6]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        8 => {
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        9 => {
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[7]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[0], refs[7]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[8]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        10 => {
            let (x, y) = (refs[0], refs[8]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[9]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[2], refs[7]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        11 => {
            let (x, y) = (refs[0], refs[9]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[7]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
        }
        12 => {
            let (x, y) = (refs[0], refs[8]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[7]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[3], refs[11]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[10]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[11]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[10]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
        }
        13 => {
            let (x, y) = (refs[0], refs[12]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[1], refs[10]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[9]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[11]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[8], refs[11]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[0], refs[5]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[8]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[4], refs[7]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[11]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        14 => {
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[12], refs[13]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[6], refs[10]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[13]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[0], refs[6]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[9]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[7], refs[13]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[8], refs[12]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[2], refs[10]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[3], refs[11]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[8]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[11]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[12]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[10]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
        }
        15 => {
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[10]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[4], refs[14]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[6], refs[13]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[7], refs[12]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[0], refs[14]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[2], refs[8]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[7]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[9]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[8], refs[13]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[12], refs[14]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[0], refs[6]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[11]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[12]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[13], refs[14]); let less = compare(y, x) == Ordering::Less; refs[13] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[4], refs[7]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[12], refs[13]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
        }
        16 => {
            let (x, y) = (refs[0], refs[13]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[1], refs[12]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[2], refs[15]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[3], refs[14]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[11]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[5]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[7]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[9]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[6], refs[13]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[8], refs[14]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[10], refs[15]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[12], refs[13]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[14], refs[15]); let less = compare(y, x) == Ordering::Less; refs[14] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[12], refs[14]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[13], refs[15]); let less = compare(y, x) == Ordering::Less; refs[13] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[12]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[13], refs[14]); let less = compare(y, x) == Ordering::Less; refs[13] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[10]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[13]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[11], refs[14]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[9], refs[12]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
        }
        _ => {}
    }
    let mut indices = [0usize; 16];
    let base = v.as_ptr() as usize;
    let size = core::mem::size_of::<T>();
    for i in 0..n {
        indices[i] = (refs[i] as *const T as usize - base) / size;
    }
    for i in 0..n {
        let mut j = i;
        loop {
            let next = indices[j];
            indices[j] = j;
            if next == i {
                break;
            }
            v.swap(j, next);
            j = next;
        }
    }
}


#[inline(always)]

fn network_sort_by<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = v.len();
    if len <= 24 {
        merge_leaf32(v, compare);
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
                merge_leaf32(&mut v[lo..hi], compare);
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
fn merge_leaf32<T, F: FnMut(&T, &T) -> Ordering>(v: &mut [T], compare: &mut F) {
    let n = v.len();
    if n <= 16 { network_leaf(v, compare); return; }
    let mid = n / 2;
    let left = network_refs(&v[..mid], compare);
    let right = network_refs(&v[mid..], compare);
    let base = v.as_ptr() as usize;
    let size = core::mem::size_of::<T>();
    let mut indices = [0usize; 32];
    let (mut a, mut b) = (0, 0);
    for index in &mut indices[..n] {
        let value = if b == n - mid || (a < mid && compare(left[a], right[b]) != Ordering::Greater) {
            let value = left[a]; a += 1; value
        } else { let value = right[b]; b += 1; value };
        *index = (value as *const T as usize - base) / size;
    }
    for i in 0..n {
        let mut j = i;
        loop {
            let next = indices[j]; indices[j] = j;
            if next == i { break; }
            v.swap(j, next); j = next;
        }
    }
}
#[inline(always)]
fn network_refs<'a, T, F>(v: &'a [T], compare: &mut F) -> [&'a T; 16]
where
    F: FnMut(&T, &T) -> Ordering,
{
    let mut refs = [&v[0]; 16];
    let n = v.len();
    for i in 0..n {
        refs[i] = &v[i];
    }
    // Comparator schedules: https://bertdobbelaere.github.io/sorting_networks.html
    match n {
        2 => {
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
        }
        3 => {
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
        }
        4 => {
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
        }
        5 => {
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
        }
        6 => {
            let (x, y) = (refs[0], refs[5]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
        }
        7 => {
            let (x, y) = (refs[0], refs[6]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        8 => {
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        9 => {
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[7]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[0], refs[7]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[8]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        10 => {
            let (x, y) = (refs[0], refs[8]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[9]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[2], refs[7]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        11 => {
            let (x, y) = (refs[0], refs[9]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[4], refs[7]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
        }
        12 => {
            let (x, y) = (refs[0], refs[8]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[7]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[3], refs[11]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[10]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[11]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[10]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
        }
        13 => {
            let (x, y) = (refs[0], refs[12]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[1], refs[10]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[9]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[11]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[8], refs[11]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[0], refs[5]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[8]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[4], refs[7]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[11]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[5]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
        }
        14 => {
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[12], refs[13]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[4]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[6], refs[10]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[13]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[0], refs[6]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[3], refs[9]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[7], refs[13]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[8], refs[12]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[2], refs[10]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[3], refs[11]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[2], refs[8]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[11]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[12]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[10]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
        }
        15 => {
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[10]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[4], refs[14]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[6], refs[13]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[7], refs[12]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[0], refs[14]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[1], refs[5]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[2], refs[8]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[3], refs[7]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[6], refs[9]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[7]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[1], refs[6]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[9]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[8], refs[13]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[12], refs[14]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[0], refs[6]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[7], refs[11]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[12]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[13], refs[14]); let less = compare(y, x) == Ordering::Less; refs[13] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[0], refs[3]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[4], refs[7]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[5], refs[9]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[12], refs[13]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
        }
        16 => {
            let (x, y) = (refs[0], refs[13]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[1], refs[12]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[2], refs[15]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[3], refs[14]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[4], refs[8]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[11]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[0], refs[5]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[1], refs[7]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[2], refs[9]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[6], refs[13]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[8], refs[14]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[10], refs[15]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[0], refs[1]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[1] = if less { x } else { y };
            let (x, y) = (refs[2], refs[3]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[5]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[11]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[12], refs[13]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[14], refs[15]); let less = compare(y, x) == Ordering::Less; refs[14] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[0], refs[2]); let less = compare(y, x) == Ordering::Less; refs[0] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[1], refs[3]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[3] = if less { x } else { y };
            let (x, y) = (refs[4], refs[10]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[5], refs[11]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[12], refs[14]); let less = compare(y, x) == Ordering::Less; refs[12] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[13], refs[15]); let less = compare(y, x) == Ordering::Less; refs[13] = if less { y } else { x }; refs[15] = if less { x } else { y };
            let (x, y) = (refs[1], refs[2]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[2] = if less { x } else { y };
            let (x, y) = (refs[3], refs[12]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[4], refs[6]); let less = compare(y, x) == Ordering::Less; refs[4] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[7]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[10]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[11]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[11] = if less { x } else { y };
            let (x, y) = (refs[13], refs[14]); let less = compare(y, x) == Ordering::Less; refs[13] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[1], refs[4]); let less = compare(y, x) == Ordering::Less; refs[1] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[2], refs[6]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[5], refs[8]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[10]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[9], refs[13]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[11], refs[14]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[14] = if less { x } else { y };
            let (x, y) = (refs[2], refs[4]); let less = compare(y, x) == Ordering::Less; refs[2] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[3], refs[6]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[9], refs[12]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[11], refs[13]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[13] = if less { x } else { y };
            let (x, y) = (refs[3], refs[5]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[5] = if less { x } else { y };
            let (x, y) = (refs[6], refs[8]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[7], refs[9]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[9] = if less { x } else { y };
            let (x, y) = (refs[10], refs[12]); let less = compare(y, x) == Ordering::Less; refs[10] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[3], refs[4]); let less = compare(y, x) == Ordering::Less; refs[3] = if less { y } else { x }; refs[4] = if less { x } else { y };
            let (x, y) = (refs[5], refs[6]); let less = compare(y, x) == Ordering::Less; refs[5] = if less { y } else { x }; refs[6] = if less { x } else { y };
            let (x, y) = (refs[7], refs[8]); let less = compare(y, x) == Ordering::Less; refs[7] = if less { y } else { x }; refs[8] = if less { x } else { y };
            let (x, y) = (refs[9], refs[10]); let less = compare(y, x) == Ordering::Less; refs[9] = if less { y } else { x }; refs[10] = if less { x } else { y };
            let (x, y) = (refs[11], refs[12]); let less = compare(y, x) == Ordering::Less; refs[11] = if less { y } else { x }; refs[12] = if less { x } else { y };
            let (x, y) = (refs[6], refs[7]); let less = compare(y, x) == Ordering::Less; refs[6] = if less { y } else { x }; refs[7] = if less { x } else { y };
            let (x, y) = (refs[8], refs[9]); let less = compare(y, x) == Ordering::Less; refs[8] = if less { y } else { x }; refs[9] = if less { x } else { y };
        }
        _ => {}
    }
    refs
}

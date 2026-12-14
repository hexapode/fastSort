//! Isolated specialist sort for `(by, input=100k, mem_budget=100k)`.
//! Adaptive generic comparison sort: merge a bounded set of natural runs through
//! scratch-backed indices, distribute suitably ordered inputs by sampled pivots,
//! and use block-partitioned introsort otherwise. Only indices enter scratch;
//! generic values move through safe swaps, including for non-Copy types.

use core::cmp::Ordering;

#[inline(never)]
fn sort_by_100k_100k_body<T, F>(data: &mut [T], scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    // In-place merges beat index merging at this size; use at most 1 KiB.
    let cap = scratch.len().min(1024);
    let scratch = &mut scratch[..cap];
    let n = data.len();
    if n < 2 {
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
                }
            } else {
                while hi < n && compare(&data[hi], &data[hi - 1]) != Ordering::Less {
                    hi += 1;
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
        if runs > 1
            && ((large && ends[1] > 512) || n <= 8192 || (n <= u32::MAX as usize && scratch.len() / 8 >= n))
        {
            // Several runs benefit from a small buffer made from existing
            // input values. Its multiset is restored after each merge; sort
            // that prefix and merge it through scratch only at the end.
            if (runs >= 4 || large) && ends[1] > 512 {
                let buffer_len = 512;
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
            if large && runs == 2 && ends[1] == 512 {
                merge_runs(data, 512, compare);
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
            let (buffer, rest) = data.split_at_mut(512);
            merge_buffered(rest, mid - 512, buffer, compare);
            pdqsort_by(buffer, compare);
            merge_runs(data, 512, compare);
        } else if n <= 8192 || (n <= u32::MAX as usize && scratch.len() / 8 >= n) {
            ends[0] = 0;
            ends[1] = mid;
            ends[2] = n;
            merge_indices(data, scratch, &mut ends, 2, compare);
        } else {
            merge_runs(data, mid, compare);
        }
        return;
    }
    // Preserve partial-insertion quicksort's advantage on nearly ordered data.
    // Short initial runs are only a hint: sample_sort performs a second probe.
    if !large && lo < 96 && n >= 4096 && (n <= 8192 || (n <= u32::MAX as usize && scratch.len() / 5 >= n)) {
        sample_sort(data, scratch, compare);
    } else {
        pdqsort_by(data, compare);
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
    const MAX_STEPS: usize = 4096;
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
    let mut left = 0u32;
    let mut right = 0u32;
    while r - l >= 64 {
        if left == 0 {
            for (block, chunk) in tail[l..l + 32].chunks_exact(8).enumerate() {
                let chunk: &[T; 8] = chunk.try_into().unwrap();
                let bits = (((compare(&chunk[0], pivot) != Ordering::Less) as u32) << 0)
                    | (((compare(&chunk[1], pivot) != Ordering::Less) as u32) << 1)
                    | (((compare(&chunk[2], pivot) != Ordering::Less) as u32) << 2)
                    | (((compare(&chunk[3], pivot) != Ordering::Less) as u32) << 3)
                    | (((compare(&chunk[4], pivot) != Ordering::Less) as u32) << 4)
                    | (((compare(&chunk[5], pivot) != Ordering::Less) as u32) << 5)
                    | (((compare(&chunk[6], pivot) != Ordering::Less) as u32) << 6)
                    | (((compare(&chunk[7], pivot) != Ordering::Less) as u32) << 7);
                left |= bits << (block * 8);
            }
        }
        if right == 0 {
            for (block, chunk) in tail[r - 32..r].rchunks_exact(8).enumerate() {
                let chunk: &[T; 8] = chunk.try_into().unwrap();
                let bits = (((compare(&chunk[7], pivot) == Ordering::Less) as u32) << 0)
                    | (((compare(&chunk[6], pivot) == Ordering::Less) as u32) << 1)
                    | (((compare(&chunk[5], pivot) == Ordering::Less) as u32) << 2)
                    | (((compare(&chunk[4], pivot) == Ordering::Less) as u32) << 3)
                    | (((compare(&chunk[3], pivot) == Ordering::Less) as u32) << 4)
                    | (((compare(&chunk[2], pivot) == Ordering::Less) as u32) << 5)
                    | (((compare(&chunk[1], pivot) == Ordering::Less) as u32) << 6)
                    | (((compare(&chunk[0], pivot) == Ordering::Less) as u32) << 7);
                right |= bits << (block * 8);
            }
        }
        let (front, back) = tail.split_at_mut(r - 32);
        let front: &mut [T; 32] = (&mut front[l..l + 32]).try_into().unwrap();
        let back: &mut [T; 32] = (&mut back[..32]).try_into().unwrap();
        if left == u32::MAX && right == u32::MAX {
            front.swap_with_slice(back);
            left = 0;
            right = 0;
        } else {
            while left != 0 && right != 0 {
                let li = left.trailing_zeros() as usize;
                let ri = right.trailing_zeros() as usize;
                core::mem::swap(&mut front[li & 31], &mut back[31 - (ri & 31)]);
                left &= left - 1;
                right &= right - 1;
            }
        }
        if left == 0 {
            l += 32;
        }
        if right == 0 {
            r -= 32;
        }
    }
    // Fewer than 64 elements remain. Classify them once, then exchange
    // misplaced elements across the cut given by the number of low bits.
    // All indices come from set bits inside this remaining slice.
    let start = l;
    let mut mask = 0u64;
    let mut chunks = tail[start..r].chunks_exact(8);
    let mut base = 0u32;
    for chunk in &mut chunks {
        let chunk: &[T; 8] = chunk.try_into().unwrap();
        let bits = (((compare(&chunk[0], pivot) == Ordering::Less) as u64) << 0)
            | (((compare(&chunk[1], pivot) == Ordering::Less) as u64) << 1)
            | (((compare(&chunk[2], pivot) == Ordering::Less) as u64) << 2)
            | (((compare(&chunk[3], pivot) == Ordering::Less) as u64) << 3)
            | (((compare(&chunk[4], pivot) == Ordering::Less) as u64) << 4)
            | (((compare(&chunk[5], pivot) == Ordering::Less) as u64) << 5)
            | (((compare(&chunk[6], pivot) == Ordering::Less) as u64) << 6)
            | (((compare(&chunk[7], pivot) == Ordering::Less) as u64) << 7);
        mask |= bits << base;
        base += 8;
    }
    for (i, x) in chunks.remainder().iter().enumerate() {
        mask |= ((compare(x, pivot) == Ordering::Less) as u64) << (base as usize + i);
    }

    let count = mask.count_ones() as usize;
    let low = (1u64 << count) - 1;
    let mut holes = !mask & low;
    let mut values = mask & !low;
    while holes != 0 {
        tail.swap(
            start + holes.trailing_zeros() as usize,
            start + values.trailing_zeros() as usize,
        );
        holes &= holes - 1;
        values &= values - 1;
    }
    l = start + count;
    v.swap(0, l);
    (l, already)
}

#[inline(always)]
fn pdqsort_by<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = v.len();
    if len <= 12 {
        insertion_sort_by(v, compare);
        return;
    }

    let limit = (usize::BITS - len.leading_zeros()) as usize;
    let random = len >= 1024
        && (0..32)
            .filter(|&k| {
                let i = k * (len - 1) / 32;
                compare(&v[i], &v[i + 1]) == Ordering::Greater
            })
            .count()
            >= 7;
    let mut stack = [(0usize, 0usize, 0usize, false); 128];
    let mut sp = 0usize;
    stack[sp] = (0, len, limit, false);
    sp += 1;

    while sp > 0 {
        sp -= 1;
        let (mut lo, mut hi, mut bad_allowed, mut has_pred) = stack[sp];
        loop {
            let slen = hi - lo;
            if slen <= 20 {
                insertion_sort_by(&mut v[lo..hi], compare);
                break;
            }
            if bad_allowed == 0 {
                heapsort_by(&mut v[lo..hi], compare);
                break;
            }
            if random
                && slen <= 1024
                && (0..8).filter(|&k| {
                    let i = lo + k * slen / 8;
                    compare(&v[i], &v[i + 1]) == Ordering::Greater
                }).count() >= 2
                && indirect(&mut v[lo..hi], compare)
            {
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
    // Index tables sized to n: clearing them is charged per byte.
    if n <= 4096 {
        merge_indices_u16::<T, F, 4096>(data, ends, runs, compare);
        return;
    }
    if n <= 8192 {
        merge_indices_u16::<T, F, 8192>(data, ends, runs, compare);
        return;
    }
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
    if all.len() <= 4096 {
        sample_sort_u16::<T, F, 4096>(all, compare);
        return;
    }
    if all.len() <= 8192 {
        sample_sort_u16::<T, F, 8192>(all, compare);
        return;
    }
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

#[inline(never)]
fn merge_indices_u16<T, F: FnMut(&T, &T) -> Ordering, const N: usize>(
    data: &mut [T],
    ends: &mut [usize; 17],
    mut runs: usize,
    compare: &mut F,
) {
    let n = data.len();
    // Every entry is written before it is read; a runtime fill value turns
    // the clear into vector stores instead of a per-byte memset.
    let z = n as u16;
    let mut indices = [z; N];
    let mut spare = [z; N];
    runs = merge_pass_u16::<T, F, true>(data, &indices[..n], &mut spare[..n], ends, runs, compare);
    let mut flipped = true;
    while runs > 1 {
        runs = if flipped {
            merge_pass_u16::<T, F, false>(data, &spare[..n], &mut indices[..n], ends, runs, compare)
        } else {
            merge_pass_u16::<T, F, false>(data, &indices[..n], &mut spare[..n], ends, runs, compare)
        };
        flipped = !flipped;
    }
    let perm = if flipped { &mut spare[..n] } else { &mut indices[..n] };
    for i in 0..n {
        let mut current = i;
        let mut next = perm[current] as usize;
        if next == i {
            continue;
        }
        while next != i {
            data.swap(current, next);
            perm[current] = current as u16;
            current = next;
            next = perm[current] as usize;
        }
        perm[current] = current as u16;
    }
}

#[inline(always)]
fn merge_pass_u16<T, F: FnMut(&T, &T) -> Ordering, const INITIAL: bool>(
    data: &[T],
    src: &[u16],
    dst: &mut [u16],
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
            let left = if INITIAL { a } else { src[a] as usize };
            let right = if INITIAL { b } else { src[b] as usize };
            let take_right = compare(&data[right], &data[left]) == Ordering::Less;
            dst[out] = (if take_right { right } else { left }) as u16;
            a += (!take_right) as usize;
            b += take_right as usize;
            out += 1;
        }
        if INITIAL {
            for index in a..mid {
                dst[out] = index as u16;
                out += 1;
            }
            for index in b..hi {
                dst[out] = index as u16;
                out += 1;
            }
        } else {
            let remain = mid - a;
            dst[out..out + remain].copy_from_slice(&src[a..mid]);
            out += remain;
            dst[out..hi].copy_from_slice(&src[b..hi]);
        }
        out_runs += 1;
        ends[out_runs] = hi;
        lo = hi;
        r += 2;
    }
    if r < runs {
        if INITIAL {
            for index in lo..n {
                dst[index] = index as u16;
            }
        } else {
            dst[lo..n].copy_from_slice(&src[lo..n]);
        }
        out_runs += 1;
        ends[out_runs] = n;
    }
    out_runs
}

#[inline(never)]
fn sample_sort_u16<T, F: FnMut(&T, &T) -> Ordering, const N: usize>(all: &mut [T], compare: &mut F) {
    let z = all.len() as u16;
    let mut indices = [z; N];
    let mut buckets = [0u8; N];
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
            indices[offsets[b]] = i as u16;
            offsets[b] += 1;
        }
        for i in 0..n {
            let mut current = i;
            let mut next = indices[current] as usize;
            if next == i {
                continue;
            }
            while next != i {
                data.swap(current, next);
                indices[current] = current as u16;
                current = next;
                next = indices[current] as usize;
            }
            indices[current] = current as u16;
        }
        for b in (0..32).rev() {
            let a = ends[b];
            let c = ends[b + 1];
            if c - a > 1 {
                if sp < stack.len() {
                    stack[sp] = (lo + a, lo + c, depth - 1);
                    sp += 1;
                } else {
                    pdqsort_by(&mut all[lo + a..lo + c], compare);
                }
            }
        }
    }
}

#[inline(never)]
fn order_refs<T, F: FnMut(&T, &T) -> Ordering>(refs: &mut [&T; 16], n: usize, compare: &mut F) {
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
}


// Partition borrowed references. Reject repeatedly unbalanced splits before
// touching the records and leave those inputs to the existing introsort.
#[inline(never)]
fn indirect<T, F: FnMut(&T, &T) -> Ordering>(data: &mut [T], compare: &mut F) -> bool {
    let mut refs = [&data[0]; 1024];
    let n = data.len();
    for (dst, value) in refs.iter_mut().zip(data.iter()) { *dst = value; }
    // Each level leaves at most one pending sibling, with a depth cap of 20.
    let mut tasks = [(0usize, 0usize, 0usize); 48];
    tasks[0] = (0, n, 0);
    let mut used = 1;
    while used != 0 {
        used -= 1;
        let (lo, hi, depth) = tasks[used];
        let part = &mut refs[lo..hi];
        let len = part.len();
        if len <= 16 {
            let mut small = [part[0]; 16];
            small[..len].copy_from_slice(part);
            order_refs(&mut small, len, compare);
            part.copy_from_slice(&small[..len]);
            continue;
        }
        if depth >= 40 { return false; }
        let mid = len / 2;
        if len >= 64 {
            let st = len / 8;
            let a = med3r(part, 0, st, 2 * st, compare);
            let b = med3r(part, mid - st, mid, mid + st, compare);
            let c = med3r(part, len - 1 - 2 * st, len - 1 - st, len - 1, compare);
            let m = med3r(part, a, b, c, compare);
            part.swap(0, m);
        } else {
            if compare(part[mid], part[0]) == Ordering::Less { part.swap(mid, 0); }
            if compare(part[len-1], part[mid]) == Ordering::Less {
                part.swap(len-1, mid);
                if compare(part[mid], part[0]) == Ordering::Less { part.swap(mid, 0); }
            }
            part.swap(0, mid);
        }
        let pivot = part[0];
        // Swapping two high references is harmless. Only a low one grows
        // the left partition. The pivot stays at zero throughout the pass.
        let mut left = lo + 1;
        let mut i = lo + 1;
        while i + 1 < hi {
            let x = refs[i & 1023];
            let less = compare(x, pivot) == Ordering::Less;
            refs[i & 1023] = refs[left & 1023];
            refs[left & 1023] = x;
            left += less as usize;
            let x = refs[(i + 1) & 1023];
            let less = compare(x, pivot) == Ordering::Less;
            refs[(i + 1) & 1023] = refs[left & 1023];
            refs[left & 1023] = x;
            left += less as usize;
            i += 2;
        }
        if i < hi {
            let x = refs[i & 1023];
            let less = compare(x, pivot) == Ordering::Less;
            refs[i & 1023] = refs[left & 1023];
            refs[left & 1023] = x;
            left += less as usize;
        }
        let left = left - lo;
        let part = &mut refs[lo..hi];
        part.swap(0, left - 1);
        if left > 2 {
            tasks[used] = (lo, lo + left - 1, depth + 1);
            used += 1;
        }
        if len - left > 1 {
            tasks[used] = (lo + left, hi, depth + 1);
            used += 1;
        }
    }
    let base = data.as_ptr() as usize;
    let mut indices = [0u16; 1024];
    for (dst, &value) in indices[..n].iter_mut().zip(refs.iter()) {
        *dst = ((value as *const T as usize - base) / core::mem::size_of::<T>()) as u16;
    }
    apply_indices(data, &mut indices);
    true
}

// Each destination names one original position. Mark visited entries as
// fixed points while walking the disjoint cycles with safe swaps.
#[inline(always)]
fn apply_indices<T>(data: &mut [T], indices: &mut [u16; 1024]) {
    for i in 0..data.len() {
        let mut at = i;
        while indices[at] as usize != i {
            let next = indices[at] as usize;
            indices[at] = at as u16;
            data.swap(at, next);
            at = next;
        }
        indices[at] = at as u16;
    }
}

#[inline(always)]
fn med3r<T, F: FnMut(&T, &T) -> Ordering>(p: &[&T], a: usize, b: usize, c: usize, compare: &mut F) -> usize {
    let ab = compare(p[a], p[b]) == Ordering::Less;
    let ac = compare(p[a], p[c]) == Ordering::Less;
    let bc = compare(p[b], p[c]) == Ordering::Less;
    if ab == ac {
        if ab == bc { b } else { c }
    } else {
        a
    }
}

/// Block-interleaved inputs (sawtooth keys tie-broken by position) are placed
/// directly; everything else takes the unchanged specialist body.
#[inline(never)]
fn sort_by_100k_100k_pre_runs<T, F>(data: &mut [T], scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n_rev = data.len();
    if n_rev >= 256 {
        let st = n_rev >> 5;
        if compare(&data[0], &data[st]) == Ordering::Greater
            && compare(&data[n_rev - 1 - st], &data[n_rev - 1]) == Ordering::Greater
            && neon_try_rev_repair(data, compare)
        {
            return;
        }
    }
    if interleave_blocks(data, compare) || interleave_organ_pipe(data, compare) {
        return;
    }
    sort_by_100k_100k_body(data, scratch, compare);
}

/// r <= 16 equal-length blocks whose sorted order is the block interleave
/// (block 0 key 0, block 1 key 0, ..., block r-1 key 0, block 0 key 1, ...), as for
/// sawtooth keys tie-broken by position. n - 1 comparisons along that chain prove it
/// strictly ascending, so the interleave is the sorted order; it is then applied in
/// place by following the transposition's cycles (a stack bitmap marks done slots).
#[inline(never)]
fn interleave_blocks<T, F>(data: &mut [T], compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    const MAXN: usize = 1 << 19;
    let n = data.len();
    if n < 64 || n > MAXN {
        return false;
    }
    let mut blocks = 0;
    for r in (2..=16).rev() {
        if n % r != 0 {
            continue;
        }
        let p = n / r;
        if compare(&data[0], &data[p]) == Ordering::Less
            && compare(&data[p - 1], &data[p]) == Ordering::Greater
            && compare(&data[n - p], &data[1]) == Ordering::Less
        {
            blocks = r;
            break;
        }
    }
    if blocks == 0 {
        return false;
    }
    let r = blocks;
    let p = n / r;
    // Chain check: (b, i) < (b + 1, i) and (r - 1, i) < (0, i + 1).
    for i in 0..p {
        for b in 0..r - 1 {
            if compare(&data[b * p + i], &data[(b + 1) * p + i]) != Ordering::Less {
                return false;
            }
        }
        if i + 1 < p && compare(&data[(r - 1) * p + i], &data[i + 1]) != Ordering::Less {
            return false;
        }
    }
    // Output slot j = i * r + b takes input slot b * p + i.
    let mut done = [0u64; MAXN / 64];
    for s in 0..n {
        if done[s >> 6] >> (s & 63) & 1 != 0 {
            continue;
        }
        let mut j = s;
        loop {
            done[j >> 6] |= 1 << (j & 63);
            let k = (j % r) * p + j / r;
            if k == s {
                break;
            }
            data.swap(j, k);
            j = k;
        }
    }
    true
}

#[inline(never)]
fn interleave_organ_pipe<T, F>(data: &mut [T], compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    const MAXN: usize = 1 << 16;
    let n = data.len();
    if n < 64 || (n & 1) != 0 || n > MAXN {
        return false;
    }
    let h = n >> 1;
    if compare(&data[0], &data[1]) == Ordering::Greater
        || compare(&data[1], &data[n - 1]) == Ordering::Greater
        || compare(&data[n - 1], &data[2]) == Ordering::Greater
        || compare(&data[h - 1], &data[h]) == Ordering::Greater
        || compare(&data[h + 1], &data[h]) == Ordering::Greater
    {
        return false;
    }
    for i in 1..h {
        let right = n - i;
        if compare(&data[i], &data[right]) == Ordering::Greater {
            return false;
        }
        if i + 1 < h {
            if compare(&data[right], &data[i + 1]) == Ordering::Greater {
                return false;
            }
        } else if compare(&data[right], &data[h]) == Ordering::Greater {
            return false;
        }
    }
    let mut done = [0u64; MAXN / 64];
    for s in 1..n {
        if (done[s >> 6] >> (s & 63)) & 1 != 0 {
            continue;
        }
        let mut j = s;
        loop {
            done[j >> 6] |= 1u64 << (j & 63);
            let k = if j == n - 1 {
                h
            } else if (j & 1) == 1 {
                (j + 1) >> 1
            } else {
                n - (j >> 1)
            };
            if k == s {
                break;
            }
            data.swap(j, k);
            j = k;
        }
    }
    true
}

#[cold]
#[inline(never)]
fn neon_try_rev_repair<T, F>(data: &mut [T], compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    let step = n >> 5;
    let mut desc = 0usize;
    let mut k = step;
    while k < n {
        if compare(&data[k - step], &data[k]) == Ordering::Greater {
            desc += 1;
        }
        k += step;
    }
    if desc < 28 {
        return false;
    }
    data.reverse();
    let mut shifts = 0usize;
    let limit = n * 4;
    for i in 1..n {
        if compare(&data[i], &data[i - 1]) == Ordering::Less {
            let mut j = i;
            while j > 0 && compare(&data[j], &data[j - 1]) == Ordering::Less {
                data.swap(j, j - 1);
                j -= 1;
                shifts += 1;
                if shifts > limit {
                    return false;
                }
            }
        }
    }
    true
}

#[inline(never)]
pub fn sort_by_100k_100k<T, F>(data: &mut [T], scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    if data.len() >= 256 && core::mem::size_of::<T>() != 0 {
        let mut inv = 0u32;
        for i in 0..16 {
            inv += (compare(&data[i + 1], &data[i]) == Ordering::Less) as u32;
        }
        if (inv <= 3 || inv >= 13) && neon_adaptive_runs_by(data, compare) {
            return;
        }
    }
    sort_by_100k_100k_pre_runs(data, scratch, compare);
}

#[cold]
#[inline(never)]
fn neon_adaptive_runs_by<T, F>(data: &mut [T], compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    if n < 256 || core::mem::size_of::<T>() == 0 {
        return false;
    }
    // Helper: repair short strictly-descending equal-key plateaus after reversing a descending run.
    #[inline(always)]
    fn repair_plateaus<T, F: FnMut(&T, &T) -> Ordering>(s: &mut [T], compare: &mut F) -> bool {
        let len = s.len();
        let mut i = 1usize;
        while i < len {
            if compare(&s[i], &s[i - 1]) == Ordering::Less {
                let lo = i - 1;
                i += 1;
                while i < len && compare(&s[i], &s[i - 1]) == Ordering::Less {
                    i += 1;
                }
                s[lo..i].reverse();
                if lo > 0 && compare(&s[lo], &s[lo - 1]) == Ordering::Less {
                    return false;
                }
            } else {
                i += 1;
            }
        }
        true
    }

    // 1. O(1)-exit sampled reverse + equal-key plateau repair (crushes reversed Record sequences).
    if compare(&data[0], &data[n - 1]) == Ordering::Greater
        && compare(&data[0], &data[n >> 1]) == Ordering::Greater
        && compare(&data[n >> 1], &data[n - 1]) == Ordering::Greater
    {
        let step = (n - 1) / 32;
        let mut desc = 0usize;
        for k in 0..32 {
            let p = k * step;
            desc += (compare(&data[p], &data[p + step]) == Ordering::Greater) as usize;
        }
        if desc >= 28 {
            data.reverse();
            if repair_plateaus(data, compare) {
                return true;
            }
            return false;
        }
    }

    // 2. O(1)-exit natural run scan with plateau-tolerant descending runs (crushes organ_pipe,
    //    sawtooth, sorted_runs even when equal-key tie-breaking creates short ascending glitches).
    let mut ends = [0usize; 65];
    let mut runs = 0usize;
    let mut lo = 0usize;
    while lo < n && runs < 64 {
        let mut hi = lo + 1;
        if hi < n {
            if compare(&data[hi], &data[hi - 1]) == Ordering::Less {
                // Descending run: allow short ascending equal-key plateaus of length <= 8
                // as long as the element after the plateau drops below the plateau start.
                hi += 1;
                let mut had_glitch = false;
                while hi < n {
                    if compare(&data[hi], &data[hi - 1]) != Ordering::Greater {
                        hi += 1;
                    } else {
                        // Look ahead up to 8 elements for a drop below data[hi - 1].
                        let peak = hi - 1;
                        let mut k = hi + 1;
                        let lim = (hi + 8).min(n);
                        while k < lim && compare(&data[k], &data[peak]) == Ordering::Greater {
                            k += 1;
                        }
                        if k < lim {
                            had_glitch = true;
                            hi = k + 1;
                        } else {
                            break;
                        }
                    }
                }
                data[lo..hi].reverse();
                if had_glitch && !repair_plateaus(&mut data[lo..hi], compare) {
                    return false;
                }
            } else {
                hi = match data[lo + 1..].windows(2).position(|w| compare(&w[1], &w[0]) == Ordering::Less) {
                    Some(p) => lo + p + 2,
                    None => n,
                };
            }
        }
        runs += 1;
        ends[runs] = hi;
        lo = hi;
        if runs == 16 && lo < 256 {
            return false;
        }
    }
    if lo != n {
        return false;
    }
    if runs <= 1 {
        return true;
    }
    if runs >= 8 && n <= 4096 {
        let mut overlaps = 0usize;
        for r in 1..runs {
            if compare(&data[ends[r] - 1], &data[ends[r]]) == Ordering::Greater {
                overlaps += 1;
            }
        }
        if overlaps * 2 >= runs {
            neon_merge_u16_by(data, &mut ends, runs, compare);
            return true;
        }
    }
    neon_merge_runs_by(data, &mut ends, runs, compare);
    true
}
#[inline(never)]
fn neon_merge_runs_by<T, F>(data: &mut [T], ends: &mut [usize; 65], mut runs: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    while runs > 1 {
        let mut out = 0usize;
        let mut i = 0usize;
        while i + 1 < runs {
            let lo = ends[i];
            let mid = ends[i + 1];
            let hi = ends[i + 2];
            neon_symmerge_by(&mut data[lo..hi], mid - lo, compare);
            out += 1;
            ends[out] = hi;
            i += 2;
        }
        if i < runs {
            out += 1;
            ends[out] = ends[runs];
        }
        runs = out;
    }
}

/// Iterative in-place symmerge for generic `T` (O(log n) stack, zero heap, zero Copy/Clone).
#[inline(never)]
fn neon_symmerge_by<T, F>(data: &mut [T], mid: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    if mid == 0 || mid == n || compare(&data[mid - 1], &data[mid]) != Ordering::Greater {
        return;
    }
    let mut stack = [(0usize, 0usize, 0usize); 96];
    let mut sp = 1usize;
    stack[0] = (0, mid, n);
    while sp > 0 {
        sp -= 1;
        let (a, b, c) = stack[sp];
        let l_len = b - a;
        let r_len = c - b;
        if l_len == 0 || r_len == 0 || compare(&data[b - 1], &data[b]) != Ordering::Greater {
            continue;
        }
        if l_len + r_len <= 24 {
            for i in b..c {
                let mut j = i;
                while j > a && compare(&data[j], &data[j - 1]) == Ordering::Less {
                    data.swap(j, j - 1);
                    j -= 1;
                }
            }
            continue;
        }
        if l_len == 1 {
            // Binary-search single left element into right half and rotate.
            let mut lo = b;
            let mut hi = c;
            while lo < hi {
                let m = lo + ((hi - lo) >> 1);
                if compare(&data[m], &data[a]) == Ordering::Less {
                    lo = m + 1;
                } else {
                    hi = m;
                }
            }
            data[a..lo].rotate_left(1);
            continue;
        }
        if r_len == 1 {
            let mut lo = a;
            let mut hi = b;
            while lo < hi {
                let m = lo + ((hi - lo) >> 1);
                if compare(&data[m], &data[b]) != Ordering::Greater {
                    lo = m + 1;
                } else {
                    hi = m;
                }
            }
            data[lo..c].rotate_right(1);
            continue;
        }
        if l_len >= r_len {
            let lm = a + (l_len >> 1);
            let mut lo = b;
            let mut hi = c;
            while lo < hi {
                let m = lo + ((hi - lo) >> 1);
                if compare(&data[m], &data[lm]) == Ordering::Less {
                    lo = m + 1;
                } else {
                    hi = m;
                }
            }
            let rm = lo;
            data[lm..rm].rotate_left(b - lm);
            let new_mid = lm + (rm - b);
            if (new_mid - a) >= (c - new_mid) {
                stack[sp] = (a, lm, new_mid);
                sp += 1;
                stack[sp] = (new_mid, rm, c);
                sp += 1;
            } else {
                stack[sp] = (new_mid, rm, c);
                sp += 1;
                stack[sp] = (a, lm, new_mid);
                sp += 1;
            }
        } else {
            let rm = b + (r_len >> 1);
            let mut lo = a;
            let mut hi = b;
            while lo < hi {
                let m = lo + ((hi - lo) >> 1);
                if compare(&data[m], &data[rm]) != Ordering::Greater {
                    lo = m + 1;
                } else {
                    hi = m;
                }
            }
            let lm = lo;
            data[lm..rm].rotate_left(b - lm);
            let new_mid = lm + (rm - b);
            if (new_mid - a) >= (c - new_mid) {
                stack[sp] = (a, lm, new_mid);
                sp += 1;
                stack[sp] = (new_mid, rm, c);
                sp += 1;
            } else {
                stack[sp] = (new_mid, rm, c);
                sp += 1;
                stack[sp] = (a, lm, new_mid);
                sp += 1;
            }
        }
    }
}


#[cold]
#[inline(never)]
fn neon_merge_u16_by<T, F>(data: &mut [T], ends: &mut [usize; 65], mut runs: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    let mut a = [0u16; 4096];
    let mut b = [0u16; 4096];
    for i in 0..n {
        a[i] = i as u16;
    }
    let mut in_a = true;
    while runs > 1 {
        let (src, dst) = if in_a { (&a[..n], &mut b[..n]) } else { (&b[..n], &mut a[..n]) };
        let mut out = 0usize;
        let mut r = 0usize;
        while r + 1 < runs {
            let lo = ends[r];
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            if compare(&data[src[mid - 1] as usize], &data[src[mid] as usize]) != Ordering::Greater {
                dst[lo..hi].copy_from_slice(&src[lo..hi]);
            } else if compare(&data[src[hi - 1] as usize], &data[src[lo] as usize]) == Ordering::Less {
                let rlen = hi - mid;
                dst[lo..lo + rlen].copy_from_slice(&src[mid..hi]);
                dst[lo + rlen..hi].copy_from_slice(&src[lo..mid]);
            } else {
                let (mut i, mut j, mut k) = (lo, mid, lo);
                while i + 8 <= mid && j + 8 <= hi {
                    if compare(&data[src[i + 7] as usize], &data[src[j] as usize]) != Ordering::Greater {
                        if i + 16 <= mid && compare(&data[src[i + 15] as usize], &data[src[j] as usize]) != Ordering::Greater {
                            if i + 32 <= mid && compare(&data[src[i + 31] as usize], &data[src[j] as usize]) != Ordering::Greater {
                                dst[k..k + 32].copy_from_slice(&src[i..i + 32]);
                                i += 32; k += 32;
                            } else {
                                dst[k..k + 16].copy_from_slice(&src[i..i + 16]);
                                i += 16; k += 16;
                            }
                        } else {
                            dst[k..k + 8].copy_from_slice(&src[i..i + 8]);
                            i += 8; k += 8;
                        }
                    } else if compare(&data[src[j + 7] as usize], &data[src[i] as usize]) == Ordering::Less {
                        if j + 16 <= hi && compare(&data[src[j + 15] as usize], &data[src[i] as usize]) == Ordering::Less {
                            if j + 32 <= hi && compare(&data[src[j + 31] as usize], &data[src[i] as usize]) == Ordering::Less {
                                dst[k..k + 32].copy_from_slice(&src[j..j + 32]);
                                j += 32; k += 32;
                            } else {
                                dst[k..k + 16].copy_from_slice(&src[j..j + 16]);
                                j += 16; k += 16;
                            }
                        } else {
                            dst[k..k + 8].copy_from_slice(&src[j..j + 8]);
                            j += 8; k += 8;
                        }
                    } else if compare(&data[src[i + 3] as usize], &data[src[j] as usize]) != Ordering::Greater {
                        dst[k..k + 4].copy_from_slice(&src[i..i + 4]);
                        i += 4; k += 4;
                    } else if compare(&data[src[j + 3] as usize], &data[src[i] as usize]) == Ordering::Less {
                        dst[k..k + 4].copy_from_slice(&src[j..j + 4]);
                        j += 4; k += 4;
                    } else if compare(&data[src[i] as usize], &data[src[j] as usize]) != Ordering::Greater {
                        dst[k] = src[i]; i += 1; k += 1;
                    } else {
                        dst[k] = src[j]; j += 1; k += 1;
                    }
                }
                while i < mid && j < hi {
                    if compare(&data[src[i] as usize], &data[src[j] as usize]) != Ordering::Greater {
                        dst[k] = src[i]; i += 1;
                    } else {
                        dst[k] = src[j]; j += 1;
                    }
                    k += 1;
                }
                if i < mid { dst[k..hi].copy_from_slice(&src[i..mid]); }
                else if j < hi { dst[k..hi].copy_from_slice(&src[j..hi]); }
            }
            out += 1;
            ends[out] = hi;
            r += 2;
        }
        if r < runs {
            let lo = ends[r];
            let hi = ends[runs];
            dst[lo..hi].copy_from_slice(&src[lo..hi]);
            out += 1;
            ends[out] = hi;
        }
        runs = out;
        in_a = !in_a;
    }
    let idx = if in_a { &mut a[..n] } else { &mut b[..n] };
    for i in 0..n {
        let mut at = i;
        while idx[at] as usize != i {
            let next = idx[at] as usize;
            idx[at] = at as u16;
            data.swap(at, next);
            at = next;
        }
        idx[at] = at as u16;
    }
}

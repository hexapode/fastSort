//! Isolated specialist sort for `(by, input=10m, mem_budget=100k)`.
//! Adaptive run merging with an in-place buffer and block-partition quicksort.
//! All values stay inside the input slice; stack storage holds only bounded
//! run boundaries, partition masks, traversal frames, and bounded reference leaves.

use core::cmp::Ordering;

#[inline(never)]
fn sort_by_10m_10m_rbody<T, F>(data: &mut [T], _scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    if n < 2 || core::mem::size_of::<T>() == 0 {
        return;
    }
    let down = compare(&data[0], &data[1]) == Ordering::Greater;
    let mut end = 2;
    // Separate loops keep the direction out of the per-pair test.
    if down {
        while end < n && compare(&data[end - 1], &data[end]) == Ordering::Greater {
            end += 1;
        }
    } else {
        while end < n && compare(&data[end - 1], &data[end]) != Ordering::Greater {
            end += 1;
        }
    }
    if end == n {
        if down {
            data.reverse();
        }
        return;
    }
    // Recognize regular interleaving of whole ascending runs only after
    // verifying every adjacent pair in the proposed output order.
    if !down && n >= 4096 && n <= 524288 && n % end == 0 {
        let runs = n / end;
        if (2..=16).contains(&runs) {
            let merged = if end % 64 == 0 {
                interleave_blocked(data, end, runs, 64, compare)
            } else {
                interleave_many(data, end, runs, compare)
            };
            if merged { return; }
        }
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
        // Existing prefix values serve as placeholders; restore their order last.
        if end > 8192 {
            let buffer_len = 4096;
            let (buffer, rest) = data.split_at_mut(buffer_len);
            merge_buffered(rest, end - buffer_len, buffer, compare);
            pdqsort_by(buffer, compare);
            merge_runs(data, buffer_len, compare);
        } else {
            merge_runs(data, end, compare);
        }
        return;
    }
    // For a few natural runs, reserve existing input elements as placeholders.
    // A buffered merge permutes those placeholders but restores their multiset
    // to the prefix. Sort and merge that prefix only after the remaining runs.
    if n > 1024 {
        let buffer_len = 4096.min(n / 2);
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
        if inversions <= 16 {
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
    if partly_ordered {
        if extract_disorder(data, compare) { return; }
        ordered_pdqsort_by(data, compare);
    } else {
        b1_pdqsort_by(data, compare);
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
    let len = r - l;
    let mut mask = 0u64;
    for i in 0..len {
        mask |= ((compare(&tail[start + i], pivot) == Ordering::Less) as u64) << i;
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
    if len <= 32 {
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
            if slen <= 32 {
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

#[inline(always)]
fn plain_insertion_sort_by<T, F>(v: &mut [T], compare: &mut F)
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
fn ordered_pdqsort_by<T, F>(v: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = v.len();
    if len <= 24 {
        plain_insertion_sort_by(v, compare);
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
                plain_insertion_sort_by(&mut v[lo..hi], compare);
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
    if n <= 16 { insertion_sort_by(v, compare); return; }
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

// Keep an ordered prefix with bounded backtracking, then sort and merge rejects.
#[inline(never)]
fn extract_disorder<T, F: FnMut(&T, &T) -> Ordering>(data: &mut [T], compare: &mut F) -> bool {
    let n = data.len();
    let mut kept = 0usize;
    for i in 0..n {
        let mut at = kept;
        let mut fits = true;
        while at != 0 && compare(&data[at - 1], &data[i]) == Ordering::Greater {
            if kept - at == 8 { fits = false; break; }
            at -= 1;
        }
        if fits {
            data.swap(at, i);
            kept = at + 1;
        }
        // Every swap preserves all values, so an aborted attempt can sort normally.
        if i + 1 - kept > n / 4 { return false; }
    }
    if kept == n { return true; }
    ordered_pdqsort_by(&mut data[kept..], compare);
    if kept > 16384 {
        let buffer_len = 8192;
        let (buffer, rest) = data.split_at_mut(buffer_len);
        merge_buffered(rest, kept - buffer_len, buffer, compare);
        pdqsort_by(buffer, compare);
        merge_runs(data, buffer_len, compare);
    } else {
        merge_runs(data, kept, compare);
    }
    true
}

#[inline(never)]
fn interleave_many<T, F: FnMut(&T, &T) -> Ordering>(v: &mut [T], run_len: usize, runs: usize, compare: &mut F) -> bool {
    let source = |out: usize| (out % runs) * run_len + out / runs;
    let mut previous = 0;
    for out in 1..v.len() {
        let next = source(out);
        if compare(&v[previous], &v[next]) == Ordering::Greater { return false; }
        previous = next;
    }
    let mut visited = [0u64; 8192];
    for start in 0..v.len() {
        if visited[start / 64] & (1u64 << (start % 64)) != 0 { continue; }
        let mut at = start;
        loop {
            visited[at / 64] |= 1u64 << (at % 64);
            let next = source(at);
            if next == start { break; }
            v.swap(at,next);
            at = next;
        }
    }
    true
}

#[inline(never)]
fn interleave_blocked<T, F: FnMut(&T, &T) -> Ordering>(
    data: &mut [T],
    run_len: usize,
    runs: usize,
    block: usize,
    compare: &mut F,
) -> bool {
    let mut previous = 0;
    for column in 0..run_len {
        for run in 0..runs {
            let next = run * run_len + column;
            if next != 0 && compare(&data[previous], &data[next]) == Ordering::Greater {
                return false;
            }
            previous = next;
        }
    }
    let columns = run_len / block;
    let blocks = data.len() / block;
    let mut visited = [0u64; 8192];
    for start in 0..blocks {
        if visited[start / 64] & (1u64 << (start % 64)) != 0 {
            continue;
        }
        let mut at = start;
        loop {
            visited[at / 64] |= 1u64 << (at % 64);
            let next = (at % runs) * columns + at / runs;
            if next == start {
                break;
            }
            let lo = at.min(next) * block;
            let hi = at.max(next) * block;
            let (front, back) = data.split_at_mut(hi);
            front[lo..lo + block].swap_with_slice(&mut back[..block]);
            at = next;
        }
    }
    for chunk in data.chunks_exact_mut(runs * block) {
        let mut visited = [0u64; 256];
        for start in 0..chunk.len() {
            if visited[start / 64] & (1u64 << (start % 64)) != 0 {
                continue;
            }
            let mut at = start;
            loop {
                visited[at / 64] |= 1u64 << (at % 64);
                let next = (at % runs) * block + at / runs;
                if next == start {
                    break;
                }
                chunk.swap(at, next);
                at = next;
            }
        }
    }
    true
}

// General-case sort with indirect reference leaves (from by_1m_1m).



#[inline(always)]
fn b1_is_less<b1_T, F>(a: &b1_T, b: &b1_T, compare: &mut F) -> bool
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    compare(a, b) == Ordering::Less
}

#[inline(always)]
fn b1_insertion_sort_by<b1_T, F>(v: &mut [b1_T], compare: &mut F)
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && b1_is_less(&v[j], &v[j - 1], compare) {
            v.swap(j, j - 1);
            j -= 1;
        }
    }
}

#[inline(always)]
fn b1_partial_insertion_sort_by<b1_T, F>(v: &mut [b1_T], compare: &mut F) -> bool
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    const b1_MAX_STEPS: usize = 8;
    let mut steps = 0usize;
    for i in 1..v.len() {
        if b1_is_less(&v[i], &v[i - 1], compare) {
            let mut j = i;
            while j > 0 && b1_is_less(&v[j], &v[j - 1], compare) {
                v.swap(j, j - 1);
                j -= 1;
                steps += 1;
                if steps > b1_MAX_STEPS {
                    return false;
                }
            }
        }
    }
    true
}

#[inline(always)]
fn b1_heapsort_by<b1_T, F>(v: &mut [b1_T], compare: &mut F)
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    let len = v.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        b1_sift_down(v, start, len, compare);
    }
    for end in (1..len).rev() {
        v.swap(0, end);
        b1_sift_down(v, 0, end, compare);
    }
}

#[inline(always)]
fn b1_sift_down<b1_T, F>(v: &mut [b1_T], mut root: usize, end: usize, compare: &mut F)
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut child = left;
        if right < end && b1_is_less(&v[left], &v[right], compare) {
            child = right;
        }
        if !b1_is_less(&v[root], &v[child], compare) {
            break;
        }
        v.swap(root, child);
        root = child;
    }
}

#[inline(always)]
fn b1_median_index<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(
    v: &[b1_T],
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
fn b1_choose_pivot<b1_T, F>(v: &mut [b1_T], compare: &mut F)
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    let len = v.len();
    let mid = len / 2;
    let last = len - 1;
    let pivot = if len > 128 {
        let step = len / 8;
        let a = b1_median_index(v, 0, step, step * 2, compare);
        let b = b1_median_index(v, mid - step, mid, mid + step, compare);
        let c = b1_median_index(v, last - step * 2, last - step, last, compare);
        b1_median_index(v, a, b, c, compare)
    } else {
        b1_median_index(v, 0, mid, last, compare)
    };
    v.swap(0, pivot);
}

#[inline(always)]
fn b1_partition_equal<b1_T, F>(v: &mut [b1_T], compare: &mut F) -> usize
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    let mut l = 1usize;
    let mut r = v.len();
    loop {
        while l < r && !b1_is_less(&v[0], &v[l], compare) {
            l += 1;
        }
        while l < r && b1_is_less(&v[0], &v[r - 1], compare) {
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
fn b1_partition_hoare<b1_T, F>(v: &mut [b1_T], compare: &mut F) -> (usize, bool)
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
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
                let chunk: &[b1_T; 8] = chunk.try_into().unwrap();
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
                let chunk: &[b1_T; 8] = chunk.try_into().unwrap();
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
        let front: &mut [b1_T; 32] = (&mut front[l..l + 32]).try_into().unwrap();
        let back: &mut [b1_T; 32] = (&mut back[..32]).try_into().unwrap();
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
        let chunk: &[b1_T; 8] = chunk.try_into().unwrap();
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
fn b1_pdqsort_by<b1_T, F>(v: &mut [b1_T], compare: &mut F)
where
    F: FnMut(&b1_T, &b1_T) -> Ordering,
{
    let len = v.len();
    if len <= 12 {
        b1_insertion_sort_by(v, compare);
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
            >= 10;
    let mut stack = [(0usize, 0usize, 0usize, false); 128];
    let mut sp = 0usize;
    stack[sp] = (0, len, limit, false);
    sp += 1;

    while sp > 0 {
        sp -= 1;
        let (mut lo, mut hi, mut bad_allowed, mut has_pred) = stack[sp];
        loop {
            let slen = hi - lo;
            if slen <= 12 {
                b1_insertion_sort_by(&mut v[lo..hi], compare);
                break;
            }
            if bad_allowed == 0 {
                b1_heapsort_by(&mut v[lo..hi], compare);
                break;
            }
            if random
                && slen <= 1024
                && (0..8).filter(|&k| {
                    let i = lo + k * slen / 8;
                    compare(&v[i], &v[i + 1]) == Ordering::Greater
                }).count() >= 3
                && b1_indirect(&mut v[lo..hi], compare)
            {
                break;
            }

            b1_choose_pivot(&mut v[lo..hi], compare);

            if has_pred && !b1_is_less(&v[lo - 1], &v[lo], compare) {
                let p = b1_partition_equal(&mut v[lo..hi], compare);
                lo += p;
                has_pred = true;
                continue;
            }

            let (pivot_idx, already_partitioned) = b1_partition_hoare(&mut v[lo..hi], compare);
            if already_partitioned
                && b1_partial_insertion_sort_by(&mut v[lo..lo + pivot_idx], compare)
                && b1_partial_insertion_sort_by(&mut v[lo + pivot_idx + 1..hi], compare)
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
fn b1_merge_runs<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(data: &mut [b1_T], mid: usize, compare: &mut F) {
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
fn b1_merge_indices<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(
    data: &mut [b1_T],
    scratch: &mut [u8],
    ends: &mut [usize; 17],
    mut runs: usize,
    compare: &mut F,
) {
    let n = data.len();
    let (indices, spare) = scratch[..n * 8].split_at_mut(n * 4);
    runs = b1_merge_pass::<b1_T, F, true>(data, indices, spare, ends, runs, compare);
    let mut flipped = true;
    while runs > 1 {
        let (src, dst) = if flipped {
            (&mut *spare, &mut *indices)
        } else {
            (&mut *indices, &mut *spare)
        };
        runs = b1_merge_pass::<b1_T, F, false>(data, src, dst, ends, runs, compare);
        flipped = !flipped;
    }
    let indices = if flipped { spare } else { indices };
    for i in 0..n {
        let mut current = i;
        let mut next = b1_get(indices, current);
        if next == i {
            continue;
        }
        while next != i {
            data.swap(current, next);
            b1_put(indices, current, current);
            current = next;
            next = b1_get(indices, current);
        }
        b1_put(indices, current, current);
    }
}
#[inline(always)]
fn b1_get(bytes: &[u8], index: usize) -> usize {
    let offset = index * 4;
    u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}
#[inline(always)]
fn b1_put(bytes: &mut [u8], index: usize, value: usize) {
    let offset = index * 4;
    bytes[offset..offset + 4].copy_from_slice(&(value as u32).to_ne_bytes());
}

#[inline(always)]
fn b1_sample_sort<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(
    all: &mut [b1_T],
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
            b1_pdqsort_by(data, compare);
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
        let tree: [&b1_T; 31] = core::array::from_fn(|i| {
            let level = (usize::BITS - 1 - (i + 1).leading_zeros()) as usize;
            let pos = i + 1 - (1usize << level);
            &data[sample[(((2 * pos + 1) * 32) >> level) - 1]]
        });
        // Stable distribution helps when each sampled bucket is already partly
        // ordered. A bounded probe selects it without inspecting b1_T's contents.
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
                b1_pdqsort_by(data, compare);
                continue;
            }
        }
        // Classification and index scatter finish before any b1_T is moved.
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
            b1_pdqsort_by(data, compare);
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
            b1_put(indices, offsets[b], i);
            offsets[b] += 1;
        }
        for i in 0..n {
            let mut current = i;
            let mut next = b1_get(indices, current);
            if next == i {
                continue;
            }
            while next != i {
                data.swap(current, next);
                b1_put(indices, current, current);
                current = next;
                next = b1_get(indices, current);
            }
            b1_put(indices, current, current);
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
fn b1_merge_pass<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering, const b1_INITIAL: bool>(
    data: &[b1_T],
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
            let left = if b1_INITIAL { a } else { b1_get(src, a) };
            let right = if b1_INITIAL { b } else { b1_get(src, b) };
            let take_right = compare(&data[right], &data[left]) == Ordering::Less;
            b1_put(dst, out, if take_right { right } else { left });
            a += (!take_right) as usize;
            b += take_right as usize;
            out += 1;
        }
        if b1_INITIAL {
            for index in a..mid {
                b1_put(dst, out, index);
                out += 1;
            }
            for index in b..hi {
                b1_put(dst, out, index);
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
        if b1_INITIAL {
            for index in lo..n {
                b1_put(dst, index, index);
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
fn b1_merge_buffered<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(
    data: &mut [b1_T],
    mid: usize,
    buffer: &mut [b1_T],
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

// A single u16 index buffer fits the 100 KiB budget at 32,768 records. Apply each
// pair's completed permutation before moving to the next merge level.
#[inline(always)]
fn b1_merge_compact_pairs<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(
    data: &mut [b1_T],
    scratch: &mut [u8],
    ends: &mut [usize; 17],
    mut runs: usize,
    compare: &mut F,
) {
    let n = data.len();
    while runs > 1 {
        let mut out = 0;
        let mut r = 0;
        let mut lo = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            let len = hi - lo;
            let indices = &mut scratch[..len * 2];
            let (mut a, mut b, mut dest) = (lo, mid, 0);
            while a < mid && b < hi {
                let take_left = compare(&data[a], &data[b]) != Ordering::Greater;
                b1_write16(indices, dest, if take_left { a - lo } else { b - lo });
                a += take_left as usize;
                b += (!take_left) as usize;
                dest += 1;
            }
            while a < mid {
                b1_write16(indices, dest, a - lo);
                a += 1;
                dest += 1;
            }
            while b < hi {
                b1_write16(indices, dest, b - lo);
                b += 1;
                dest += 1;
            }
            let values = &mut data[lo..hi];
            for i in 0..len {
                let mut current = i;
                let mut next = b1_read16(indices, current);
                while next != i {
                    values.swap(current, next);
                    b1_write16(indices, current, current);
                    current = next;
                    next = b1_read16(indices, current);
                }
                b1_write16(indices, current, current);
            }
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
}
#[inline(always)]
fn b1_read16(bytes: &[u8], index: usize) -> usize {
    let offset = index * 2;
    u16::from_ne_bytes(bytes[offset..offset + 2].try_into().unwrap()) as usize
}
#[inline(always)]
fn b1_write16(bytes: &mut [u8], index: usize, value: usize) {
    let offset = index * 2;
    bytes[offset..offset + 2].copy_from_slice(&(value as u16).to_ne_bytes());
}

// Keep one u16 index array plus a buffer for the shorter half of a merge.
// Three bytes per input element suffice, including the final permutation.
#[inline(always)]
fn b1_merge_compact<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(
    data: &mut [b1_T],
    scratch: &mut [u8],
    ends: &mut [usize; 17],
    mut runs: usize,
    compare: &mut F,
) {
    let n = data.len();
    if runs == 2 || scratch.len() / 3 < n {
        b1_merge_compact_pairs(data, scratch, ends, runs, compare);
        return;
    }
    let (indices, spare) = scratch.split_at_mut(n * 2);
    for i in 0..n {
        b1_write16(indices, i, i);
    }
    while runs > 1 {
        let (mut out, mut r, mut lo) = (0, 0, 0);
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            if mid - lo <= hi - mid {
                let len = mid - lo;
                spare[..len * 2].copy_from_slice(&indices[lo * 2..mid * 2]);
                let (mut a, mut b, mut dest) = (0, mid, lo);
                while a < len && b < hi {
                    let x = b1_read16(spare, a);
                    let y = b1_read16(indices, b);
                    if compare(&data[x], &data[y]) != Ordering::Greater {
                        b1_write16(indices, dest, x);
                        a += 1;
                    } else {
                        b1_write16(indices, dest, y);
                        b += 1;
                    }
                    dest += 1;
                }
                while a < len {
                    b1_write16(indices, dest, b1_read16(spare, a));
                    a += 1;
                    dest += 1;
                }
            } else {
                let len = hi - mid;
                spare[..len * 2].copy_from_slice(&indices[mid * 2..hi * 2]);
                let (mut a, mut b, mut dest) = (mid, len, hi);
                while a > lo && b > 0 {
                    let x = b1_read16(indices, a - 1);
                    let y = b1_read16(spare, b - 1);
                    dest -= 1;
                    if compare(&data[x], &data[y]) == Ordering::Greater {
                        b1_write16(indices, dest, x);
                        a -= 1;
                    } else {
                        b1_write16(indices, dest, y);
                        b -= 1;
                    }
                }
                while b > 0 {
                    b -= 1;
                    dest -= 1;
                    b1_write16(indices, dest, b1_read16(spare, b));
                }
            }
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
    for i in 0..n {
        let mut current = i;
        let mut next = b1_read16(indices, current);
        if next == i {
            continue;
        }
        while next != i {
            data.swap(current, next);
            b1_write16(indices, current, current);
            current = next;
            next = b1_read16(indices, current);
        }
        b1_write16(indices, current, current);
    }
}

#[inline(never)]
fn b1_order_refs<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(refs: &mut [&b1_T; 16], n: usize, compare: &mut F) {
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
fn b1_indirect<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(data: &mut [b1_T], compare: &mut F) -> bool {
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
            b1_order_refs(&mut small, len, compare);
            part.copy_from_slice(&small[..len]);
            continue;
        }
        if depth >= 40 { return false; }
        let mid = len / 2;
        if len >= 64 {
            let st = len / 8;
            let a = b1_med3r(part, 0, st, 2 * st, compare);
            let b = b1_med3r(part, mid - st, mid, mid + st, compare);
            let c = b1_med3r(part, len - 1 - 2 * st, len - 1 - st, len - 1, compare);
            let m = b1_med3r(part, a, b, c, compare);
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
        *dst = ((value as *const b1_T as usize - base) / core::mem::size_of::<b1_T>()) as u16;
    }
    b1_apply_indices(data, &mut indices);
    true
}

// Each destination names one original position. Mark visited entries as
// fixed points while walking the disjoint cycles with safe swaps.
#[inline(always)]
fn b1_apply_indices<b1_T>(data: &mut [b1_T], indices: &mut [u16; 1024]) {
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
fn b1_med3r<b1_T, F: FnMut(&b1_T, &b1_T) -> Ordering>(p: &[&b1_T], a: usize, b: usize, c: usize, compare: &mut F) -> usize {
    let ab = compare(p[a], p[b]) == Ordering::Less;
    let ac = compare(p[a], p[c]) == Ordering::Less;
    let bc = compare(p[b], p[c]) == Ordering::Less;
    if ab == ac {
        if ab == bc { b } else { c }
    } else {
        a
    }
}

#[inline(never)]
pub fn sort_by_10m_10m<T, F>(data: &mut [T], scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    if reverse_if_descending_by(data, compare) {
        return;
    }
    sort_by_10m_10m_rbody(data, scratch, compare);
}

/// Non-ascending inputs are reversed in a single pass that checks order while
/// swapping from both ends; any out-of-order pair undoes swaps and returns false.
#[inline(never)]
fn reverse_if_descending_by<T, F>(data: &mut [T], compare: &mut F) -> bool
where
    F: FnMut(&T, &T) -> Ordering,
{
    let n = data.len();
    if n < 65536
        || compare(&data[0], &data[1]) == Ordering::Less
        || compare(&data[n - 2], &data[n - 1]) == Ordering::Less
        || compare(&data[0], &data[n - 1]) == Ordering::Less
    {
        return false;
    }
    let (mut i, mut j) = (0usize, n - 1);
    while i < j {
        if compare(&data[i], &data[i + 1]) == Ordering::Less
            || compare(&data[j - 1], &data[j]) == Ordering::Less
        {
            let (mut p, mut q) = (0usize, n - 1);
            while p < i {
                data.swap(p, q);
                p += 1;
                q -= 1;
            }
            return false;
        }
        data.swap(i, j);
        i += 1;
        j -= 1;
    }
    true
}

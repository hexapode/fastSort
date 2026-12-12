//! Isolated specialist sort for `(by, input=10m, mem_budget=100k)`.
//! Adaptive run merging with an in-place buffer and block-partition quicksort.
//! All values stay inside the input slice; stack storage holds only bounded
//! run boundaries, partition masks, traversal frames, and bounded reference leaves.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_by_10m_100k<T, F>(data: &mut [T], _scratch: &mut [u8], compare: &mut F)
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

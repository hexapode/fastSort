//! Isolated specialist sort for `(float, input=100m, mem_budget=100m)`.
//! Adaptive total-order float sorting: bounded counting and insertion probes,
//! natural-run merging, then six 11-bit radix passes using caller scratch.
//! Every path preserves the original float bit patterns and allocates no heap.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_float_100m_100m(data: &mut [f64], scratch: &mut [u8]) {
    if data.len() < 2 {
        return;
    }
    if data
        .windows(2)
        .all(|p| p[0].total_cmp(&p[1]) != Ordering::Greater)
    {
        return;
    }
    if data
        .windows(2)
        .all(|p| p[0].total_cmp(&p[1]) != Ordering::Less)
    {
        data.reverse();
        return;
    }
    let n = data.len();
    if n <= 256 || n > u32::MAX as usize || scratch.len() / 8 < n {
        introsort(data);
        return;
    }
    if n >= 4096 && count_small_alphabet(data) {
        return;
    }
    if data[..32]
        .windows(2)
        .all(|p| p[0].total_cmp(&p[1]) != Ordering::Greater)
        && partial_insertion(data, n / 2)
    {
        return;
    }
    if natural_merge(data, &mut scratch[..n * 8]) {
        return;
    }
    // Convert once to an unsigned total-order key; all radix passes move only
    // those bits. No floating-point operation touches the encoded values.
    let scratch = &mut scratch[..n * 8];
    let first = sortable(data[0].to_bits());
    let mut different = 0u64;
    for value in data.iter_mut() {
        let key = sortable(value.to_bits());
        different |= key ^ first;
        *value = f64::from_bits(key);
    }
    let mut in_scratch = false;
    for shift in (0..64).step_by(11) {
        if (different >> shift) & 2047 == 0 {
            continue;
        }
        let mut counts = [0u32; 2048];
        if in_scratch {
            for bytes in scratch.chunks_exact(8) {
                let key = u64::from_ne_bytes(bytes.try_into().unwrap());
                counts[((key >> shift) & 2047) as usize] += 1;
            }
        } else {
            for value in data.iter() {
                counts[((value.to_bits() >> shift) & 2047) as usize] += 1;
            }
        }
        let mut sum = 0;
        for count in counts.iter_mut() {
            let next = sum + *count;
            *count = sum;
            sum = next;
        }
        if in_scratch {
            for bytes in scratch.chunks_exact(8) {
                let key = u64::from_ne_bytes(bytes.try_into().unwrap());
                let bucket = ((key >> shift) & 2047) as usize;
                data[counts[bucket] as usize] = f64::from_bits(key);
                counts[bucket] += 1;
            }
        } else {
            for value in data.iter() {
                let key = value.to_bits();
                let bucket = ((key >> shift) & 2047) as usize;
                let offset = counts[bucket] as usize * 8;
                scratch[offset..offset + 8].copy_from_slice(&key.to_ne_bytes());
                counts[bucket] += 1;
            }
        }
        in_scratch = !in_scratch;
    }
    if in_scratch {
        for (value, bytes) in data.iter_mut().zip(scratch.chunks_exact(8)) {
            *value = f64::from_bits(unsortable(u64::from_ne_bytes(bytes.try_into().unwrap())));
        }
    } else {
        for value in data.iter_mut() {
            *value = f64::from_bits(unsortable(value.to_bits()));
        }
    }
}

#[inline(always)]
fn sortable(bits: u64) -> u64 {
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn unsortable(key: u64) -> u64 {
    key ^ (((key >> 63).wrapping_sub(1)) | (1u64 << 63))
}

#[inline(always)]
fn cmp_elem(a: &f64, b: &f64) -> Ordering {
    a.total_cmp(b)
}

fn insertion_sort(data: &mut [f64]) {
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort(data: &mut [f64]) {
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

fn sift_down(data: &mut [f64], mut root: usize, end: usize) {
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

fn introsort(data: &mut [f64]) {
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

fn partition_3way(slice: &mut [f64]) -> (usize, usize) {
    let len = slice.len();
    let mid = len / 2;
    let last = len - 1;
    if cmp_elem(&slice[mid], &slice[0]) == Ordering::Less {
        slice.swap(0, mid);
    }
    if cmp_elem(&slice[last], &slice[0]) == Ordering::Less {
        slice.swap(0, last);
    }
    if cmp_elem(&slice[last], &slice[mid]) == Ordering::Less {
        slice.swap(mid, last);
    }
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
fn hash(key: u64) -> usize {
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize
}

#[inline(always)]
fn count_small_alphabet(data: &mut [f64]) -> bool {
    // The caller bounds n by u32::MAX. Exceeding either dictionary capacity or
    // the probe limit aborts before any input is changed.
    let mut keys = [0u64; 8192];
    let mut counts = [0u32; 8192];
    let mut ordered = [0u64; 4096];
    let mut distinct = 0;
    for value in data.iter() {
        let key = sortable(value.to_bits());
        let mut slot = hash(key);
        let mut probes = 0;
        while counts[slot] != 0 && keys[slot] != key {
            probes += 1;
            if probes > 64 {
                return false;
            }
            slot = (slot + 1) & 8191;
        }
        if counts[slot] == 0 {
            if distinct == ordered.len() {
                return false;
            }
            keys[slot] = key;
            ordered[distinct] = key;
            distinct += 1;
        }
        counts[slot] += 1;
    }
    for i in 1..distinct {
        let key = ordered[i];
        let mut j = i;
        while j > 0 && key < ordered[j - 1] {
            ordered[j] = ordered[j - 1];
            j -= 1;
        }
        ordered[j] = key;
    }
    let mut offset = 0;
    for &key in &ordered[..distinct] {
        let mut slot = hash(key);
        while keys[slot] != key {
            slot = (slot + 1) & 8191;
        }
        let end = offset + counts[slot] as usize;
        data[offset..end].fill(f64::from_bits(unsortable(key)));
        offset = end;
    }
    true
}

#[inline(always)]
fn partial_insertion(data: &mut [f64], budget: usize) -> bool {
    // Finish each insertion before checking the budget, preserving the input
    // multiset if the radix fallback is needed. At most one extra run is moved.
    let mut moves = 0;
    for i in 1..data.len() {
        let value = data[i];
        let key = sortable(value.to_bits());
        let mut j = i;
        while j > 0 && key < sortable(data[j - 1].to_bits()) {
            data[j] = data[j - 1];
            j -= 1;
            moves += 1;
        }
        data[j] = value;
        if moves > budget {
            return false;
        }
    }
    true
}

#[inline(always)]
fn natural_merge(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    // More than sixteen runs uses radix instead. Reversing detected descending
    // runs is safe even on abort: it changes only the permutation of the input.
    let mut ends = [0usize; 17];
    let mut runs = 0;
    let mut start = 0;
    while start < n {
        if runs == 16 {
            return false;
        }
        let mut end = start + 1;
        if end < n {
            let down = data[end - 1].total_cmp(&data[end]) == Ordering::Greater;
            end += 1;
            while end < n && (data[end - 1].total_cmp(&data[end]) == Ordering::Greater) == down {
                end += 1;
            }
            if down {
                data[start..end].reverse();
            }
        }
        runs += 1;
        ends[runs] = end;
        start = end;
    }
    let mut in_scratch = false;
    while runs > 1 {
        runs = if in_scratch {
            merge_pass(
                &mut ends,
                runs,
                |i| u64::from_ne_bytes(scratch[i * 8..i * 8 + 8].try_into().unwrap()),
                |i, bits| data[i] = f64::from_bits(bits),
            )
        } else {
            merge_pass(
                &mut ends,
                runs,
                |i| data[i].to_bits(),
                |i, bits| scratch[i * 8..i * 8 + 8].copy_from_slice(&bits.to_ne_bytes()),
            )
        };
        in_scratch = !in_scratch;
    }
    if in_scratch {
        for (value, bytes) in data.iter_mut().zip(scratch.chunks_exact(8)) {
            *value = f64::from_bits(u64::from_ne_bytes(bytes.try_into().unwrap()));
        }
    }
    true
}

#[inline(always)]
fn merge_pass<R: Fn(usize) -> u64, W: FnMut(usize, u64)>(
    ends: &mut [usize; 17],
    runs: usize,
    read: R,
    mut write: W,
) -> usize {
    let mut next_runs = 0;
    let mut run = 0;
    let mut start = 0;
    while run + 1 < runs {
        let mid = ends[run + 1];
        let end = ends[run + 2];
        let mut a = start;
        let mut b = mid;
        let mut out = start;
        while a < mid && b < end {
            let x = read(a);
            let y = read(b);
            let take_right = sortable(y) < sortable(x);
            write(out, if take_right { y } else { x });
            a += (!take_right) as usize;
            b += take_right as usize;
            out += 1;
        }
        while a < mid {
            write(out, read(a));
            a += 1;
            out += 1;
        }
        while b < end {
            write(out, read(b));
            b += 1;
            out += 1;
        }
        next_runs += 1;
        ends[next_runs] = end;
        run += 2;
        start = end;
    }
    if run < runs {
        let end = ends[runs];
        for i in start..end {
            write(i, read(i));
        }
        next_runs += 1;
        ends[next_runs] = end;
    }
    next_runs
}

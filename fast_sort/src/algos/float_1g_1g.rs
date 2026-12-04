//! Isolated specialist sort for `(float, input=1g, mem_budget=1g)`.
//! Adaptive total-order float sorting: bounded counting and insertion probes,
//! natural-run merging, then five 13-bit radix passes using caller scratch.
//! Every path preserves the original float bit patterns and allocates no heap.

use core::cmp::Ordering;

#[inline(never)]
pub fn sort_float_1g_1g(data: &mut [f64], scratch: &mut [u8]) {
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
    if n >= 4096 {
        let counted = if scratch.len() >= 32768 * 12 + 24576 * 2 {
            if sampled_small_alphabet(data) && count_small_alphabet(data) {
                true
            } else {
                count_scratch_alphabet(data, scratch)
            }
        } else {
            count_small_alphabet(data)
        };
        if counted {
            return;
        }
    }
    if (data[..32]
        .windows(2)
        .all(|p| p[0].total_cmp(&p[1]) != Ordering::Greater)
        || sampled_nearly_sorted(data))
        && partial_insertion(data, n / 2)
    {
        return;
    }
    if natural_merge(data, &mut scratch[..n * 8]) {
        return;
    }
    radix_sort(data, scratch);
}

#[inline(never)]
fn radix_sort(data: &mut [f64], scratch: &mut [u8]) {
    let n = data.len();
    // Convert once to an unsigned total-order key; all radix passes move only
    // those bits. No floating-point operation touches the encoded values.
    let scratch = &mut scratch[..n * 8];
    let first = sortable(data[0].to_bits());
    let mut different = 0u64;
    let mut histograms = [[0u32; 8192]; 5];
    for value in data.iter_mut() {
        let key = sortable(value.to_bits());
        different |= key ^ first;
        histograms[0][((key >> 0) & 8191) as usize] += 1;
        histograms[1][((key >> 13) & 8191) as usize] += 1;
        histograms[2][((key >> 26) & 8191) as usize] += 1;
        histograms[3][((key >> 39) & 8191) as usize] += 1;
        histograms[4][((key >> 52) & 8191) as usize] += 1;
        *value = f64::from_bits(key);
    }
    let mut in_scratch = false;
    for pass in 0..5 {
        let shift = pass * 13;
        if (different >> shift) & 8191 == 0 {
            continue;
        }
        let counts = &mut histograms[pass];
        let mut sum = 0;
        for count in counts.iter_mut() {
            let next = sum + *count;
            *count = sum;
            sum = next;
        }
        if in_scratch {
            for bytes in scratch.chunks_exact(8) {
                let key = u64::from_ne_bytes(bytes.try_into().unwrap());
                let bucket = ((key >> shift) & 8191) as usize;
                data[counts[bucket] as usize] = f64::from_bits(key);
                counts[bucket] += 1;
            }
        } else {
            for value in data.iter() {
                let key = value.to_bits();
                let bucket = ((key >> shift) & 8191) as usize;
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
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 50) as usize
}

#[inline(never)]
fn count_small_alphabet(data: &mut [f64]) -> bool {
    // The caller bounds n by u32::MAX. Exceeding either dictionary capacity or
    // the probe limit aborts before any input is changed.
    let mut keys = [0u64; 16384];
    let mut counts = [0u32; 16384];
    let mut ordered = [0u16; 12288];
    let mut distinct = 0;
    for value in data.iter() {
        let key = sortable(value.to_bits());
        let mut slot = hash(key);
        let mut probes = 0;
        while counts[slot] != 0 && keys[slot] != key {
            probes += 1;
            if probes > 256 {
                return false;
            }
            slot = (slot + 1) & 16383;
        }
        if counts[slot] == 0 {
            if distinct == ordered.len() {
                return false;
            }
            keys[slot] = key;
            ordered[distinct] = slot as u16;
            distinct += 1;
        }
        counts[slot] += 1;
    }
    for i in 1..distinct {
        let key = ordered[i];
        let mut j = i;
        while j > 0 && keys[key as usize] < keys[ordered[j - 1] as usize] {
            ordered[j] = ordered[j - 1];
            j -= 1;
        }
        ordered[j] = key;
    }
    let mut offset = 0;
    for &slot in &ordered[..distinct] {
        let slot = slot as usize;
        let key = keys[slot];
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

#[inline(always)]
fn sampled_nearly_sorted(data: &[f64]) -> bool {
    // Sampling only selects a bounded repair attempt; every element is checked
    // by partial_insertion and the normal radix fallback remains available.
    let stride = (data.len() - 1) / 256;
    let mut inversions = 0;
    for sample in 0..256 {
        let i = 1 + sample * stride;
        if data[i - 1].total_cmp(&data[i]) == Ordering::Greater {
            inversions += 1;
            if inversions > 16 {
                return false;
            }
        }
    }
    true
}

// Larger alphabets use caller scratch instead of expanding the fixed stack.
// A failed probe leaves the input unchanged for the normal sorting paths.
#[inline(never)]
fn count_scratch_alphabet(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let (keys, rest) = scratch.split_at_mut(32768 * 8);
    let (counts, rest) = rest.split_at_mut(32768 * 4);
    let ordered = &mut rest[..24576 * 2];
    counts.fill(0);
    let mut distinct = 0;
    let mut chunks = data.chunks_exact(4);
    for values in &mut chunks {
        let batch: [u64; 4] = core::array::from_fn(|i| sortable(values[i].to_bits()));
        let slots = batch.map(dictionary_hash);
        // Probe independent buckets before consuming any result. Existing key
        // matches stay valid because dictionary entries are never replaced.
        let matched: [bool; 4] = core::array::from_fn(|i| {
            dictionary_count(counts, slots[i]) != 0 && dictionary_key(keys, slots[i]) == batch[i]
        });
        for i in 0..4 {
            if matched[i] {
                // Reload after earlier lanes: repeated keys must count once
                // for every occurrence, including duplicates within a batch.
                let count = dictionary_count(counts, slots[i]);
                counts[slots[i] * 4..slots[i] * 4 + 4].copy_from_slice(&(count + 1).to_ne_bytes());
            } else if !dictionary_insert(batch[i], keys, counts, ordered, &mut distinct) {
                return false;
            }
        }
    }
    for value in chunks.remainder() {
        if !dictionary_insert(
            sortable(value.to_bits()),
            keys,
            counts,
            ordered,
            &mut distinct,
        ) {
            return false;
        }
    }
    // Sort the compact slot list in O(k log k), independent of input length.
    let ordered = &mut ordered[..distinct * 2];
    for root in (0..distinct / 2).rev() {
        dictionary_sift(ordered, keys, root, distinct);
    }
    for end in (1..distinct).rev() {
        dictionary_swap(ordered, 0, end);
        dictionary_sift(ordered, keys, 0, end);
    }
    let mut offset = 0;
    for i in 0..distinct {
        let slot = dictionary_index(ordered, i);
        let end = offset + dictionary_count(counts, slot) as usize;
        data[offset..end].fill(f64::from_bits(unsortable(dictionary_key(keys, slot))));
        offset = end;
    }
    true
}
#[inline(always)]
fn dictionary_key(keys: &[u8], slot: usize) -> u64 {
    u64::from_ne_bytes(keys[slot * 8..slot * 8 + 8].try_into().unwrap())
}
#[inline(always)]
fn dictionary_count(counts: &[u8], slot: usize) -> u32 {
    u32::from_ne_bytes(counts[slot * 4..slot * 4 + 4].try_into().unwrap())
}
#[inline(always)]
fn dictionary_index(ordered: &[u8], i: usize) -> usize {
    u16::from_ne_bytes([ordered[i * 2], ordered[i * 2 + 1]]) as usize
}
#[inline(always)]
fn dictionary_put_index(ordered: &mut [u8], i: usize, value: usize) {
    ordered[i * 2..i * 2 + 2].copy_from_slice(&(value as u16).to_ne_bytes());
}
#[inline(always)]
fn dictionary_swap(ordered: &mut [u8], a: usize, b: usize) {
    let x = dictionary_index(ordered, a);
    let y = dictionary_index(ordered, b);
    dictionary_put_index(ordered, a, y);
    dictionary_put_index(ordered, b, x);
}
fn dictionary_sift(ordered: &mut [u8], keys: &[u8], mut root: usize, end: usize) {
    while root < end / 2 {
        let mut child = root * 2 + 1;
        if child + 1 < end
            && dictionary_key(keys, dictionary_index(ordered, child))
                < dictionary_key(keys, dictionary_index(ordered, child + 1))
        {
            child += 1;
        }
        if dictionary_key(keys, dictionary_index(ordered, root))
            >= dictionary_key(keys, dictionary_index(ordered, child))
        {
            break;
        }
        dictionary_swap(ordered, root, child);
        root = child;
    }
}

#[inline(always)]
fn dictionary_hash(key: u64) -> usize {
    ((key ^ (key >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 49) as usize
}
#[inline(always)]
fn dictionary_insert(
    key: u64,
    keys: &mut [u8],
    counts: &mut [u8],
    ordered: &mut [u8],
    distinct: &mut usize,
) -> bool {
    let mut slot = dictionary_hash(key);
    let mut probes = 0;
    let mut count = dictionary_count(counts, slot);
    while count != 0 && dictionary_key(keys, slot) != key {
        probes += 1;
        if probes > 256 {
            return false;
        }
        slot = (slot + 1) & 32767;
        count = dictionary_count(counts, slot);
    }
    if count == 0 {
        if *distinct == 24576 {
            return false;
        }
        keys[slot * 8..slot * 8 + 8].copy_from_slice(&key.to_ne_bytes());
        dictionary_put_index(ordered, *distinct, slot);
        *distinct += 1;
    }
    counts[slot * 4..slot * 4 + 4].copy_from_slice(&(count + 1).to_ne_bytes());
    true
}
#[inline(always)]
fn sampled_small_alphabet(data: &[f64]) -> bool {
    let mut keys = [0u64; 32];
    let mut used = 0;
    for value in &data[..data.len().min(64)] {
        let key = value.to_bits();
        if keys[..used].contains(&key) {
            continue;
        }
        if used == keys.len() {
            return false;
        }
        keys[used] = key;
        used += 1;
    }
    true
}

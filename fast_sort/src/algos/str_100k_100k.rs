//! Stable MSD radix partitioning with a bounded buffer of string references.
#[inline(never)]
pub fn sort_str_100k_100k(data: &mut [&str], scratch: &mut [u8]) {
    if data.len() > 2048 { fallback_sort(data, scratch); return; }
    if data.len() < 2 { return; }
    let mut buffer = [""; 2048];
    let mut digits = [0u8; 2048];
    let mut pending = [(0usize, 0usize, 0usize); 128];
    pending[0] = (0, data.len(), 0);
    let mut used = 1;
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth) = pending[used];
        let slice = &mut data[lo..hi];
        if slice.len() <= 32 { insertion(slice, depth); continue; }
        let initial_depth = depth;
        depth = common_prefix(&slice[..slice.len().min(16)], initial_depth);
        let mut counts = [0u16; 257];
        let (minimum, maximum) = match prefix_histogram(slice, initial_depth, depth, true, &mut counts, &mut digits) {
            Some(bounds) => bounds,
            None => {
                depth = common_prefix(slice, initial_depth);
                counts.fill(0);
                prefix_histogram(slice, initial_depth, depth, false, &mut counts, &mut digits).unwrap()
            }
        };
        if counts[0] as usize == slice.len() { continue; }
        let mut ends = [0u16; 257];
        let mut sum = 0;
        for b in minimum..=maximum { ends[b] = sum; sum += counts[b]; }
        for (&value, &cached) in slice.iter().zip(digits.iter()) {
            let b = cached as usize;
            buffer[ends[b] as usize] = value;
            ends[b] += 1;
        }
        slice.copy_from_slice(&buffer[..slice.len()]);
        for b in minimum.max(1)..=maximum {
            if counts[b] > 1 {
                if used == pending.len() { fallback_sort(data, scratch); return; }
                pending[used] = (lo + (ends[b] - counts[b]) as usize, lo + ends[b] as usize, depth + 1);
                used += 1;
            }
        }
    }
}

#[inline(never)]
fn fallback_sort(data: &mut [&str], scratch: &mut [u8]) {
    if data.len() < 2 {
        return;
    }
    if data.len() <= 32 {
        insertion(data, 0);
        return;
    }
    if data.windows(2).all(|p| p[0] <= p[1]) {
        return;
    }
    if data.windows(2).all(|p| p[0] >= p[1]) {
        data.reverse();
        return;
    }
    // Pending buckets use a fixed stack. Overflow falls back to heapsort rather
    // than dropping work or recursing with data-dependent stack consumption.
    // The 1600-string target needs at most 48 pending non-small buckets.
    // Extra capacity serves larger caller inputs, with heapsort on overflow.
    let mut stack = [(0usize, 0usize, 0usize); 64];
    let mut used = 1;
    stack[0] = (0, data.len(), 0);
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth) = stack[used];
        let slice = &mut data[lo..hi];
        if slice.len() <= 32 {
            insertion(slice, depth);
            continue;
        }

        // Skip a common run of bytes in one scan instead of one radix pass per byte.
        let first = slice[0].as_bytes();
        let mut common = first.len();
        for value in &slice[1..] {
            let bytes = value.as_bytes();
            common = common.min(bytes.len());
            let mut offset = depth;
            while offset + 8 <= common && first[offset..offset + 8] == bytes[offset..offset + 8] {
                offset += 8;
            }
            while offset < common && first[offset] == bytes[offset] {
                offset += 1;
            }
            common = offset;
            if common == depth {
                break;
            }
        }
        depth = common;
        let mut ends = [0usize; 257];
        let mut minimum = 256;
        let mut maximum = 0;
        for value in slice.iter() {
            let bucket = digit(value, depth);
            ends[bucket] += 1;
            minimum = minimum.min(bucket);
            maximum = maximum.max(bucket);
        }
        if ends[0] == slice.len() {
            continue;
        }
        let mut next = [0usize; 257];
        let mut sum = 0;
        for bucket in minimum..=maximum {
            next[bucket] = sum;
            sum += ends[bucket];
            ends[bucket] = sum;
        }
        if slice.len() <= 256 && scratch.len() >= slice.len() {
            for (i, &value) in slice.iter().enumerate() {
                let bucket = digit(value, depth);
                scratch[i] = next[bucket] as u8;
                next[bucket] += 1;
            }
            for i in 0..slice.len() {
                let mut dest = scratch[i] as usize;
                if dest != i {
                    let mut value = slice[i];
                    scratch[i] = i as u8;
                    while dest != i {
                        value = core::mem::replace(&mut slice[dest], value);
                        let next = scratch[dest] as usize;
                        scratch[dest] = dest as u8;
                        dest = next;
                    }
                    slice[i] = value;
                }
            }
        } else {
            for bucket in minimum..=maximum {
                // Four independent cycles overlap the pointer reads in large buckets.
                // Reserve their source slots first; every returning value belongs to
                // this bucket, while all other writes advance a destination cursor.
                if slice.len() >= 4096 {
                    while ends[bucket] - next[bucket] >= 4 {
                        let base = next[bucket];
                        let mut values = [
                            slice[base],
                            slice[base + 1],
                            slice[base + 2],
                            slice[base + 3],
                        ];
                        let mut destinations = [
                            digit(values[0], depth),
                            digit(values[1], depth),
                            digit(values[2], depth),
                            digit(values[3], depth),
                        ];
                        next[bucket] += 4;
                        while destinations.iter().any(|&d| d != bucket) {
                            for lane in 0..4 {
                                let dest = destinations[lane];
                                if dest != bucket {
                                    values[lane] =
                                        core::mem::replace(&mut slice[next[dest]], values[lane]);
                                    next[dest] += 1;
                                    destinations[lane] = digit(values[lane], depth);
                                }
                            }
                        }
                        slice[base..base + 4].copy_from_slice(&values);
                    }
                }
                while next[bucket] < ends[bucket] {
                    let index = next[bucket];
                    let mut value = slice[index];
                    let mut destination = digit(value, depth);
                    if destination != bucket {
                        // Carry the displaced reference through the cycle: each
                        // destination is written once instead of swapping through
                        // the source slot on every hop.
                        while destination != bucket {
                            value = core::mem::replace(&mut slice[next[destination]], value);
                            next[destination] += 1;
                            destination = digit(value, depth);
                        }
                        slice[index] = value;
                    }
                    next[bucket] += 1;
                }
            }
        }
        for bucket in minimum.max(1)..=maximum {
            let start = if bucket == minimum {
                0
            } else {
                ends[bucket - 1]
            };
            let end = ends[bucket];
            if end - start <= 1 {
                continue;
            }
            if end - start <= 32 {
                insertion(&mut slice[start..end], depth + 1);
            } else if used < stack.len() {
                stack[used] = (lo + start, lo + end, depth + 1);
                used += 1;
            } else {
                heapsort(&mut slice[start..end]);
            }
        }
    }
}

#[inline(always)]
fn digit(value: &str, depth: usize) -> usize {
    // End-of-string sorts before every byte, including embedded NUL bytes.
    value.as_bytes().get(depth).map_or(0, |&b| b as usize + 1)
}

#[inline(always)]
fn insertion(data: &mut [&str], depth: usize) {
    let mut keys = [0u64; 32];
    for (i, value) in data.iter().enumerate() {
        let bytes = &value.as_bytes()[depth..];
        keys[i] = if bytes.len() >= 8 {
            u64::from_be_bytes(bytes[..8].try_into().unwrap())
        } else {
            let mut prefix = [0u8; 8];
            prefix[..bytes.len()].copy_from_slice(bytes);
            u64::from_be_bytes(prefix)
        };
    }
    for i in 1..data.len() {
        let value = data[i];
        let key = keys[i];
        let mut j = i;
        while j > 0 && (key < keys[j - 1]
            || (key == keys[j - 1] && value.as_bytes()[depth..] < data[j - 1].as_bytes()[depth..]))
        {
            data[j] = data[j - 1];
            keys[j] = keys[j - 1];
            j -= 1;
        }
        data[j] = value;
        keys[j] = key;
    }
}

#[inline(always)]
fn heapsort(data: &mut [&str]) {
    for start in (0..data.len() / 2).rev() {
        sift(data, start, data.len());
    }
    for end in (1..data.len()).rev() {
        data.swap(0, end);
        sift(data, 0, end);
    }
}

#[inline(always)]
fn sift(data: &mut [&str], mut root: usize, end: usize) {
    while root < end / 2 {
        let mut child = root * 2 + 1;
        if child + 1 < end && data[child] < data[child + 1] {
            child += 1;
        }
        if data[root] >= data[child] {
            break;
        }
        data.swap(root, child);
        root = child;
    }
}
#[inline(always)]
fn common_prefix(data: &[&str], depth: usize) -> usize {
    let first = data[0].as_bytes();
    let mut common = first.len();
    for value in &data[1..] {
        let bytes = value.as_bytes();
        common = common.min(bytes.len());
        let mut at = depth;
        while at + 8 <= common && first[at..at + 8] == bytes[at..at + 8] { at += 8; }
        while at < common && first[at] == bytes[at] { at += 1; }
        common = at;
        if common == depth { break; }
    }
    common
}

#[inline(always)]
fn prefix_histogram(data: &[&str], initial_depth: usize, depth: usize, verify: bool,
    counts: &mut [u16; 257], digits: &mut [u8; 2048]) -> Option<(usize, usize)> {
    let prefix = &data[0].as_bytes()[initial_depth..depth];
    let (mut minimum, mut maximum) = (256, 0);
    for (value, cached) in data.iter().zip(digits.iter_mut()) {
        if verify && depth > initial_depth && value.as_bytes().get(initial_depth..depth) != Some(prefix) {
            return None;
        }
        let b = digit(value, depth);
        *cached = b as u8;
        counts[b] += 1;
        minimum = minimum.min(b);
        maximum = maximum.max(b);
    }
    Some((minimum, maximum))
}

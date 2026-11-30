//! Specialist for `(str, input=1m, mem_budget=1m)`.
//! In-place MSD string radix sort with common-prefix skipping.
//! Fixed stack bookkeeping is independent of input length; no heap or scratch is used.

#[inline(never)]
pub fn sort_str_1m_1m(data: &mut [&str], _scratch: &mut [u8]) {
    if data.len() < 2 {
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
    let mut stack = [(0usize, 0usize, 0usize); 512];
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
        // Carry one reference around each cycle instead of repeatedly writing
        // both ends of a swap. The final value fills the original position.
        for bucket in minimum..=maximum {
            while next[bucket] < ends[bucket] {
                let index = next[bucket];
                let mut value = slice[index];
                let mut destination = digit(value, depth);
                if destination != bucket {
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
    for i in 1..data.len() {
        let value = data[i];
        let mut j = i;
        while j > 0 && value.as_bytes()[depth..] < data[j - 1].as_bytes()[depth..] {
            data[j] = data[j - 1];
            j -= 1;
        }
        data[j] = value;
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

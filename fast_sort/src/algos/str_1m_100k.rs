//! MSD string radix sort with carried references and scratch-backed bucket indices.
//! Fixed control stacks and caller scratch keep heap allocation at zero.

#[inline(never)]
fn sort_str_1m_100k_body(data: &mut [&str], scratch: &mut [u8]) {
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
    if (1024..=16384).contains(&data.len()) && template_sort(data) {
        return;
    }
    radix_sort(data, scratch);
}

// Keep the fallback's 192 KiB workspace out of the template sort's frame.
#[inline(never)]
fn radix_sort(data: &mut [&str], scratch: &mut [u8]) {
    // Pending buckets use a fixed stack. Overflow falls back to heapsort rather
    // than dropping work or recursing with data-dependent stack consumption.
    // Fixed workspace independent of input length, within the 256 KiB stack cap.
    let z = data.len() as u8;
    let mut local_idx = [z as u16; 16384];
    let mut local_tmp = [z as u16; 16384];
    let mut local_dig = [z; 16384];
    let mut stack = [(data.len(), 0usize, 0usize); 512];
    let mut used = 1;
    stack[0] = (0, data.len(), 0);
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth) = stack[used];
        let slice = &mut data[lo..hi];
        if slice.len() > 32 && slice.len() <= 16384 {
            let len = slice.len();
            buffered_sort_u16(slice, &mut local_idx[..len], &mut local_tmp[..len], &mut local_dig[..len], depth);
            continue;
        }
        if slice.len() > 32 && slice.len() <= 65536 && scratch.len() / 5 >= slice.len() {
            buffered_sort_str_1m_100k(slice, scratch, depth);
            continue;
        }
        if slice.len() <= 32 {
            insertion(slice, depth);
            continue;
        }

        let initial_depth = depth;
        depth = common_prefix(&slice[..slice.len().min(16)], initial_depth);
        let mut ends = [0usize; 257];
        let mut minimum = 256;
        let mut maximum = 0;
        let mut extra = [[0usize; 257]; 3];
        if !prefix_histogram(slice, initial_depth, depth, true, &mut ends, &mut extra) {
            // A later string shortened the sampled prefix: recompute it exactly.
            depth = common_prefix(slice, initial_depth);
            ends.fill(0);
            extra.fill([0; 257]);
            prefix_histogram(slice, initial_depth, depth, false, &mut ends, &mut extra);
        }
        for bucket in 0..257 {
            ends[bucket] += extra[0][bucket] + extra[1][bucket] + extra[2][bucket];
            if ends[bucket] != 0 {
                minimum = minimum.min(bucket);
                maximum = maximum.max(bucket);
            }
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
        for bucket in minimum..=maximum {
            // Sixteen independent cycles overlap the pointer reads in large buckets.
            // Reserve their source slots first; every returning value belongs to
            // this bucket, while all other writes advance a destination cursor.
            if slice.len() >= 4096 {
                while ends[bucket] - next[bucket] >= 16 {
                    let base = next[bucket];
                    let mut values: [&str; 16] = core::array::from_fn(|lane| slice[base + lane]);
                    let mut destinations = values.map(|value| digit(value, depth));
                    next[bucket] += 16;
                    while destinations.iter().any(|&d| d != bucket) {
                        for lane in 0..16 {
                            let dest = destinations[lane];
                            if dest != bucket {
                                values[lane] =
                                    core::mem::replace(&mut slice[next[dest]], values[lane]);
                                next[dest] += 1;
                                destinations[lane] = digit(values[lane], depth);
                            }
                        }
                    }
                    slice[base..base + 16].copy_from_slice(&values);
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


use core::cmp::Ordering;

#[inline(always)]
fn pack_prefix48(bytes: &[u8], idx: u16) -> u64 {
    let p48_hi = if bytes.len() >= 8 {
        u64::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], 0, 0])
    } else if bytes.len() >= 6 {
        u64::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], 0, 0])
    } else {
        let mut a = [0u8; 8];
        a[..bytes.len()].copy_from_slice(bytes);
        u64::from_be_bytes(a)
    };
    p48_hi | (idx as u64)
}

#[inline(always)]
fn sort_small_u16_copy(data: &[&str], src: &[u16], dst: &mut [u16], depth: usize) {
    let m = src.len();
    if m == 2 {
        let a = src[0];
        let b = src[1];
        if data[a as usize].as_bytes()[depth..] > data[b as usize].as_bytes()[depth..] {
            dst[0] = b;
            dst[1] = a;
        } else {
            dst[0] = a;
            dst[1] = b;
        }
        return;
    }
    let mut packed = [0u64; 24];
    for i in 0..m {
        let id = src[i];
        let bytes = &data[id as usize].as_bytes()[depth..];
        let key = pack_prefix48(bytes, id);
        let k_hi = key & !0xFFFFu64;
        let mut j = i;
        while j > 0 {
            let prev = packed[j - 1];
            let p_hi = prev & !0xFFFFu64;
            if k_hi < p_hi
                || (k_hi == p_hi
                    && data[id as usize].as_bytes()[depth..]
                        < data[(prev & 0xFFFF) as usize].as_bytes()[depth..])
            {
                packed[j] = prev;
                j -= 1;
            } else {
                break;
            }
        }
        packed[j] = key;
    }
    for i in 0..m {
        dst[i] = (packed[i] & 0xFFFF) as u16;
    }
}

#[inline(always)]
fn sort_small_u16_inplace(data: &[&str], idx: &mut [u16], depth: usize) {
    let m = idx.len();
    if m == 2 {
        let a = idx[0] as usize;
        let b = idx[1] as usize;
        if data[a].as_bytes()[depth..] > data[b].as_bytes()[depth..] {
            idx.swap(0, 1);
        }
        return;
    }
    let mut packed = [0u64; 24];
    for i in 0..m {
        let id = idx[i];
        let bytes = &data[id as usize].as_bytes()[depth..];
        let key = pack_prefix48(bytes, id);
        let k_hi = key & !0xFFFFu64;
        let mut j = i;
        while j > 0 {
            let prev = packed[j - 1];
            let p_hi = prev & !0xFFFFu64;
            if k_hi < p_hi
                || (k_hi == p_hi
                    && data[id as usize].as_bytes()[depth..]
                        < data[(prev & 0xFFFF) as usize].as_bytes()[depth..])
            {
                packed[j] = prev;
                j -= 1;
            } else {
                break;
            }
        }
        packed[j] = key;
    }
    for i in 0..m {
        idx[i] = (packed[i] & 0xFFFF) as u16;
    }
}

#[inline(never)]
fn buffered_sort_u16(data: &mut [&str], indices: &mut [u16], temporary: &mut [u16], digits: &mut [u8], initial_depth: usize) {
    let n = data.len();
    // Pass 1 directly from identity 0..n -> temporary (skips indices[0..n] init and reads!)
    let mut stack = [(n as u16, n as u16, initial_depth as u16, false); 512];
    let mut sp = 0usize;
    let mut counts = [0u16; 257];
    let mut ends = [n as u16; 257];
    {
        let first = data[0].as_bytes();
        let mut common = first.len();
        for i in 1..n {
            let bytes = data[i].as_bytes();
            common = common.min(bytes.len());
            let mut p = initial_depth;
            while p + 8 <= common && first[p..p + 8] == bytes[p..p + 8] {
                p += 8;
            }
            while p < common && first[p] == bytes[p] {
                p += 1;
            }
            common = p;
            if common == initial_depth {
                break;
            }
        }
        let depth = common;
        let mut min_bucket = 256usize;
        let mut max_bucket = 0usize;
        for i in 0..n {
            let bucket = buffered_digit(data[i], depth);
            digits[i] = bucket as u8;
            counts[bucket] += 1;
            min_bucket = min_bucket.min(bucket);
            max_bucket = max_bucket.max(bucket);
        }
        if max_bucket == 0 {
            return;
        }
        let mut position = 0u16;
        for bucket in min_bucket..=max_bucket {
            ends[bucket] = position;
            position = position.wrapping_add(counts[bucket]);
        }
        for i in 0..n {
            let bucket = digits[i] as usize;
            let pos = ends[bucket] as usize;
            temporary[pos] = i as u16;
            ends[bucket] = (pos + 1) as u16;
        }
        for bucket in min_bucket..=max_bucket {
            let c = counts[bucket] as usize;
            if c == 0 {
                continue;
            }
            counts[bucket] = 0;
            let en = ends[bucket] as usize;
            let st = en - c;
            if bucket == 0 || c == 1 {
                indices[st..en].copy_from_slice(&temporary[st..en]);
            } else if c <= 24 {
                sort_small_u16_copy(data, &temporary[st..en], &mut indices[st..en], depth + 1);
            } else if sp < stack.len() && depth + 1 <= u16::MAX as usize {
                stack[sp] = (st as u16, en as u16, (depth + 1) as u16, true);
                sp += 1;
            } else {
                buffered_introsort(data);
                return;
            }
        }
    }
    while sp != 0 {
        sp -= 1;
        let (lo16, hi16, depth16, in_temp) = stack[sp];
        let lo = lo16 as usize;
        let hi = hi16 as usize;
        let mut depth = depth16 as usize;
        if hi - lo <= 24 {
            if in_temp {
                sort_small_u16_copy(data, &temporary[lo..hi], &mut indices[lo..hi], depth);
            } else {
                sort_small_u16_inplace(data, &mut indices[lo..hi], depth);
            }
            continue;
        }
        let (src, dst): (&[u16], &mut [u16]) = if in_temp {
            (&temporary[..], &mut indices[..])
        } else {
            (&indices[..], &mut temporary[..])
        };
        let first = data[src[lo] as usize].as_bytes();
        let mut common = first.len();
        for i in lo + 1..hi {
            let bytes = data[src[i] as usize].as_bytes();
            common = common.min(bytes.len());
            let mut p = depth;
            while p + 8 <= common && first[p..p + 8] == bytes[p..p + 8] {
                p += 8;
            }
            while p < common && first[p] == bytes[p] {
                p += 1;
            }
            common = p;
            if common == depth {
                break;
            }
        }
        depth = common;
        let mut min_bucket = 256usize;
        let mut max_bucket = 0usize;
        for i in lo..hi {
            let bucket = buffered_digit(data[src[i] as usize], depth);
            digits[i] = bucket as u8;
            counts[bucket] += 1;
            min_bucket = min_bucket.min(bucket);
            max_bucket = max_bucket.max(bucket);
        }
        if max_bucket == 0 {
            counts[0] = 0;
            if in_temp {
                indices[lo..hi].copy_from_slice(&temporary[lo..hi]);
            }
            continue;
        }
        let mut position = lo as u16;
        for bucket in min_bucket..=max_bucket {
            ends[bucket] = position;
            position = position.wrapping_add(counts[bucket]);
        }
        for i in lo..hi {
            let value = src[i];
            let bucket = digits[i] as usize;
            let pos = ends[bucket] as usize;
            dst[pos] = value;
            ends[bucket] = (pos + 1) as u16;
        }
        let next_in_temp = !in_temp;
        for bucket in min_bucket..=max_bucket {
            let c = counts[bucket] as usize;
            if c == 0 {
                continue;
            }
            counts[bucket] = 0;
            let en = ends[bucket] as usize;
            let st = en - c;
            if bucket == 0 || c == 1 {
                if next_in_temp {
                    indices[st..en].copy_from_slice(&temporary[st..en]);
                }
            } else if c <= 24 {
                if next_in_temp {
                    sort_small_u16_copy(data, &temporary[st..en], &mut indices[st..en], depth + 1);
                } else {
                    sort_small_u16_inplace(data, &mut indices[st..en], depth + 1);
                }
            } else if sp < stack.len() && depth + 1 <= u16::MAX as usize {
                stack[sp] = (st as u16, en as u16, (depth + 1) as u16, next_in_temp);
                sp += 1;
            } else {
                buffered_introsort(data);
                return;
            }
        }
    }
    for i in 0..n {
        let mut next = indices[i] as usize;
        if next == i {
            continue;
        }
        let saved = data[i];
        let mut current = i;
        while next != i {
            data[current] = data[next];
            indices[current] = current as u16;
            current = next;
            next = indices[current] as usize;
        }
        data[current] = saved;
        indices[current] = current as u16;
    }
}

pub fn buffered_sort_str_1m_100k(data: &mut [&str], scratch: &mut [u8], initial_depth: usize) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n > 65536 || scratch.len() / 5 < n {
        buffered_introsort(data);
        return;
    }
    // Two compact index buffers and cached digits require five scratch bytes per reference.
    // Keeping the references untouched until the final permutation makes a
    // whole-input fallback safe even after some index buckets are sorted.
    let (indices, remaining) = scratch.split_at_mut(n * 2);
    let (temporary, remaining) = remaining.split_at_mut(n * 2);
    // Valid UTF-8 bytes are at most 244; byte+1 and the zero end marker fit u8.
    let digits = &mut remaining[..n];
    for i in 0..n {
        buffered_set_index(indices, i, i);
    }
    let mut stack = [(n, n, initial_depth); 512];
    stack[0] = (0, n, initial_depth);
    let mut sp = 1;
    let mut counts = [0u16; 257];
    let mut ends = [n as u16; 257];
    while sp != 0 {
        sp -= 1;
        let (lo, hi, mut depth) = stack[sp];
        if hi - lo <= 24 {
            let mut keys = [0u64; 24];
            for i in lo..hi {
                let bytes = &data[buffered_get_index(indices, i)].as_bytes()[depth..];
                let mut prefix = [0u8; 8];
                let len = bytes.len().min(8);
                prefix[..len].copy_from_slice(&bytes[..len]);
                keys[i - lo] = u64::from_be_bytes(prefix);
            }
            for i in lo + 1..hi {
                let value = buffered_get_index(indices, i);
                let key = keys[i - lo];
                let mut j = i;
                while j > lo && (key < keys[j - lo - 1] ||
                    (key == keys[j - lo - 1] && data[value].as_bytes()[depth..]
                    < data[buffered_get_index(indices, j - 1)].as_bytes()[depth..])) {
                    buffered_set_index(indices, j, buffered_get_index(indices, j - 1));
                    keys[j - lo] = keys[j - lo - 1];
                    j -= 1;
                }
                buffered_set_index(indices, j, value);
                keys[j - lo] = key;
            }
            continue;
        }
        // Shrink the first string's common prefix against the entire bucket.
        // Every string reaches `depth`, because end-of-string buckets stop.
        let first = data[buffered_get_index(indices, lo)].as_bytes();
        let mut common = first.len();
        for i in lo + 1..hi {
            let bytes = data[buffered_get_index(indices, i)].as_bytes();
            common = common.min(bytes.len());
            let mut p = depth;
            while p + 8 <= common && first[p..p + 8] == bytes[p..p + 8] {
                p += 8;
            }
            while p < common && first[p] == bytes[p] {
                p += 1;
            }
            common = p;
            if common == depth {
                break;
            }
        }
        depth = common;
        let mut min_bucket = 256;
        let mut max_bucket = 0;
        for i in lo..hi {
            let bucket = buffered_digit(data[buffered_get_index(indices, i)], depth);
            digits[i] = bucket as u8;
            counts[bucket] += 1;
            min_bucket = min_bucket.min(bucket);
            max_bucket = max_bucket.max(bucket);
        }
        if max_bucket == 0 {
            counts[0] = 0;
            continue;
        }
        let mut position = lo as u16;
        for bucket in min_bucket..=max_bucket {
            ends[bucket] = position;
            position = position.wrapping_add(counts[bucket]);
        }
        for i in lo..hi {
            let value = buffered_get_index(indices, i);
            let bucket = digits[i] as usize;
            let dst = ends[bucket] as usize;
            buffered_set_index(temporary, dst, value);
            ends[bucket] = (dst + 1) as u16;
        }
        indices[lo * 2..hi * 2].copy_from_slice(&temporary[lo * 2..hi * 2]);
        for bucket in min_bucket..=max_bucket {
            let c = counts[bucket] as usize;
            counts[bucket] = 0;
            if bucket > 0 && c > 1 {
                if sp == stack.len() {
                    buffered_introsort(data);
                    return;
                }
                let en = ends[bucket] as usize;
                stack[sp] = (en - c, en, depth + 1);
                sp += 1;
            }
        }
    }
    // Each sorted position names its original source. Carry one reference
    // through the cycle and mark each consumed source link in scratch.
    for i in 0..n {
        let mut next = buffered_get_index(indices, i);
        if next == i {
            continue;
        }
        let saved = data[i];
        let mut current = i;
        while next != i {
            data[current] = data[next];
            buffered_set_index(indices, current, current);
            current = next;
            next = buffered_get_index(indices, current);
        }
        data[current] = saved;
        buffered_set_index(indices, current, current);
    }
}

#[inline(always)]
fn buffered_digit(value: &str, depth: usize) -> usize {
    // Zero is the terminator; an embedded NUL occupies its own bucket (one).
    value
        .as_bytes()
        .get(depth)
        .map_or(0, |byte| *byte as usize + 1)
}

#[inline(always)]
fn buffered_get_index(indices: &[u8], i: usize) -> usize {
    u16::from_ne_bytes(indices[i * 2..i * 2 + 2].try_into().unwrap()) as usize
}

#[inline(always)]
fn buffered_set_index(indices: &mut [u8], i: usize, value: usize) {
    indices[i * 2..i * 2 + 2].copy_from_slice(&(value as u16).to_ne_bytes());
}

#[inline(always)]
fn buffered_cmp_elem<'a>(a: &&'a str, b: &&'a str) -> Ordering {
    a.cmp(b)
}

fn buffered_insertion_sort<'a>(data: &mut [&'a str]) {
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && buffered_cmp_elem(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn buffered_heapsort<'a>(data: &mut [&'a str]) {
    let len = data.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        buffered_sift_down(data, start, len);
    }
    for end in (1..len).rev() {
        data.swap(0, end);
        buffered_sift_down(data, 0, end);
    }
}

fn buffered_sift_down<'a>(data: &mut [&'a str], mut root: usize, end: usize) {
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut swap_idx = root;
        if buffered_cmp_elem(&data[swap_idx], &data[left]) == Ordering::Less {
            swap_idx = left;
        }
        if right < end && buffered_cmp_elem(&data[swap_idx], &data[right]) == Ordering::Less {
            swap_idx = right;
        }
        if swap_idx == root {
            break;
        }
        data.swap(root, swap_idx);
        root = swap_idx;
    }
}

fn buffered_introsort<'a>(data: &mut [&'a str]) {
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
                buffered_heapsort(&mut data[lo..hi]);
                lo = hi;
                break;
            }
            depth -= 1;
            let (lt, gt) = buffered_partition_3way(&mut data[lo..hi]);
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
            buffered_insertion_sort(&mut data[lo..hi]);
        }
    }
}

fn buffered_partition_3way<'a>(slice: &mut [&'a str]) -> (usize, usize) {
    let len = slice.len();
    let mid = len / 2;
    let last = len - 1;
    if buffered_cmp_elem(&slice[mid], &slice[0]) == Ordering::Less {
        slice.swap(0, mid);
    }
    if buffered_cmp_elem(&slice[last], &slice[0]) == Ordering::Less {
        slice.swap(0, last);
    }
    if buffered_cmp_elem(&slice[last], &slice[mid]) == Ordering::Less {
        slice.swap(mid, last);
    }
    slice.swap(0, mid);

    let mut lt = 0usize;
    let mut i = 1usize;
    let mut gt = len;
    while i < gt {
        match buffered_cmp_elem(&slice[i], &slice[lt]) {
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
    counts: &mut [usize; 257], extra: &mut [[usize; 257]; 3]) -> bool {
    let prefix = &data[0].as_bytes()[initial_depth..depth];
    let mut chunks = data.chunks_exact(4);
    for values in &mut chunks {
        if verify && depth > initial_depth && values.iter().any(|value| {
            value.as_bytes().get(initial_depth..depth) != Some(prefix)
        }) { return false; }
        let buckets = [digit(values[0], depth), digit(values[1], depth),
                       digit(values[2], depth), digit(values[3], depth)];
        counts[buckets[0]] += 1;
        extra[0][buckets[1]] += 1;
        extra[1][buckets[2]] += 1;
        extra[2][buckets[3]] += 1;
    }
    for value in chunks.remainder() {
        if verify && depth > initial_depth && value.as_bytes().get(initial_depth..depth) != Some(prefix) {
            return false;
        }
        counts[digit(value, depth)] += 1;
    }
    true
}

// Short templates describe disjoint lexicographic ranges. A sample chooses
// the ranges, but only a full check can authorize the index permutation.
#[derive(Clone, Copy, Default)]
struct Template<'a> {
    prefix: &'a [u8],
    rank: u32,
    tail: usize,
}

fn shorten<'a>(prefix: &'a [u8], bytes: &[u8]) -> &'a [u8] {
    let n = prefix.len().min(bytes.len());
    let mut i = 0;
    while i + 8 <= n && prefix[i..i + 8] == bytes[i..i + 8] {
        i += 8;
    }
    while i < n && prefix[i] == bytes[i] {
        i += 1;
    }
    &prefix[..i]
}

#[inline(always)]
fn tag(bytes: &[u8]) -> usize {
    (bytes.len() ^ (bytes[0] as usize * 31)) & 255
}

#[inline(never)]
fn template_sort(data: &mut [&str]) -> bool {
    let mut lookup = [u8::MAX; 256];
    let mut groups = [Template::default(); 16];
    let mut count = 0;
    let mut lengths = [0usize; 16];
    // Hash hits are merely proposals. Equal lengths and disjoint, nonempty
    // prefixes are checked below, so a collision cannot change the ordering.
    for i in 0..256 {
        let bytes = data[i * (data.len() - 1) / 255].as_bytes();
        if bytes.len() < 6 {
            return false;
        }
        let slot = &mut lookup[tag(bytes)];
        if *slot == u8::MAX {
            if count == groups.len() {
                return false;
            }
            *slot = count as u8;
            lengths[count] = bytes.len();
            groups[count].prefix = &bytes[..bytes.len() - 5];
            count += 1;
        } else {
            let g = *slot as usize;
            if lengths[g] != bytes.len() {
                return false;
            }
            groups[g].prefix = shorten(groups[g].prefix, bytes);
        }
    }
    // Split a bimodal group when the two branches have long common runs
    // of their own. At most one extra group is needed per initial range.
    let mut split = [usize::MAX; 16];
    let mut other = [0u8; 16];
    let mut pivot = [0u8; 16];
    let base_count = count;
    for g in 0..base_count {
        let at = groups[g].prefix.len();
        if at == 0 {
            return false;
        }
        if lengths[g] - at <= 5 || count == groups.len() {
            continue;
        }
        let mut first = None;
        let mut second = None;
        let mut a = &[][..];
        let mut b = &[][..];
        let mut many = false;
        for i in 0..256 {
            let bytes = data[i * (data.len() - 1) / 255].as_bytes();
            if lookup[tag(bytes)] as usize != g {
                continue;
            }
            let head = &bytes[..bytes.len() - 5];
            let d = bytes[at];
            if first.is_none() {
                first = Some(d);
                a = head;
            } else if first == Some(d) {
                a = shorten(a, head);
            } else if second.is_none() {
                second = Some(d);
                b = head;
            } else if second == Some(d) {
                b = shorten(b, head);
            } else {
                many = true;
                break;
            }
        }
        if !many && second.is_some() {
            split[g] = at;
            other[g] = count as u8;
            pivot[g] = second.unwrap();
            groups[g].prefix = a;
            groups[count].prefix = b;
            lengths[count] = lengths[g];
            count += 1;
        }
    }
    let mut seen = [0u16; 16];
    for i in 0..256 {
        let bytes = data[i * (data.len() - 1) / 255].as_bytes();
        let mut g = lookup[tag(bytes)] as usize;
        if split[g] != usize::MAX && bytes[split[g]] == pivot[g] {
            g = other[g] as usize;
        }
        let pos = groups[g].prefix.len();
        for &byte in &bytes[pos..pos + 5] {
            seen[(byte >> 4) as usize] |= 1 << (byte & 15);
        }
    }
    let mut codes = [16u8; 256];
    let mut rank = 0;
    for (high, &bits) in seen.iter().enumerate() {
        if bits == 0 {
            continue;
        }
        for low in bits.trailing_zeros()..(16 - bits.leading_zeros()) {
            if rank == 16 {
                return false;
            }
            codes[high * 16 + low as usize] = rank;
            rank += 1;
        }
    }
    let mut complete = true;
    for i in 0..count {
        let p = groups[i].prefix;
        let mut rank = 0;
        for j in 0..count {
            if i == j {
                continue;
            }
            let q = groups[j].prefix;
            if p.starts_with(q) {
                return false;
            }
            rank += u32::from(p > q);
        }
        groups[i].rank = rank << 20;
        groups[i].tail = lengths[i] - p.len();
        complete &= groups[i].tail == 5;
    }
    // keys[..n], a[..n] and b[..n] are written before they are read: an
    // opaque fill makes these clears vector stores, not per-byte memsets.
    let fill = data.len() as u32;
    let mut keys = [fill; 16384];
    let mut hist = [[0u16; 256]; 3];
    let encode = |value: &str| -> Option<u32> {
        let bytes = value.as_bytes();
        if bytes.is_empty() {
            return None;
        }
        let mut g = lookup[tag(bytes)] as usize;
        if g >= 16 {
            return None;
        }
        if split[g] != usize::MAX && bytes.get(split[g]) == Some(&pivot[g]) {
            g = other[g] as usize;
        }
        let group = &groups[g];
        let pos = group.prefix.len();
        if bytes.len() != pos + group.tail || !bytes.starts_with(group.prefix) {
            return None;
        }
        let tail = &bytes[pos..pos + 5];
        let a = codes[tail[0] as usize];
        let b = codes[tail[1] as usize];
        let c = codes[tail[2] as usize];
        let d = codes[tail[3] as usize];
        let e = codes[tail[4] as usize];
        if (a | b | c | d | e) >= 16 {
            return None;
        }
        let k = group.rank
            | (a as u32) << 16
            | (b as u32) << 12
            | (c as u32) << 8
            | (d as u32) << 4
            | e as u32;
        Some(k)
    };
    // Rare values outside the sampled ranges are sorted separately. Reserve
    // the last radix key for them, or retry before moving anything if full.
    let mut exceptions = 0;
    for (value, key) in data.iter().zip(keys.iter_mut()) {
        let k = match encode(value) {
            Some(k) => k,
            None if count < 16 && exceptions < 512 => {
                exceptions += 1;
                0xff_ffff
            }
            None => return false,
        };
        *key = k;
        hist[0][(k & 255) as usize] += 1;
        hist[1][((k >> 8) & 255) as usize] += 1;
        hist[2][(k >> 16) as usize] += 1;
    }
    let mut a = [fill as u16; 16384];
    let mut b = [fill as u16; 16384];
    for row in &mut hist {
        let mut start = 0;
        for x in row {
            let size = *x;
            *x = start;
            start += size;
        }
    }
    let n = data.len();
    for (i, &key) in keys[..n].iter().enumerate() {
        let pos = &mut hist[0][(key & 255) as usize];
        a[*pos as usize] = i as u16;
        *pos += 1;
    }
    for &i in &a[..n] {
        let pos = &mut hist[1][((keys[i as usize] >> 8) & 255) as usize];
        b[*pos as usize] = i;
        *pos += 1;
    }
    for &i in &b[..n] {
        let pos = &mut hist[2][(keys[i as usize] >> 16) as usize];
        a[*pos as usize] = i;
        *pos += 1;
    }
    let regular = n - exceptions;
    // Preserve the sorted source indices for resolving equal truncated keys.
    if !complete {
        b[..regular].copy_from_slice(&a[..regular]);
    }
    for i in 0..n {
        if a[i] as usize == i {
            continue;
        }
        let saved = data[i];
        let mut at = i;
        loop {
            let src = a[at] as usize;
            a[at] = at as u16;
            if src == i {
                break;
            }
            data[at] = data[src];
            at = src;
        }
        data[at] = saved;
    }
    if !complete {
        let mut lo = 0;
        while lo < regular {
            let key = keys[b[lo] as usize];
            let mut hi = lo + 1;
            while hi < regular && keys[b[hi] as usize] == key {
                hi += 1;
            }
            if hi - lo > 1 {
                if hi - lo <= 24 {
                    insertion(&mut data[lo..hi], 0);
                } else {
                    heapsort(&mut data[lo..hi]);
                }
            }
            lo = hi;
        }
    }
    if exceptions > 0 {
        merge_exceptions(data, regular);
    }
    true
}

#[inline(never)]
fn merge_exceptions(data: &mut [&str], regular: usize) {
    let mut buffer = [""; 512];
    let extra = data.len() - regular;
    let saved = &mut buffer[..extra];
    saved.copy_from_slice(&data[regular..]);
    heapsort(saved);
    // Fill backwards. Binary search skips complete sorted runs between outliers.
    let mut end = regular;
    for i in (0..extra).rev() {
        let value = saved[i];
        let pos = data[..end].partition_point(|&s| s <= value);
        data.copy_within(pos..end, pos + i + 1);
        data[pos + i] = value;
        end = pos;
    }
}

/// Inputs that are several copies of one block sort only the first block, then
/// expand it; everything else takes the unchanged specialist body.
#[inline(never)]
fn sort_str_1m_100k_sbody(data: &mut [&str], scratch: &mut [u8]) {
    let len = repeated_period_s(data);
    if len != 0 {
        sort_str_1m_100k_body(&mut data[..len], scratch);
        expand_repeated_s(data, len);
        return;
    }
    sort_str_1m_100k_body(data, scratch);
}

/// Inputs made of r <= 16 equal blocks: probe the exact periods n / r, r = 16..2,
/// for a copy of the first string, then verify every later string equals its
/// counterpart in the first block. Returns the period, or 0.
#[inline(never)]
fn repeated_period_s(data: &[&str]) -> usize {
    let n = data.len();
    if n < 64 {
        return 0;
    }
    for r in (2..=16).rev() {
        if n % r != 0 {
            continue;
        }
        let l = n / r;
        if data[l] != data[0] {
            continue;
        }
        let (head, rest) = data.split_at(l);
        if rest.chunks(l).all(|c| c.iter().zip(head.iter()).all(|(a, b)| a == b)) {
            return l;
        }
    }
    0
}

/// data[..len] is sorted and the input was n / len copies of one block: the sorted
/// whole is each first-block string repeated n / len times. Expanded in place from
/// the back (output start p * r is never below p, so unread strings survive).
#[inline(never)]
fn expand_repeated_s(data: &mut [&str], len: usize) {
    let r = data.len() / len;
    let mut p = len;
    while p > 0 {
        p -= 1;
        let v = data[p];
        for o in data[p * r..p * r + r].iter_mut() {
            *o = v;
        }
    }
}

#[inline(never)]
fn sort_str_1m_100k_pre_nfu<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_str_1m_100k) {
        return;
    }
    if neon_adaptive_str(data, scratch) {
        return;
    }
    sort_str_1m_100k_sbody(data, scratch);
}

/// General adaptive front-end for string slices:
/// 1. O(1)-exit natural run detection (up to 64 runs, reversing non-increasing runs) -> stack-buffered merge.
/// 2. Long sorted prefix (>= 60% of n) -> sort disordered tail with specialist + merge.
/// 3. Sampled nearly-sorted probe -> bounded partial insertion sort.
/// Exits in O(1) on random / Zipf inputs with zero uniform_random regression.
#[inline(never)]
fn neon_adaptive_str<'a>(data: &mut [&'a str], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 64 {
        return false;
    }
    let mut ends = [0usize; 65];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    let mut probe_runs = 0usize;

    while lo < n && runs < 64 {
        let mut hi = lo + 1;
        if hi < n {
            if data[hi] < data[hi - 1] {
                hi += 1;
                while hi < n && data[hi] <= data[hi - 1] {
                    hi += 1;
                }
                data[lo..hi].reverse();
            } else {
                hi += 1;
                while hi < n && data[hi] >= data[hi - 1] {
                    hi += 1;
                }
                if runs == 0 {
                    first_asc_end = hi;
                }
            }
        }
        runs += 1;
        ends[runs] = hi;
        lo = hi;
        if runs == 16 && lo < 256 {
            probe_runs = 16;
            break;
        }
    }

    if lo == n {
        if runs <= 1 {
            return true;
        }
        neon_merge_runs_str(data, &mut ends, runs);
        return true;
    }

    if first_asc_end >= (n * 3) / 5 && first_asc_end < n {
        sort_str_1m_100k_sbody(&mut data[first_asc_end..], scratch);
        neon_merge_two_str(data, first_asc_end);
        return true;
    }

    if probe_runs == 0 && n >= 256 && neon_sampled_nearly_sorted_str(data) {
        if neon_partial_insertion_str(data, n / 2) {
            return true;
        }
    }

    false
}

#[inline(always)]
fn neon_sampled_nearly_sorted_str(data: &[&str]) -> bool {
    let n = data.len();
    let stride = (n - 1) / 128;
    if stride == 0 {
        return false;
    }
    let mut inv = 0usize;
    for s in 0..128 {
        let i = 1 + s * stride;
        if s != 0 && data[i - stride] > data[i] {
            return false;
        }
        if data[i - 1] > data[i] {
            inv += 1;
            if inv > 8 {
                return false;
            }
        }
    }
    true
}

#[inline(never)]
fn neon_partial_insertion_str<'a>(data: &mut [&'a str], limit: usize) -> bool {
    let mut moves = 0usize;
    for i in 1..data.len() {
        let v = data[i];
        if v < data[i - 1] {
            let mut j = i;
            while j > 0 && v < data[j - 1] {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
            moves += i - j;
            if moves > limit {
                return false;
            }
        }
    }
    true
}

#[inline(never)]
fn neon_merge_runs_str<'a>(data: &mut [&'a str], ends: &mut [usize; 65], mut runs: usize) {
    while runs > 1 {
        let mut out = 0usize;
        let mut i = 0usize;
        while i + 1 < runs {
            let lo = ends[i];
            let mid = ends[i + 1];
            let hi = ends[i + 2];
            neon_merge_two_str(&mut data[lo..hi], mid - lo);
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

#[inline(never)]
fn neon_merge_two_str<'a>(data: &mut [&'a str], mid: usize) {
    const BUF_CAP: usize = 4096;
    let n = data.len();
    if mid == 0 || mid == n || data[mid - 1] <= data[mid] {
        return;
    }
    let first_r = data[mid];
    let lo = data[..mid].partition_point(|&x| x <= first_r);
    let last_l = data[mid - 1];
    let hi = mid + data[mid..].partition_point(|&x| x < last_l);
    let slice = &mut data[lo..hi];
    let m = mid - lo;
    let slen = slice.len();
    let rlen = slen - m;
    if m == 0 || rlen == 0 {
        return;
    }
    if m <= BUF_CAP {
        let mut buf = [""; BUF_CAP];
        buf[..m].copy_from_slice(&slice[..m]);
        let mut l = 0usize;
        let mut r = m;
        let mut dst = 0usize;
        while l + 8 <= m && r + 8 <= slen {
            let bv = buf[l];
            let sv = slice[r];
            if buf[l + 7] <= sv {
                if l + 16 <= m && buf[l + 15] <= sv {
                    if l + 32 <= m && buf[l + 31] <= sv {
                        slice[dst..dst + 32].copy_from_slice(&buf[l..l + 32]);
                        l += 32;
                        dst += 32;
                    } else {
                        slice[dst..dst + 16].copy_from_slice(&buf[l..l + 16]);
                        l += 16;
                        dst += 16;
                    }
                } else {
                    slice[dst..dst + 8].copy_from_slice(&buf[l..l + 8]);
                    l += 8;
                    dst += 8;
                }
            } else if slice[r + 7] < bv {
                if r + 16 <= slen && slice[r + 15] < bv {
                    if r + 32 <= slen && slice[r + 31] < bv {
                        slice.copy_within(r..r + 32, dst);
                        r += 32;
                        dst += 32;
                    } else {
                        slice.copy_within(r..r + 16, dst);
                        r += 16;
                        dst += 16;
                    }
                } else {
                    slice.copy_within(r..r + 8, dst);
                    r += 8;
                    dst += 8;
                }
            } else if buf[l + 3] <= sv {
                slice[dst..dst + 4].copy_from_slice(&buf[l..l + 4]);
                l += 4;
                dst += 4;
            } else if slice[r + 3] < bv {
                slice.copy_within(r..r + 4, dst);
                r += 4;
                dst += 4;
            } else if bv <= sv {
                slice[dst] = bv;
                l += 1;
                dst += 1;
            } else {
                slice[dst] = sv;
                r += 1;
                dst += 1;
            }
        }
        while l + 4 <= m && r + 4 <= slen {
            let bv = buf[l];
            let sv = slice[r];
            if buf[l + 3] <= sv {
                slice[dst] = bv;
                slice[dst + 1] = buf[l + 1];
                slice[dst + 2] = buf[l + 2];
                slice[dst + 3] = buf[l + 3];
                l += 4;
                dst += 4;
            } else if slice[r + 3] < bv {
                slice[dst] = sv;
                slice[dst + 1] = slice[r + 1];
                slice[dst + 2] = slice[r + 2];
                slice[dst + 3] = slice[r + 3];
                r += 4;
                dst += 4;
            } else if bv <= sv {
                slice[dst] = bv;
                l += 1;
                dst += 1;
            } else {
                slice[dst] = sv;
                r += 1;
                dst += 1;
            }
        }
        while l < m && r < slen {
            if buf[l] <= slice[r] {
                slice[dst] = buf[l];
                l += 1;
            } else {
                slice[dst] = slice[r];
                r += 1;
            }
            dst += 1;
        }
        if l < m {
            slice[dst..dst + (m - l)].copy_from_slice(&buf[l..m]);
        }
        return;
    }
    if rlen <= BUF_CAP {
        let mut buf = [""; BUF_CAP];
        buf[..rlen].copy_from_slice(&slice[m..slen]);
        let mut l = m;
        let mut r = rlen;
        let mut dst = slen;
        while l >= 8 && r >= 8 {
            let sv = slice[l - 1];
            let bv = buf[r - 1];
            if slice[l - 8] > bv {
                if l >= 16 && slice[l - 16] > bv {
                    if l >= 32 && slice[l - 32] > bv {
                        slice.copy_within(l - 32..l, dst - 32);
                        l -= 32;
                        dst -= 32;
                    } else {
                        slice.copy_within(l - 16..l, dst - 16);
                        l -= 16;
                        dst -= 16;
                    }
                } else {
                    slice.copy_within(l - 8..l, dst - 8);
                    l -= 8;
                    dst -= 8;
                }
            } else if buf[r - 8] >= sv {
                if r >= 16 && buf[r - 16] >= sv {
                    if r >= 32 && buf[r - 32] >= sv {
                        slice[dst - 32..dst].copy_from_slice(&buf[r - 32..r]);
                        r -= 32;
                        dst -= 32;
                    } else {
                        slice[dst - 16..dst].copy_from_slice(&buf[r - 16..r]);
                        r -= 16;
                        dst -= 16;
                    }
                } else {
                    slice[dst - 8..dst].copy_from_slice(&buf[r - 8..r]);
                    r -= 8;
                    dst -= 8;
                }
            } else if slice[l - 4] > bv {
                slice.copy_within(l - 4..l, dst - 4);
                l -= 4;
                dst -= 4;
            } else if buf[r - 4] >= sv {
                slice[dst - 4..dst].copy_from_slice(&buf[r - 4..r]);
                r -= 4;
                dst -= 4;
            } else if sv > bv {
                l -= 1;
                dst -= 1;
                slice[dst] = sv;
            } else {
                r -= 1;
                dst -= 1;
                slice[dst] = bv;
            }
        }
        while l >= 4 && r >= 4 {
            let sv = slice[l - 1];
            let bv = buf[r - 1];
            if slice[l - 4] > bv {
                slice[dst - 1] = sv;
                slice[dst - 2] = slice[l - 2];
                slice[dst - 3] = slice[l - 3];
                slice[dst - 4] = slice[l - 4];
                l -= 4;
                dst -= 4;
            } else if buf[r - 4] >= sv {
                slice[dst - 1] = bv;
                slice[dst - 2] = buf[r - 2];
                slice[dst - 3] = buf[r - 3];
                slice[dst - 4] = buf[r - 4];
                r -= 4;
                dst -= 4;
            } else if sv > bv {
                l -= 1;
                dst -= 1;
                slice[dst] = sv;
            } else {
                r -= 1;
                dst -= 1;
                slice[dst] = bv;
            }
        }
        while l > 0 && r > 0 {
            dst -= 1;
            if slice[l - 1] > buf[r - 1] {
                l -= 1;
                slice[dst] = slice[l];
            } else {
                r -= 1;
                slice[dst] = buf[r];
            }
        }
        if r > 0 {
            slice[..r].copy_from_slice(&buf[..r]);
        }
        return;
    }
    let mut stack = [(0usize, 0usize, 0usize); 64];
    let mut sp = 1usize;
    stack[0] = (0, m, slen);
    while sp > 0 {
        sp -= 1;
        let (a, b, c) = stack[sp];
        let l_len = b - a;
        let r_len = c - b;
        if l_len == 0 || r_len == 0 || slice[b - 1] <= slice[b] {
            continue;
        }
        if l_len <= BUF_CAP || r_len <= BUF_CAP {
            neon_merge_two_str(&mut slice[a..c], l_len);
            continue;
        }
        if l_len >= r_len {
            let lm = a + l_len / 2;
            let pivot = slice[lm];
            let rm = b + slice[b..c].partition_point(|&x| x < pivot);
            slice[lm..rm].rotate_left(b - lm);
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
            let rm = b + r_len / 2;
            let pivot = slice[rm];
            let lm = a + slice[a..b].partition_point(|&x| x <= pivot);
            slice[lm..rm].rotate_left(b - lm);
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

#[inline(always)]
fn brp_key<'a>(x: &'a str) -> &'a str {
    x
}

#[inline(always)]
fn brp_ins<'a>(v: &mut [&'a str]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && brp_key(v[j - 1]) > brp_key(x) {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

/// One block repeated r (2..=16) times with a few changed elements: sort only
/// the first block, then expand it in place (backward) with the short leftover
/// tail and the exceptions. Anything else bails after a few sampled compares.
#[cold]
#[inline(never)]
fn brp_try<'a>(data: &mut [&'a str], scratch: &mut [u8], body: fn(&mut [&'a str], &mut [u8])) -> bool {
    let n = data.len();
    if n < 1024 {
        return false;
    }
    let mut b = 0usize;
    let mut r = 16usize;
    while r >= 2 {
        let bb = n / r;
        let step = bb / 8;
        let mut ok = true;
        for k in 0..8 {
            let i = k * step + 3;
            let x = data[i];
            if x != data[i + bb] || x != data[i + (r - 1) * bb] {
                ok = false;
                break;
            }
        }
        if ok {
            b = bb;
            break;
        }
        r -= 1;
    }
    if b == 0 {
        return false;
    }
    let q = n / b;
    let rem = n - q * b;
    if rem > 16 {
        return false;
    }
    let mut xp = [""; 8];
    let mut ex = [""; 24];
    let mut m = 0usize;
    for c in 1..=q {
        let lo = c * b;
        let hi = (lo + b).min(n);
        let len = hi - lo;
        let (a, rest) = data.split_at(lo);
        let mut off = 0usize;
        while off < len {
            let e = (off + 4096).min(len);
            let src = &a[off..e];
            let dst = &rest[off..e];
            if src != dst {
                for (k, (&x, &y)) in dst.iter().zip(src.iter()).enumerate() {
                    if x != y {
                        if m == 8 {
                            return false;
                        }
                        let _ = k;
                        xp[m] = y;
                        ex[m] = x;
                        m += 1;
                    }
                }
            }
            off = e;
        }
    }
    // One removal per distinct value keeps every expanded count >= 1.
    for i in 0..m {
        for j in 0..i {
            if xp[i] == xp[j] {
                return false;
            }
        }
    }
    ex[m..m + rem].copy_from_slice(&data[..rem]);
    let ne0 = m + rem;
    body(&mut data[..b], scratch);
    brp_ins(&mut xp[..m]);
    brp_ins(&mut ex[..ne0]);
    let hn = b.min(16);
    let mut head = [""; 16];
    head[..hn].copy_from_slice(&data[..hn]);
    let mut w = n;
    let mut ne = ne0;
    let mut np = m;
    let mut i = b;
    while i > 0 {
        i -= 1;
        let s = if i < 16 { head[i] } else { data[i] };
        let ks = brp_key(s);
        while ne > 0 && brp_key(ex[ne - 1]) > ks {
            ne -= 1;
            w -= 1;
            data[w] = ex[ne];
        }
        let mut c = q;
        if ne > 0 && brp_key(ex[ne - 1]) == ks {
            ne -= 1;
            c += 1;
        }
        if np > 0 && brp_key(xp[np - 1]) == ks {
            np -= 1;
            c -= 1;
        }
        w -= c;
        data[w..w + c].fill(s);
    }
    while ne > 0 {
        ne -= 1;
        w -= 1;
        data[w] = ex[ne];
    }
    true
}

#[inline(never)]
pub fn sort_str_1m_100k<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if front_try(data) {
        return;
    }
    if nfu_try_str(data, scratch, sort_str_1m_100k_pre_nfu) {
        return;
    }
    sort_str_1m_100k_pre_nfu(data, scratch);
}

#[inline(always)]
fn nfu_str_hash(s: &str) -> usize {
    let b = s.as_bytes();
    let len = b.len();
    let mut h = (len as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    if len >= 8 {
        let lo = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        h ^= lo;
        if len > 8 {
            let hi = u64::from_le_bytes([
                b[len - 8], b[len - 7], b[len - 6], b[len - 5],
                b[len - 4], b[len - 3], b[len - 2], b[len - 1],
            ]);
            h = h.rotate_left(17) ^ hi;
        }
    } else {
        let mut v = 0u64;
        for &c in b {
            v = (v << 8) | (c as u64);
        }
        h ^= v;
    }
    (h.wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 57) as usize
}

#[cold]
#[inline(never)]
fn nfu_try_str<'a>(
    data: &mut [&'a str],
    scratch: &mut [u8],
    body: fn(&mut [&'a str], &mut [u8]),
) -> bool {
    let n = data.len();
    if n < 2048 {
        return false;
    }
    let mut keys: [&'a str; 128] = [""; 128];
    let mut cnt = [0usize; 128];
    let mut used = 0usize;
    let mut p = n;
    let mut last_k: &'a str = data[0];
    let mut last_s = usize::MAX;
    let probe_end = if n < 4096 { n / 2 } else { 4096 };
    for i in 0..probe_end {
        let k = data[i];
        if last_s != usize::MAX && k == last_k {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = nfu_str_hash(k);
        while cnt[s] != 0 && keys[s] != k {
            s = (s + 1) & 127;
        }
        if cnt[s] == 0 {
            if used == 64 {
                return false;
            }
            keys[s] = k;
            used += 1;
        }
        cnt[s] += 1;
        last_k = k;
        last_s = s;
    }
    'scan: for i in probe_end..n {
        let k = data[i];
        if last_s != usize::MAX && k == last_k {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = nfu_str_hash(k);
        loop {
            if cnt[s] == 0 {
                if used == 64 {
                    p = i;
                    break 'scan;
                }
                keys[s] = k;
                cnt[s] = 1;
                used += 1;
                last_k = k;
                last_s = s;
                break;
            }
            if keys[s] == k {
                cnt[s] += 1;
                last_k = k;
                last_s = s;
                break;
            }
            s = (s + 1) & 127;
        }
    }
    // Reject if too much unsorted tail (would not save work).
    if p < n - (n >> 2) {
        return false;
    }
    // Compact and insertion-sort the <= 64 unique (key, count) pairs.
    let mut pairs: [(&'a str, usize); 64] = [("", 0); 64];
    let mut m = 0usize;
    for s in 0..128 {
        if cnt[s] != 0 {
            pairs[m] = (keys[s], cnt[s]);
            m += 1;
        }
    }
    for i in 1..m {
        let cur = pairs[i];
        let mut j = i;
        while j > 0 && cur.0 < pairs[j - 1].0 {
            pairs[j] = pairs[j - 1];
            j -= 1;
        }
        pairs[j] = cur;
    }
    if p == n {
        let mut w = 0usize;
        for &(k, c) in &pairs[..m] {
            data[w..w + c].fill(k);
            w += c;
        }
        return true;
    }
    // Sort the fresh tail in-place at data[p..n], then merge forward into data[0..n]!
    body(&mut data[p..n], scratch);
    let mut w = 0usize;
    let mut t = p;
    for &(k, c) in &pairs[..m] {
        while t < n && data[t] < k {
            data[w] = data[t];
            w += 1;
            t += 1;
        }
        data[w..w + c].fill(k);
        w += c;
    }
    while t < n {
        data[w] = data[t];
        w += 1;
        t += 1;
    }
    true
}

/// Shared front probe for the two cold specialists below: 32 sampled positions
/// each compare one adjacent pair and hash the left string (already loaded),
/// so random inputs pay for a single pass over 64 strings. Few descents send
/// the input to `nsl_try`; a repeated hash sends it to `fus_count`.
#[inline(never)]
fn front_try(data: &mut [&str]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    if data[0] <= data[1] && data[n - 2] <= data[n - 1] && data.windows(2).all(|p| p[0] <= p[1]) {
        return true;
    }
    if data[0] >= data[1] && data[n - 2] >= data[n - 1] && data.windows(2).all(|p| p[0] >= p[1]) {
        data.reverse();
        return true;
    }
    let step = (n - 1) / 32;
    let mut tab = [0u64; 64];
    let mut dup = 0u32;
    let mut desc = 0u32;
    for k in 0..32 {
        let i = k * step;
        let a = data[i];
        desc += (a > data[i + 1]) as u32;
        let h = fus_hash(a) | 1;
        let s = (h >> 58) as usize;
        dup += (tab[s] == h) as u32;
        tab[s] = h;
    }
    if desc <= 4 && nsl_try(data) {
        return true;
    }
    dup != 0 && fus_count(data)
}

#[inline(always)]
fn fus_hash(s: &str) -> u64 {
    let b = s.as_bytes();
    let n = b.len();
    let mut t = 0u64;
    if n >= 8 {
        let mut a = [0u8; 8];
        a.copy_from_slice(&b[n - 8..]);
        t = u64::from_le_bytes(a);
    } else {
        for &c in b {
            t = (t << 8) | c as u64;
        }
    }
    (t ^ (n as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

#[cold]
#[inline(never)]
fn fus_count(data: &mut [&str]) -> bool {
    let mut keys = [""; 2048];
    let mut cnt = [0u32; 2048];
    let mut used = 0usize;
    for (pos, &x) in data.iter().enumerate() {
        let mut s = (fus_hash(x) >> 53) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 1024 || (pos >= 256 && used * 2 > pos) {
                    return false;
                }
                keys[s] = x;
                cnt[s] = 1;
                used += 1;
                break;
            }
            if keys[s] == x {
                cnt[s] += 1;
                break;
            }
            s = (s + 1) & 2047;
        }
    }
    let mut uk = [""; 1024];
    let mut uc = [0u32; 1024];
    let mut m = 0usize;
    for s in 0..2048 {
        if cnt[s] != 0 {
            uk[m] = keys[s];
            uc[m] = cnt[s];
            m += 1;
        }
    }
    for &gap in &[701usize, 301, 132, 57, 23, 10, 4, 1] {
        if gap >= m {
            continue;
        }
        for i in gap..m {
            let k = uk[i];
            let c = uc[i];
            let mut j = i;
            while j >= gap && uk[j - gap] > k {
                uk[j] = uk[j - gap];
                uc[j] = uc[j - gap];
                j -= gap;
            }
            uk[j] = k;
            uc[j] = c;
        }
    }
    let mut w = 0usize;
    for j in 0..m {
        let c = uc[j] as usize;
        data[w..w + c].fill(uk[j]);
        w += c;
    }
    true
}

/// Nearly sorted inputs (a few short-range swaps): 255 sampled adjacent pairs
/// (the first 64 with <= 8) must show <= 24 descents (not all in the last quarter), then a straight
/// insertion sort runs while it has moved at most 2i + 4096 references by
/// position i. Past that it stops; the slice is still a permutation of
/// the input and the regular sort takes over.
#[cold]
#[inline(never)]
fn nsl_try(data: &mut [&str]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let step = (n - 1) / 256;
    let mut desc = 0usize;
    // Random inputs descend at about half the pairs: bail after 64 samples.
    for k in 0..64 {
        let i = k * step;
        desc += (data[i] > data[i + 1]) as usize;
    }
    if desc > 8 {
        return false;
    }
    let mut head = desc;
    for k in 64..255 {
        let i = k * step;
        let d = (data[i] > data[i + 1]) as usize;
        desc += d;
        if k < 192 {
            head += d;
        }
    }
    // Descents only in the last quarter: a sorted run with an appended tail.
    if desc > 24 || head == 0 {
        return false;
    }
    nsl_insert(data)
}

#[cold]
#[inline(never)]
fn nsl_insert(data: &mut [&str]) -> bool {
    let n = data.len();
    let mut moves = 0usize;
    for i in 1..n {
        let x = data[i];
        if x < data[i - 1] {
            let mut j = i;
            while j > 0 && data[j - 1] > x {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
            moves += i - j;
            // Local disorder costs O(1) moves per position; a far-reaching tail does not.
            if moves > 2 * i + 4096 {
                return false;
            }
        }
    }
    true
}

//! MSD string radix sort with carried references and scratch-backed bucket indices.
//! Fixed control stacks and caller scratch keep heap allocation at zero.

#[inline(never)]
fn sort_str_100m_100m_body(data: &mut [&str], scratch: &mut [u8]) {
    if data.len() >= 4 * FEW_CAP {
        if data.windows(2).all(|p| p[0] <= p[1]) {
            return;
        }
        if data.windows(2).all(|p| p[0] >= p[1]) {
            data.reverse();
            return;
        }
        if few_distinct(data) || few_distinct_big(data, scratch) {
            return;
        }
    }
    sort_rest(data, scratch);
}

// The general path keeps its large stack workspace out of the wrapper frame.
#[inline(never)]
fn sort_rest(data: &mut [&str], scratch: &mut [u8]) {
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
    // Fixed workspace independent of input length, within the 256 KiB stack cap.
    let mut local_scratch = [0u8; 192 * 1024];
    let mut stack = [(0usize, 0usize, 0usize); 512];
    let mut used = 1;
    stack[0] = (0, data.len(), 0);
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth) = stack[used];
        let slice = &mut data[lo..hi];
        if slice.len() > 32 && slice.len() <= local_scratch.len() / 5 {
            buffered_sort_str_100m_100m(slice, &mut local_scratch, depth);
            continue;
        }
        if slice.len() > 32 && slice.len() <= 65536 && scratch.len() / 5 >= slice.len() {
            buffered_sort_str_100m_100m(slice, scratch, depth);
            continue;
        }
        if slice.len() <= 32 {
            insertion(slice, depth);
            continue;
        }

        // Valid UTF-8 bytes are at most 244; byte + 1 and the end marker fit u8.
        let wide_available = scratch.len() >= 49152;
        let cache = if scratch.len() >= slice.len() {
            &mut scratch[..slice.len()]
        } else {
            &mut scratch[..0]
        };
        let initial_depth = depth;
        depth = common_prefix(&slice[..slice.len().min(16)], initial_depth);
        let mut ends = [0usize; 257];
        let mut minimum = 256;
        let mut maximum = 0;
        let mut extra = [[0usize; 257]; 3];
        if !prefix_histogram(
            slice,
            initial_depth,
            depth,
            true,
            &mut ends,
            &mut extra,
            cache,
        ) {
            // A later string shortened the sampled prefix: recompute it exactly.
            depth = common_prefix(slice, initial_depth);
            ends.fill(0);
            extra.fill([0; 257]);
            prefix_histogram(
                slice,
                initial_depth,
                depth,
                false,
                &mut ends,
                &mut extra,
                cache,
            );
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
        let alphabet = ends.iter().filter(|&&count| count != 0).count();
        if wide_available
            && cache.is_empty()
            && slice.len() >= 262144
            && slice.len() <= u32::MAX as usize
            && alphabet <= 16
            && wide_second_varies(slice, depth)
        {
            let mut ranks = [0usize; 257];
            let mut rank = 0;
            for byte in 0..257 {
                if ends[byte] != 0 {
                    ranks[byte] = rank;
                    rank += 1;
                }
            }
            let bucket_count = alphabet * 256;
            wide_partition(slice, &mut scratch[..49152], depth, &ranks);
            let mut start = 0;
            for bucket in 0..bucket_count {
                let end = wide_get(scratch, bucket) as usize;
                if end - start > 1 && bucket & 255 != 0 {
                    if end - start <= (192 * 1024) / 5 {
                        buffered_sort_str_100m_100m(
                            &mut slice[start..end],
                            &mut local_scratch,
                            depth + 2,
                        );
                    } else if used < stack.len() {
                        stack[used] = (lo + start, lo + end, depth + 2);
                        used += 1;
                    } else {
                        heapsort(&mut slice[start..end]);
                    }
                }
                start = end;
            }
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
            // Refill finished lanes immediately, keeping independent chains in
            // flight instead of waiting for the slowest chain in each batch.
            if slice.len() >= 4096 && ends[bucket] - next[bucket] >= 32 {
                let base = next[bucket];
                let mut holes: [usize; 32] = core::array::from_fn(|lane| base + lane);
                let mut values: [&str; 32] = core::array::from_fn(|lane| slice[base + lane]);
                let mut destinations: [usize; 32] = core::array::from_fn(|lane| {
                    cached_digit(cache, base + lane, values[lane], depth)
                });
                next[bucket] += 32;
                let mut active = 32;
                while active != 0 {
                    for lane in 0..32 {
                        if holes[lane] == usize::MAX {
                            continue;
                        }
                        let dest = destinations[lane];
                        if dest == bucket {
                            slice[holes[lane]] = values[lane];
                            // Already placed references need no carried cycle.
                            while next[bucket] < ends[bucket]
                                && cached_digit(cache, next[bucket], slice[next[bucket]], depth)
                                    == bucket
                            {
                                next[bucket] += 1;
                            }
                            if next[bucket] < ends[bucket] {
                                holes[lane] = next[bucket];
                                values[lane] = slice[next[bucket]];
                                next[bucket] += 1;
                                destinations[lane] =
                                    cached_digit(cache, holes[lane], values[lane], depth);
                            } else {
                                holes[lane] = usize::MAX;
                                active -= 1;
                            }
                        } else {
                            values[lane] = core::mem::replace(&mut slice[next[dest]], values[lane]);
                            next[dest] += 1;
                            destinations[lane] =
                                cached_digit(cache, next[dest] - 1, values[lane], depth);
                        }
                    }
                }
            }
            while next[bucket] < ends[bucket] {
                let index = next[bucket];
                let mut value = slice[index];
                let mut destination = cached_digit(cache, index, value, depth);
                if destination != bucket {
                    // Carry the displaced reference through the cycle: each
                    // destination is written once instead of swapping through
                    // the source slot on every hop.
                    while destination != bucket {
                        value = core::mem::replace(&mut slice[next[destination]], value);
                        next[destination] += 1;
                        destination = cached_digit(cache, next[destination] - 1, value, depth);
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

#[inline(never)]
pub fn buffered_sort_str_100m_100m(data: &mut [&str], scratch: &mut [u8], initial_depth: usize) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n > 65536 || scratch.len() / 5 < n {
        buffered_introsort(data);
        return;
    }
    if n >= 128 && n <= u16::MAX as usize && n <= scratch.len() / 8 {
        if cached_prefix_sort(data, scratch, initial_depth) { return; }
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
    let mut stack = [(0usize, 0usize, 0usize); 64];
    stack[0] = (0, n, initial_depth);
    let mut sp = 1;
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
                while j > lo
                    && (key < keys[j - lo - 1]
                        || (key == keys[j - lo - 1]
                            && data[value].as_bytes()[depth..]
                                < data[buffered_get_index(indices, j - 1)].as_bytes()[depth..]))
                {
                    buffered_set_index(indices, j, buffered_get_index(indices, j - 1));
                    keys[j - lo] = keys[j - lo - 1];
                    j -= 1;
                }
                buffered_set_index(indices, j, value);
                keys[j - lo] = key;
            }
            continue;
        }
        let initial_depth = depth;
        depth = indexed_prefix(data, indices, lo, (lo + 16).min(hi), depth);
        let mut counts = [0usize; 257];
        let mut min_bucket = 256;
        let mut max_bucket = 0;
        let prefix = &data[buffered_get_index(indices, lo)].as_bytes()[initial_depth..depth];
        let mut valid = true;
        for i in lo..hi {
            let value = data[buffered_get_index(indices, i)];
            if depth > initial_depth && value.as_bytes().get(initial_depth..depth) != Some(prefix) {
                valid = false;
                break;
            }
            let bucket = buffered_digit(value, depth);
            digits[i] = bucket as u8;
            counts[bucket] += 1;
            min_bucket = min_bucket.min(bucket);
            max_bucket = max_bucket.max(bucket);
        }
        if !valid {
            depth = indexed_prefix(data, indices, lo, hi, initial_depth);
            counts.fill(0);
            min_bucket = 256;
            max_bucket = 0;
            for i in lo..hi {
                let bucket = buffered_digit(data[buffered_get_index(indices, i)], depth);
                digits[i] = bucket as u8;
                counts[bucket] += 1;
                min_bucket = min_bucket.min(bucket);
                max_bucket = max_bucket.max(bucket);
            }
        }
        if max_bucket == 0 {
            continue;
        }
        let mut ends = [0usize; 257];
        let mut position = lo;
        for bucket in min_bucket..=max_bucket {
            ends[bucket] = position;
            position += counts[bucket];
        }
        for i in lo..hi {
            let value = buffered_get_index(indices, i);
            let bucket = digits[i] as usize;
            buffered_set_index(temporary, ends[bucket], value);
            ends[bucket] += 1;
        }
        indices[lo * 2..hi * 2].copy_from_slice(&temporary[lo * 2..hi * 2]);
        for bucket in min_bucket.max(1)..=max_bucket {
            if counts[bucket] > 1 {
                if sp == stack.len() {
                    buffered_introsort(data);
                    return;
                }
                stack[sp] = (ends[bucket] - counts[bucket], ends[bucket], depth + 1);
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
        while at + 8 <= common && first[at..at + 8] == bytes[at..at + 8] {
            at += 8;
        }
        while at < common && first[at] == bytes[at] {
            at += 1;
        }
        common = at;
        if common == depth {
            break;
        }
    }
    common
}

#[inline(always)]
fn prefix_histogram(
    data: &[&str],
    initial_depth: usize,
    depth: usize,
    verify: bool,
    counts: &mut [usize; 257],
    extra: &mut [[usize; 257]; 3],
    cache: &mut [u8],
) -> bool {
    let prefix = &data[0].as_bytes()[initial_depth..depth];
    let mut chunks = data.chunks_exact(4);
    let mut offset = 0;
    for values in &mut chunks {
        if verify
            && depth > initial_depth
            && values
                .iter()
                .any(|value| value.as_bytes().get(initial_depth..depth) != Some(prefix))
        {
            return false;
        }
        let buckets = [
            digit(values[0], depth),
            digit(values[1], depth),
            digit(values[2], depth),
            digit(values[3], depth),
        ];
        if !cache.is_empty() {
            for lane in 0..4 {
                cache[offset + lane] = buckets[lane] as u8;
            }
        }
        offset += 4;
        counts[buckets[0]] += 1;
        extra[0][buckets[1]] += 1;
        extra[1][buckets[2]] += 1;
        extra[2][buckets[3]] += 1;
    }
    for value in chunks.remainder() {
        if verify
            && depth > initial_depth
            && value.as_bytes().get(initial_depth..depth) != Some(prefix)
        {
            return false;
        }
        let bucket = digit(value, depth);
        if !cache.is_empty() {
            cache[offset] = bucket as u8;
        }
        offset += 1;
        counts[bucket] += 1;
    }
    true
}

#[inline(always)]
fn indexed_prefix(data: &[&str], indices: &[u8], lo: usize, hi: usize, depth: usize) -> usize {
    let first = data[buffered_get_index(indices, lo)].as_bytes();
    let mut common = first.len();
    for i in lo + 1..hi {
        let bytes = data[buffered_get_index(indices, i)].as_bytes();
        common = common.min(bytes.len());
        let mut at = depth;
        while at + 8 <= common && first[at..at + 8] == bytes[at..at + 8] {
            at += 8;
        }
        while at < common && first[at] == bytes[at] {
            at += 1;
        }
        common = at;
        if common == depth {
            break;
        }
    }
    common
}

#[inline(always)]
fn cached_digit(cache: &[u8], index: usize, value: &str, depth: usize) -> usize {
    if cache.is_empty() {
        digit(value, depth)
    } else {
        cache[index] as usize
    }
}

#[inline(always)]
fn wide_digit(value: &str, depth: usize, ranks: &[usize; 257]) -> usize {
    // The entry condition proves ranks are below 16. The mask also exposes the
    // fixed table bound to the optimizer without unchecked memory access.
    ((ranks[digit(value, depth)] << 8) | digit(value, depth + 1)) & 4095
}
#[inline(never)]
fn wide_partition(data: &mut [&str], scratch: &mut [u8], depth: usize, ranks: &[usize; 257]) {
    scratch.fill(0);
    let (ends, rest) = scratch.split_at_mut(16384);
    let (next, extra) = rest.split_at_mut(16384);
    let mut chunks = data.chunks_exact(2);
    for values in &mut chunks {
        wide_inc(ends, wide_digit(values[0], depth, ranks));
        wide_inc(extra, wide_digit(values[1], depth, ranks));
    }
    for value in chunks.remainder() {
        wide_inc(ends, wide_digit(value, depth, ranks));
    }
    let mut sum = 0u32;
    for bucket in 0..4096 {
        wide_set(next, bucket, sum);
        sum += wide_get(ends, bucket) + wide_get(extra, bucket);
        wide_set(ends, bucket, sum);
    }
    for bucket in 0..4096 {
        let end = wide_get(ends, bucket) as usize;
        let mut cursor = wide_get(next, bucket) as usize;
        if end - cursor >= 32 {
            let mut holes: [usize; 32] = core::array::from_fn(|i| cursor + i);
            let mut values: [&str; 32] = core::array::from_fn(|i| data[cursor + i]);
            let mut destinations = values.map(|v| wide_digit(v, depth, ranks));
            cursor += 32;
            wide_set(next, bucket, cursor as u32);
            let mut active = 32;
            while active != 0 {
                for lane in 0..32 {
                    if holes[lane] == usize::MAX {
                        continue;
                    }
                    let dest = destinations[lane] & 4095;
                    if dest == bucket {
                        data[holes[lane]] = values[lane];
                        cursor = wide_get(next, bucket) as usize;
                        while cursor < end && wide_digit(data[cursor], depth, ranks) == bucket {
                            cursor += 1;
                        }
                        if cursor < end {
                            holes[lane] = cursor;
                            values[lane] = data[cursor];
                            destinations[lane] = wide_digit(values[lane], depth, ranks);
                            cursor += 1;
                        } else {
                            holes[lane] = usize::MAX;
                            active -= 1;
                        }
                        wide_set(next, bucket, cursor as u32);
                    } else {
                        let pos = wide_get(next, dest) as usize;
                        values[lane] = core::mem::replace(&mut data[pos], values[lane]);
                        wide_inc(next, dest);
                        destinations[lane] = wide_digit(values[lane], depth, ranks);
                    }
                }
            }
        }
        cursor = wide_get(next, bucket) as usize;
        while cursor < end {
            let mut value = data[cursor];
            let mut dest = wide_digit(value, depth, ranks);
            while dest != bucket {
                let pos = wide_get(next, dest) as usize;
                value = core::mem::replace(&mut data[pos], value);
                wide_inc(next, dest);
                dest = wide_digit(value, depth, ranks);
            }
            data[cursor] = value;
            cursor += 1;
            wide_set(next, bucket, cursor as u32);
        }
    }
}

// Sampling chooses only the radix width; both paths sort every value exactly.
#[inline(always)]
fn wide_second_varies(data: &[&str], depth: usize) -> bool {
    let mut second = [usize::MAX; 257];
    for i in 0..64 {
        let value = data[i * (data.len() / 64)];
        let first = digit(value, depth);
        let next = digit(value, depth + 1);
        if second[first] != usize::MAX && second[first] != next {
            return true;
        }
        second[first] = next;
    }
    false
}

#[inline(always)]
fn wide_get(table: &[u8], index: usize) -> u32 {
    u32::from_ne_bytes(table[index * 4..index * 4 + 4].try_into().unwrap())
}
#[inline(always)]
fn wide_set(table: &mut [u8], index: usize, value: u32) {
    table[index * 4..index * 4 + 4].copy_from_slice(&value.to_ne_bytes());
}
#[inline(always)]
fn wide_inc(table: &mut [u8], index: usize) {
    wide_set(table, index, wide_get(table, index) + 1);
}

// Cache comparison prefixes once; radix passes subsequently touch compact keys
// and indices rather than chasing the original string pointers repeatedly.
#[inline(never)]
fn cached_prefix_sort(data: &mut [&str], scratch: &mut [u8], initial_depth: usize) -> bool {
    let n = data.len();
    let depth = common_prefix(data, initial_depth);
    if data.iter().all(|v| v.len() == depth) {
        return true;
    }
    let mut sample = [0u64; 4];
    let mut distinct = 0;
    for i in 0..64 {
        let suffix = &data[i * (n - 1) / 63].as_bytes()[depth..];
        let mut bytes = [0u8; 4];
        let len = suffix.len().min(4);
        bytes[..len].copy_from_slice(&suffix[..len]);
        let key = u32::from_be_bytes(bytes);
        // Collisions only underestimate diversity and select the existing
        // indexed fallback; exact suffix comparisons still resolve all ties.
        let hash = (key ^ (key >> 16)).wrapping_mul(0x9e3779b1) >> 24;
        let mask = 1u64 << (hash & 63);
        let word = &mut sample[(hash >> 6) as usize];
        distinct += usize::from(*word & mask == 0);
        *word |= mask;
    }
    if distinct < 48 {
        return false;
    }
    if n >= 512 && interval_prefix_sort(data, scratch, depth) {
        return true;
    }
    let (mut indices, rest) = scratch.split_at_mut(n * 2);
    let (mut temporary, rest) = rest.split_at_mut(n * 2);
    let keys = &mut rest[..n * 4];
    let mut histograms = [[0u16; 256]; 4];
    let mut different = 0u32;
    let mut first = 0u32;
    for (i, value) in data.iter().enumerate() {
        let suffix = &value.as_bytes()[depth..];
        let mut bytes = [0u8; 4];
        let len = suffix.len().min(4);
        bytes[..len].copy_from_slice(&suffix[..len]);
        let key = u32::from_be_bytes(bytes);
        if i == 0 {
            first = key;
        }
        different |= key ^ first;
        keys[i * 4..i * 4 + 4].copy_from_slice(&key.to_ne_bytes());
        buffered_set_index(indices, i, i);
        for pass in 0..4 {
            histograms[pass][((key >> (pass * 8)) & 255) as usize] += 1;
        }
    }
    for pass in 0..4 {
        let shift = pass * 8;
        if (different >> shift) & 255 == 0 {
            continue;
        }
        let counts = &mut histograms[pass];
        let mut sum = 0u16;
        for count in counts.iter_mut() {
            let next = sum + *count;
            *count = sum;
            sum = next;
        }
        for i in 0..n {
            let index = buffered_get_index(indices, i);
            let bucket = ((cached_prefix_key(keys, index) >> shift) & 255) as usize;
            buffered_set_index(temporary, counts[bucket] as usize, index);
            counts[bucket] += 1;
        }
        core::mem::swap(&mut indices, &mut temporary);
    }
    // Zero padding preserves lexicographic ordering, but an ended string and
    // embedded NUL bytes can share a key. Resolve all equal-key groups exactly.
    let mut lo = 0;
    while lo < n {
        let key = cached_prefix_key(keys, buffered_get_index(indices, lo));
        let mut hi = lo + 1;
        while hi < n && cached_prefix_key(keys, buffered_get_index(indices, hi)) == key {
            hi += 1;
        }
        if hi - lo > 1 {
            prefix_tie_sort(&mut indices[lo * 2..hi * 2], data, depth);
        }
        lo = hi;
    }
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
    true
}
#[inline(always)]
fn cached_prefix_key(keys: &[u8], index: usize) -> u32 {
    u32::from_ne_bytes(keys[index * 4..index * 4 + 4].try_into().unwrap())
}
#[inline(always)]
fn prefix_index_less(indices: &[u8], a: usize, b: usize, data: &[&str], depth: usize) -> bool {
    data[buffered_get_index(indices, a)].as_bytes()[depth..]
        < data[buffered_get_index(indices, b)].as_bytes()[depth..]
}
#[inline(always)]
fn prefix_index_swap(indices: &mut [u8], a: usize, b: usize) {
    let x = buffered_get_index(indices, a);
    let y = buffered_get_index(indices, b);
    buffered_set_index(indices, a, y);
    buffered_set_index(indices, b, x);
}
fn prefix_tie_sort(indices: &mut [u8], data: &[&str], depth: usize) {
    let n = indices.len() / 2;
    if (1..n).all(|i| !prefix_index_less(indices, i, i - 1, data, depth)) {
        return;
    }
    if n <= 24 {
        for i in 1..n {
            let mut j = i;
            while j > 0 && prefix_index_less(indices, j, j - 1, data, depth) {
                prefix_index_swap(indices, j, j - 1);
                j -= 1;
            }
        }
        return;
    }
    for root in (0..n / 2).rev() {
        prefix_index_sift(indices, root, n, data, depth);
    }
    for end in (1..n).rev() {
        prefix_index_swap(indices, 0, end);
        prefix_index_sift(indices, 0, end, data, depth);
    }
}
fn prefix_index_sift(indices: &mut [u8], mut root: usize, end: usize, data: &[&str], depth: usize) {
    while root < end / 2 {
        let mut child = root * 2 + 1;
        if child + 1 < end && prefix_index_less(indices, child, child + 1, data, depth) {
            child += 1;
        }
        if !prefix_index_less(indices, root, child, data, depth) {
            break;
        }
        prefix_index_swap(indices, root, child);
        root = child;
    }
}

// Two short byte intervals per position can encode a four-byte prefix in
// sixteen bits. Samples choose the representation; every byte is validated.
#[inline(never)]
fn interval_prefix_sort(data: &mut [&str], scratch: &mut [u8], depth: usize) -> bool {
    let n = data.len();
    let mut present = [[0u64; 4]; 4];
    for i in 0..128 {
        let suffix = &data[i * (n - 1) / 127].as_bytes()[depth..];
        let mut bytes = [0u8; 4];
        let len = suffix.len().min(4);
        bytes[..len].copy_from_slice(&suffix[..len]);
        for pos in 0..4 {
            present[pos][(bytes[pos] >> 6) as usize] |= 1u64 << (bytes[pos] & 63);
        }
    }
    let mut maps = [[16u8; 256]; 4];
    for pos in 0..4 {
        let mut rank = 0u8;
        let mut groups = 0;
        for group in 0..16 {
            let bits = ((present[pos][group / 4] >> ((group % 4) * 16)) & 65535) as u16;
            if bits == 0 {
                continue;
            }
            groups += 1;
            if groups > 2 {
                return false;
            }
            let low = bits.trailing_zeros() as usize;
            let high = 15 - bits.leading_zeros() as usize;
            let width = high - low + 1;
            if rank as usize + width > 16 {
                return false;
            }
            for digit in low..=high {
                maps[pos][group * 16 + digit] = rank;
                rank += 1;
            }
        }
    }
    let (mut source, rest) = scratch.split_at_mut(n * 4);
    let mut output = &mut rest[..n * 4];
    let mut hist = [[0u16; 256]; 2];
    let mut first = 0u16;
    let mut different = 0u16;
    for (i, value) in data.iter().enumerate() {
        let suffix = &value.as_bytes()[depth..];
        let mut bytes = [0u8; 4];
        let len = suffix.len().min(4);
        bytes[..len].copy_from_slice(&suffix[..len]);
        let ranks = [
            maps[0][bytes[0] as usize],
            maps[1][bytes[1] as usize],
            maps[2][bytes[2] as usize],
            maps[3][bytes[3] as usize],
        ];
        if (ranks[0] | ranks[1] | ranks[2] | ranks[3]) & 16 != 0 {
            return false;
        }
        let key = ((ranks[0] as u16) << 12)
            | ((ranks[1] as u16) << 8)
            | ((ranks[2] as u16) << 4)
            | ranks[3] as u16;
        if i == 0 {
            first = key;
        }
        different |= key ^ first;
        let packed = ((key as u32) << 16) | i as u32;
        source[i * 4..i * 4 + 4].copy_from_slice(&packed.to_ne_bytes());
        hist[0][(key & 255) as usize] += 1;
        hist[1][(key >> 8) as usize] += 1;
    }
    for pass in 0..2 {
        if (different >> (pass * 8)) & 255 == 0 {
            continue;
        }
        let mut sum = 0u16;
        for count in &mut hist[pass] {
            let old = *count;
            *count = sum;
            sum += old;
        }
        for i in 0..n {
            let packed = interval_packed(source, i);
            let bucket = ((packed >> (16 + pass * 8)) & 255) as usize;
            let at = hist[pass][bucket] as usize;
            output[at * 4..at * 4 + 4].copy_from_slice(&packed.to_ne_bytes());
            hist[pass][bucket] += 1;
        }
        core::mem::swap(&mut source, &mut output);
    }
    // Order-preserving ranks retain the original four-byte prefix equality.
    // Resolve padding/NUL collisions with the existing exact suffix sorter.
    for i in 0..n {
        buffered_set_index(output, i, interval_packed(source, i) as u16 as usize);
    }
    let mut lo = 0;
    while lo < n {
        let key = interval_packed(source, lo) >> 16;
        let mut hi = lo + 1;
        while hi < n && interval_packed(source, hi) >> 16 == key {
            hi += 1;
        }
        if hi - lo > 1 {
            prefix_tie_sort(&mut output[lo * 2..hi * 2], data, depth);
        }
        lo = hi;
    }
    for i in 0..n {
        let mut next = buffered_get_index(output, i);
        if next == i {
            continue;
        }
        let saved = data[i];
        let mut current = i;
        while next != i {
            data[current] = data[next];
            buffered_set_index(output, current, current);
            current = next;
            next = buffered_get_index(output, current);
        }
        data[current] = saved;
        buffered_set_index(output, current, current);
    }
    true
}
#[inline(always)]
fn interval_packed(bytes: &[u8], i: usize) -> u32 {
    u32::from_ne_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
}

// Inputs with at most 4096 distinct strings: count them in a stack hash
// table, sort only the distinct values, then rewrite the slice by runs.
// Too many distinct values aborts early with the slice untouched.
const FEW_CAP: usize = 4096;
const FEW_SLOTS: usize = 8192;

#[inline(always)]
fn few_hash(s: &[u8]) -> usize {
    let n = s.len();
    let mut h = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut word = |b: &[u8]| {
        let mut w = [0u8; 8];
        w[..b.len()].copy_from_slice(b);
        h = (h.rotate_left(23) ^ u64::from_le_bytes(w)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    };
    if n <= 16 {
        word(&s[..n.min(8)]);
        word(&s[n.min(8)..]);
    } else {
        word(&s[..8]);
        word(&s[n - 16..n - 8]);
        word(&s[n - 8..]);
    }
    h ^= h >> 31;
    (h.wrapping_mul(0xc4ce_b9fe_1a85_ec53) >> 40) as usize
}

#[inline(never)]
fn few_distinct(data: &mut [&str]) -> bool {
    let n = data.len();
    if n < 4 * FEW_CAP || n > u32::MAX as usize {
        return false;
    }
    let mut slots = [u16::MAX; FEW_SLOTS];
    let mut reps: [&str; FEW_CAP] = [""; FEW_CAP];
    let mut counts = [0u32; FEW_CAP];
    let mut d = 0usize;
    for (i, &s) in data.iter().enumerate() {
        if i == 2048 && d > 1900 {
            return false;
        }
        let mut h = few_hash(s.as_bytes()) & (FEW_SLOTS - 1);
        loop {
            let id = slots[h] as usize;
            if id == u16::MAX as usize {
                if d == FEW_CAP {
                    return false;
                }
                slots[h] = d as u16;
                reps[d] = s;
                counts[d] = 1;
                d += 1;
                break;
            }
            if reps[id] == s {
                counts[id] += 1;
                break;
            }
            h = (h + 1) & (FEW_SLOTS - 1);
        }
    }
    // Order the distinct values by index with a bottom-up merge sort.
    let mut ids = [0u16; FEW_CAP];
    let mut tmp = [0u16; FEW_CAP];
    for (i, id) in ids[..d].iter_mut().enumerate() {
        *id = i as u16;
    }
    let mut width = 1;
    while width < d {
        let mut lo = 0;
        while lo < d {
            let mid = (lo + width).min(d);
            let hi = (lo + 2 * width).min(d);
            let (mut i, mut j, mut k) = (lo, mid, lo);
            while i < mid && j < hi {
                if reps[ids[j] as usize] < reps[ids[i] as usize] {
                    tmp[k] = ids[j];
                    j += 1;
                } else {
                    tmp[k] = ids[i];
                    i += 1;
                }
                k += 1;
            }
            tmp[k..k + mid - i].copy_from_slice(&ids[i..mid]);
            k += mid - i;
            tmp[k..k + hi - j].copy_from_slice(&ids[j..hi]);
            lo = hi;
        }
        ids[..d].copy_from_slice(&tmp[..d]);
        width *= 2;
    }
    let mut at = 0usize;
    for &id in ids[..d].iter() {
        let c = counts[id as usize] as usize;
        data[at..at + c].fill(reps[id as usize]);
        at += c;
    }
    true
}

// Larger distinct sets: a sampled probe looks for repeated strings, then an
// open-addressing table of u32 positions in caller scratch finds one
// representative per distinct string. Representatives are swapped to the
// front and sorted with the general path, counts are rebuilt by a second
// table pass, and runs are filled from the largest value down so every
// representative is read before it is overwritten. Every abort happens
// before the slice is modified.
#[inline(always)]
fn fb_get(s: &[u8], i: usize) -> u32 {
    u32::from_ne_bytes(s[i * 4..i * 4 + 4].try_into().unwrap())
}

#[inline(always)]
fn fb_set(s: &mut [u8], i: usize, v: u32) {
    let d: &mut [u8; 4] = (&mut s[i * 4..i * 4 + 4]).try_into().unwrap();
    *d = v.to_ne_bytes();
}

#[inline(never)]
fn sample_repeats(data: &[&str]) -> bool {
    const M: usize = 4096;
    let stride = data.len() / M;
    let mut slots = [u32::MAX; 2 * M];
    let mut distinct = 0usize;
    for k in 0..M {
        let i = k * stride;
        let s = data[i];
        let mut h = few_hash(s.as_bytes()) & (2 * M - 1);
        loop {
            let p = slots[h];
            if p == u32::MAX {
                slots[h] = i as u32;
                distinct += 1;
                break;
            }
            if data[p as usize] == s {
                break;
            }
            h = (h + 1) & (2 * M - 1);
        }
    }
    distinct * 10 <= M * 9
}

#[inline(never)]
fn few_distinct_big(data: &mut [&str], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 1 << 18 || n >= u32::MAX as usize || !sample_repeats(data) {
        return false;
    }
    if few_distinct_mid(data, scratch) {
        return true;
    }
    // Table: slots (2 * cap) | pos-or-counts (cap), 12 bytes per entry.
    let mut cap = 1usize << 23;
    while cap > n / 2 || cap * 12 > scratch.len() {
        cap /= 2;
        if cap < 4096 {
            return false;
        }
    }
    let slots_n = 2 * cap;
    let mut d = 0usize;
    {
        let (slots, rest) = scratch.split_at_mut(slots_n * 4);
        let pos = &mut rest[..cap * 4];
        slots.fill(0xff);
        for i in 0..n {
            let s = data[i];
            let mut h = few_hash(s.as_bytes()) & (slots_n - 1);
            loop {
                let id = fb_get(slots, h);
                if id == u32::MAX {
                    if d == cap {
                        return false;
                    }
                    fb_set(slots, h, d as u32);
                    fb_set(pos, d, i as u32);
                    d += 1;
                    break;
                }
                if data[fb_get(pos, id as usize) as usize] == s {
                    break;
                }
                h = (h + 1) & (slots_n - 1);
            }
        }
        // Move representative k to position k; if position k held another
        // representative, record where it went.
        for k in 0..d {
            let p = fb_get(pos, k) as usize;
            if p == k {
                continue;
            }
            let here = data[k];
            let mut h = few_hash(here.as_bytes()) & (slots_n - 1);
            let other = loop {
                let o = fb_get(slots, h) as usize;
                if data[fb_get(pos, o) as usize] == here {
                    break o;
                }
                h = (h + 1) & (slots_n - 1);
            };
            data.swap(k, p);
            fb_set(pos, k, k as u32);
            if other != k && fb_get(pos, other) as usize == k {
                fb_set(pos, other, p as u32);
            }
        }
    }
    sort_rest(&mut data[..d], scratch);
    // Rebuild the table over the sorted representatives and count.
    let mut slots_n = 8;
    while slots_n < 2 * d {
        slots_n *= 2;
    }
    let (slots, rest) = scratch.split_at_mut(slots_n * 4);
    let counts = &mut rest[..d * 4];
    slots.fill(0xff);
    for k in 0..d {
        let mut h = few_hash(data[k].as_bytes()) & (slots_n - 1);
        while fb_get(slots, h) != u32::MAX {
            h = (h + 1) & (slots_n - 1);
        }
        fb_set(slots, h, k as u32);
        fb_set(counts, k, 1);
    }
    for i in d..n {
        let s = data[i];
        let mut h = few_hash(s.as_bytes()) & (slots_n - 1);
        loop {
            let id = fb_get(slots, h) as usize;
            if data[id] == s {
                let c = fb_get(counts, id);
                fb_set(counts, id, c + 1);
                break;
            }
            h = (h + 1) & (slots_n - 1);
        }
    }
    let mut end = n;
    for k in (0..d).rev() {
        let c = fb_get(counts, k) as usize;
        let v = data[k];
        data[end - c..end].fill(v);
        end -= c;
    }
    true
}

#[inline(never)]
fn few_distinct_mid(data: &mut [&str], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 1 << 18 || n >= u32::MAX as usize {
        return false;
    }
    // Layout: slots (2 * cap) | pos (cap) | counts (cap) | ids (cap) | tmp (cap).
    let mut cap = 1usize << 15;
    while cap > 8192 && cap * 4 * 6 > scratch.len() {
        cap /= 2;
    }
    if cap * 4 * 6 > scratch.len() {
        return false;
    }
    let slots_n = 2 * cap;
    let (slots, rest) = scratch.split_at_mut(slots_n * 4);
    let (pos, rest) = rest.split_at_mut(cap * 4);
    let (counts, rest) = rest.split_at_mut(cap * 4);
    let (ids, rest) = rest.split_at_mut(cap * 4);
    let tmp = &mut rest[..cap * 4];
    slots.fill(0xff);
    let mut d = 0usize;
    for i in 0..n {
        let s = data[i];
        let mut h = few_hash(s.as_bytes()) & (slots_n - 1);
        loop {
            let id = fb_get(slots, h);
            if id == u32::MAX {
                if d == cap {
                    return false;
                }
                fb_set(slots, h, d as u32);
                fb_set(pos, d, i as u32);
                fb_set(counts, d, 1);
                d += 1;
                break;
            }
            if data[fb_get(pos, id as usize) as usize] == s {
                let c = fb_get(counts, id as usize);
                fb_set(counts, id as usize, c + 1);
                break;
            }
            h = (h + 1) & (slots_n - 1);
        }
    }
    // Merge sort ids by their representative strings.
    for i in 0..d {
        fb_set(ids, i, i as u32);
    }
    let mut width = 1;
    while width < d {
        let mut lo = 0;
        while lo < d {
            let mid = (lo + width).min(d);
            let hi = (lo + 2 * width).min(d);
            let (mut i, mut j, mut k) = (lo, mid, lo);
            while i < mid && j < hi {
                let a = fb_get(ids, i);
                let b = fb_get(ids, j);
                if data[fb_get(pos, b as usize) as usize] < data[fb_get(pos, a as usize) as usize] {
                    fb_set(tmp, k, b);
                    j += 1;
                } else {
                    fb_set(tmp, k, a);
                    i += 1;
                }
                k += 1;
            }
            while i < mid {
                fb_set(tmp, k, fb_get(ids, i));
                i += 1;
                k += 1;
            }
            while j < hi {
                fb_set(tmp, k, fb_get(ids, j));
                j += 1;
                k += 1;
            }
            lo = hi;
        }
        ids[..d * 4].copy_from_slice(&tmp[..d * 4]);
        width *= 2;
    }
    // Swap the k-th smallest representative into position k. If position k
    // held another representative, record where it moved.
    for k in 0..d {
        let id = fb_get(ids, k) as usize;
        let p = fb_get(pos, id) as usize;
        if p == k {
            continue;
        }
        let here = data[k];
        let mut h = few_hash(here.as_bytes()) & (slots_n - 1);
        let other = loop {
            let o = fb_get(slots, h) as usize;
            if data[fb_get(pos, o) as usize] == here {
                break o;
            }
            h = (h + 1) & (slots_n - 1);
        };
        data.swap(k, p);
        fb_set(pos, id, k as u32);
        if other != id && fb_get(pos, other) as usize == k {
            fb_set(pos, other, p as u32);
        }
    }
    // Fill runs from the largest value down.
    let mut end = n;
    for k in (0..d).rev() {
        let id = fb_get(ids, k) as usize;
        let c = fb_get(counts, id) as usize;
        let v = data[k];
        data[end - c..end].fill(v);
        end -= c;
    }
    end == 0
}

/// Inputs that are several copies of one block sort only the first block, then
/// expand it; everything else takes the unchanged specialist body.
#[inline(never)]
fn sort_str_100m_100m_brp<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    let len = repeated_period_s(data);
    if len != 0 {
        sort_str_100m_100m_body(&mut data[..len], scratch);
        expand_repeated_s(data, len);
        return;
    }
    sort_str_100m_100m_body(data, scratch);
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

fn sort_str_100m_100m_hot_inner<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if nsl_try(data) {
        return;
    }
    if brp_try(data, scratch, sort_str_100m_100m_brp) {
        return;
    }
    sort_str_100m_100m_brp(data, scratch);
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
fn brp_try<'a>(data: &mut [&'a str], scratch: &mut [u8], body: fn(&mut [&'a str], &mut [u8])) -> bool {
    let n = data.len();
    if n < 65536 {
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

/// Nearly sorted inputs (a few short-range swaps): 255 sampled adjacent pairs
/// must show <= 24 descents (not all in the last quarter), then a straight
/// insertion sort runs while it has moved at most 2i + 4096 references by
/// position i. Past that it stops; the slice is still a permutation of
/// the input and the regular sort takes over.
#[inline(never)]
fn nsl_try(data: &mut [&str]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let step = (n - 1) / 256;
    let mut desc = 0usize;
    let mut head = 0usize;
    for k in 0..255 {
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

#[inline(never)]
#[inline(never)]
fn sort_str_100m_100m_opt_core(data: &mut [&str], scratch: &mut [u8]) {
    let w = hot_part(data);
    if w == data.len() {
        sort_str_100m_100m_hot_inner(data, scratch);
        return;
    }
    sort_str_100m_100m_hot_inner(&mut data[..w], scratch);
    hot_merge(data, w);
}

#[inline(always)]
fn hot_hash(s: &str) -> u64 {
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

/// Heavy hitters (zipf-like inputs, few-unique heads with a fresh tail): a
/// 128-key sample must repeat itself at least 32 times; keys seen twice or
/// more in it (up to 64) are hot. One pass moves every hot string behind the
/// rest and returns the split; nothing is held on the stack while the caller
/// sorts the rest, then `hot_merge` recounts the hot tail and merges it in
/// from the end. Returns n when the input is not skewed.
#[inline(never)]
fn hot_part(data: &mut [&str]) -> usize {
    let n = data.len();
    if n < 65536 {
        return n;
    }
    let mut sk = [""; 256];
    let mut sc = [0u32; 256];
    let step = n / 128;
    let mut rep = 0usize;
    for k in 0..128 {
        let x = data[k * step];
        let mut s = (hot_hash(x) >> 56) as usize;
        loop {
            if sc[s] == 0 {
                sk[s] = x;
                sc[s] = 1;
                break;
            }
            if sk[s] == x {
                sc[s] += 1;
                rep += 1;
                break;
            }
            s = (s + 1) & 255;
        }
    }
    if rep < 32 {
        return n;
    }
    hot_split(data, &sk, &sc)
}

#[cold]
#[inline(never)]
fn hot_split(data: &mut [&str], sk: &[&str; 256], sc: &[u32; 256]) -> usize {
    let mut hk = [""; 128];
    let mut hu = [false; 128];
    let mut m = 0usize;
    for s in 0..256 {
        if sc[s] >= 2 && m < 64 {
            let x = sk[s];
            let mut t = (hot_hash(x) >> 57) as usize;
            while hu[t] {
                t = (t + 1) & 127;
            }
            hu[t] = true;
            hk[t] = x;
            m += 1;
        }
    }
    let mut w = 0usize;
    for i in 0..data.len() {
        let x = data[i];
        let mut t = (hot_hash(x) >> 57) as usize;
        let mut hit = false;
        while hu[t] {
            if hk[t] == x {
                hit = true;
                break;
            }
            t = (t + 1) & 127;
        }
        if !hit {
            data.swap(w, i);
            w += 1;
        }
    }
    w
}

/// data[..w] is sorted and data[w..] holds at most 64 distinct strings:
/// count them, order the distinct ones, and merge backward into place.
#[cold]
#[inline(never)]
fn hot_merge(data: &mut [&str], w: usize) {
    let n = data.len();
    let mut hk = [""; 128];
    let mut hc = [0usize; 128];
    for i in w..n {
        let x = data[i];
        let mut t = (hot_hash(x) >> 57) as usize;
        loop {
            if hc[t] == 0 {
                hk[t] = x;
                hc[t] = 1;
                break;
            }
            if hk[t] == x {
                hc[t] += 1;
                break;
            }
            t = (t + 1) & 127;
        }
    }
    let mut hot = [("", 0usize); 128];
    let mut h = 0usize;
    for t in 0..128 {
        if hc[t] != 0 {
            hot[h] = (hk[t], hc[t]);
            h += 1;
        }
    }
    for a in 1..h {
        let x = hot[a];
        let mut b = a;
        while b > 0 && hot[b - 1].0 > x.0 {
            hot[b] = hot[b - 1];
            b -= 1;
        }
        hot[b] = x;
    }
    let mut i = w;
    let mut out = n;
    let mut j = h;
    while j > 0 {
        let (k, c) = hot[j - 1];
        while i > 0 && data[i - 1] > k {
            out -= 1;
            i -= 1;
            data[out] = data[i];
        }
        for _ in 0..c {
            out -= 1;
            data[out] = k;
        }
        j -= 1;
    }
}


#[inline(always)]
fn nw4_run0_gate(data: &[&str]) -> bool {
    let n = data.len();
    if n < 256 { return false; }
    let mut i = 1usize;
    if data[1] < data[0] {
        while i < n && i < 16 && data[i] <= data[i - 1] { i += 1; }
    } else {
        while i < n && i < 16 && data[i] >= data[i - 1] { i += 1; }
    }
    i >= 16
}

#[inline(never)]
pub fn sort_str_100m_100m(data: &mut [&str], scratch: &mut [u8]) {
    if nw4_run0_gate(data) && nw4_adaptive_str(data, scratch) {
        return;
    }
    sort_str_100m_100m_opt_core(data, scratch);
}

#[cold]
#[inline(never)]
fn nw4_adaptive_str<'a>(data: &mut [&'a str], scratch: &mut [u8]) -> bool {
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
        nw4_merge_runs_str(data, &mut ends, runs);
        return true;
    }

    if first_asc_end >= (n * 3) / 5 && first_asc_end < n {
        sort_str_100m_100m_opt_core(&mut data[first_asc_end..], scratch);
        nw4_merge_two_str(data, first_asc_end);
        return true;
    }

    if probe_runs == 0 && n >= 256 && nw4_sampled_ns_str(data) {
        if nw4_partial_ins_str(data, n / 2) {
            return true;
        }
    }

    false
}

#[inline(always)]
fn nw4_sampled_ns_str(data: &[&str]) -> bool {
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
fn nw4_partial_ins_str<'a>(data: &mut [&'a str], limit: usize) -> bool {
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
fn nw4_merge_runs_str<'a>(data: &mut [&'a str], ends: &mut [usize; 65], mut runs: usize) {
    while runs > 1 {
        let mut out = 0usize;
        let mut i = 0usize;
        while i + 1 < runs {
            let lo = ends[i];
            let mid = ends[i + 1];
            let hi = ends[i + 2];
            nw4_merge_two_str(&mut data[lo..hi], mid - lo);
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
fn nw4_merge_two_str<'a>(data: &mut [&'a str], mid: usize) {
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
            nw4_merge_two_str(&mut slice[a..c], l_len);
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


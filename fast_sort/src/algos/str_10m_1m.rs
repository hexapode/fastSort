//! MSD string radix sort with carried references and scratch-backed bucket indices.
//! Fixed control stacks and caller scratch keep heap allocation at zero.

#[inline(never)]
fn sort_str_10m_1m_body(data: &mut [&str], scratch: &mut [u8]) {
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
    if (1024..=16384).contains(&data.len()) && template_sort(data) {
        return;
    }
    if data.len() > 16384 && template_partition_sort(data, scratch) {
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
    let mut local_scratch = [0u8; 192 * 1024];
    let mut stack = [(0usize, 0usize, 0usize); 512];
    let mut used = 1;
    stack[0] = (0, data.len(), 0);
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth) = stack[used];
        let slice = &mut data[lo..hi];
        if slice.len() > 32 && slice.len() <= local_scratch.len() / 5 {
            buffered_sort_str_10m_1m(slice, &mut local_scratch, depth);
            continue;
        }
        if slice.len() > 32 && slice.len() <= 65536 && scratch.len() / 5 >= slice.len() {
            buffered_sort_str_10m_1m(slice, scratch, depth);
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

#[inline(never)]
pub fn buffered_sort_str_10m_1m(data: &mut [&str], scratch: &mut [u8], initial_depth: usize) {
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
    let mut stack = [(0usize, 0usize, 0usize); 512];
    stack[0] = (0, n, initial_depth);
    let mut sp = 1;
    while sp != 0 {
        sp -= 1;
        let (lo, hi, mut depth) = stack[sp];
        if hi - lo <= 24 {
            let mut keys = [0u64; 24];
            for i in lo..hi {
                let bytes = &data[buffered_get_index(indices, i)].as_bytes()[depth..];
                keys[i - lo] = if bytes.len() >= 8 {
                    u64::from_be_bytes(bytes[..8].try_into().unwrap())
                } else {
                    let mut prefix = [0u8; 8];
                    prefix[..bytes.len()].copy_from_slice(bytes);
                    u64::from_be_bytes(prefix)
                };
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
        let mut counts = [0usize; 257];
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
    let mut keys = [0u32; 16384];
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
    let mut a = [0u16; 16384];
    let mut b = [0u16; 16384];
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

#[inline(never)]
fn template_partition_sort(data: &mut [&str], scratch: &mut [u8]) -> bool {
    let n = data.len();
    let mut lookup = [u8::MAX; 256];
    let mut groups = [Template::default(); 16];
    let mut count = 0usize;
    let mut lengths = [0usize; 16];
    for i in 0..1024 {
        let bytes = data[i * (n - 1) / 1023].as_bytes();
        if bytes.len() < 7 {
            return false;
        }
        let slot = &mut lookup[tag(bytes)];
        if *slot == u8::MAX {
            if count == 15 {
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
    let mut split = [usize::MAX; 16];
    let mut other = [0u8; 16];
    let mut pivot = [0u8; 16];
    let base_count = count;
    for g in 0..base_count {
        let at = groups[g].prefix.len();
        if at == 0 {
            return false;
        }
        if lengths[g] - at <= 5 || count == 15 {
            continue;
        }
        let mut first = None;
        let mut second = None;
        let mut a = &[][..];
        let mut b = &[][..];
        let mut many = false;
        for i in 0..1024 {
            let bytes = data[i * (n - 1) / 1023].as_bytes();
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
    // Collect distinct alphabet bytes across tail positions 0..6
    let mut seen = [0u16; 16];
    for i in 0..1024 {
        let bytes = data[i * (n - 1) / 1023].as_bytes();
        let mut g = lookup[tag(bytes)] as usize;
        if split[g] != usize::MAX && bytes[split[g]] == pivot[g] {
            g = other[g] as usize;
        }
        let pos = groups[g].prefix.len();
        if pos + 5 > bytes.len() {
            return false;
        }
        for &byte in &bytes[pos..bytes.len()] {
            seen[(byte >> 4) as usize] |= 1 << (byte & 15);
        }
    }
    let mut codes = [16u8; 256];
    let mut alpha_rank = 0u8;
    for (high, &bits) in seen.iter().enumerate() {
        if bits == 0 {
            continue;
        }
        for low in bits.trailing_zeros()..(16 - bits.leading_zeros()) {
            if alpha_rank == 16 {
                return false;
            }
            codes[high * 16 + low as usize] = alpha_rank;
            alpha_rank += 1;
        }
    }
    let mut rank_to_group = [0usize; 16];
    for i in 0..count {
        let p = groups[i].prefix;
        let mut rank = 0u32;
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
        groups[i].rank = rank;
        groups[i].tail = lengths[i] - p.len();
        if groups[i].tail < 5 {
            return false;
        }
        rank_to_group[rank as usize] = i;
    }

    let classify = |value: &str| -> usize {
        let bytes = value.as_bytes();
        if bytes.is_empty() {
            return 255;
        }
        let mut g = lookup[tag(bytes)] as usize;
        if g >= 16 {
            return 255;
        }
        if split[g] != usize::MAX && bytes.get(split[g]) == Some(&pivot[g]) {
            g = other[g] as usize;
        }
        let group = &groups[g];
        let pos = group.prefix.len();
        if bytes.len() != pos + group.tail || !bytes.starts_with(group.prefix) {
            return 255;
        }
        let a = codes[bytes[pos] as usize];
        if a >= 16 {
            return 255;
        }
        ((group.rank as usize) << 4) | (a as usize)
    };

    let mut ends = [0usize; 256];
    let exceptions = match partition_any(data, scratch, &classify, &mut ends) {
        Some(exc) => exc,
        None => return false,
    };
    // Sort each regular bucket with recursive template sorting (handles buckets > 16384 AND rem_tail > 5!)
    let num_buckets = count * 16;
    let mut start = 0usize;
    for b in 0..num_buckets {
        let end = ends[b];
        let len = end - start;
        if len > 1 {
            let g = rank_to_group[b >> 4];
            let pos = groups[g].prefix.len() + 1;
            let rem_tail = groups[g].tail - 1;
            if len <= 24 {
                insertion(&mut data[start..end], pos);
            } else if len <= 24576 {
                if !template_sort_bucket(&mut data[start..end], pos, rem_tail, &codes) {
                    radix_sort(&mut data[start..end], scratch);
                }
            } else if !template_split_large(&mut data[start..end], pos, rem_tail, &codes, scratch) {
                radix_sort(&mut data[start..end], scratch);
            }
        }
        start = end;
    }

    if exceptions > 0 {
        merge_exceptions(data, n - exceptions);
    }
    true
}

#[inline(never)]
fn template_split_large(
    all: &mut [&str],
    init_pos: usize,
    init_rem: usize,
    codes: &[u8; 256],
    scratch: &mut [u8],
) -> bool {
    let mut stack = [(0usize, 0usize, 0usize, 0usize); 128];
    stack[0] = (0, all.len(), init_pos, init_rem);
    let mut sp = 1usize;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut pos, mut rem) = stack[sp];
        let slice = &mut all[lo..hi];
        let n = slice.len();
        if n <= 24 {
            insertion(slice, pos);
            continue;
        }
        // Skip common prefix bytes inside this bucket (critical for Zipf / few_unique / nearly_sorted!)
        let cp = common_prefix(&slice[..n.min(32)], pos);
        let mut verified = true;
        if cp > pos {
            let pref = &slice[0].as_bytes()[pos..cp];
            for &v in slice.iter() {
                if &v.as_bytes()[pos..cp] != pref {
                    verified = false;
                    break;
                }
            }
            if verified {
                let advance = cp - pos;
                pos = cp;
                rem = rem.saturating_sub(advance);
            } else {
                let exact_cp = common_prefix(slice, pos);
                let advance = exact_cp - pos;
                pos = exact_cp;
                rem = rem.saturating_sub(advance);
            }
        }
        if rem == 0 {
            continue;
        }
        if n <= 24576 && rem >= 1 {
            if template_sort_bucket(slice, pos, rem, codes) {
                continue;
            }
            return false;
        }
        // Partition in-place by byte at `pos` (only 16 active hex values -> fits in L1 cache!)
        let mut counts = [0usize; 16];
        for &v in slice.iter() {
            let c = codes[v.as_bytes()[pos] as usize];
            if c >= 16 {
                return false;
            }
            counts[c as usize] += 1;
        }
        let mut next = [0usize; 16];
        let mut ends = [0usize; 16];
        let mut sum = 0usize;
        for b in 0..16 {
            next[b] = sum;
            sum += counts[b];
            ends[b] = sum;
        }
        for bucket in 0..16 {
            while next[bucket] < ends[bucket] {
                let idx = next[bucket];
                let mut val = slice[idx];
                let mut dest = codes[val.as_bytes()[pos] as usize] as usize;
                if dest != bucket {
                    while dest != bucket {
                        let p = next[dest];
                        next[dest] = p + 1;
                        val = core::mem::replace(&mut slice[p], val);
                        dest = codes[val.as_bytes()[pos] as usize] as usize;
                    }
                    slice[idx] = val;
                }
                next[bucket] += 1;
            }
        }
        let mut s_lo = 0usize;
        for b in 0..16 {
            let s_hi = ends[b];
            let len = s_hi - s_lo;
            if len > 1 {
                if len <= 24 {
                    insertion(&mut slice[s_lo..s_hi], pos + 1);
                } else if len <= 24576 && rem - 1 >= 1 {
                    if !template_sort_bucket(&mut slice[s_lo..s_hi], pos + 1, rem - 1, codes) {
                        radix_sort(&mut slice[s_lo..s_hi], scratch);
                    }
                } else if sp < stack.len() {
                    stack[sp] = (lo + s_lo, lo + s_hi, pos + 1, rem - 1);
                    sp += 1;
                } else {
                    radix_sort(&mut slice[s_lo..s_hi], scratch);
                }
            }
            s_lo = s_hi;
        }
    }
    true
}

#[inline(never)]
fn template_sort_bucket(data: &mut [&str], mut pos: usize, mut rem_tail: usize, codes: &[u8; 256]) -> bool {
    let n = data.len();
    if rem_tail == 0 || n <= 1 {
        return true;
    }
    // Skip any common leading bytes inside this bucket
    if rem_tail > 4 {
        let cp = common_prefix(&data[..n.min(16)], pos);
        if cp > pos {
            let max_cp = cp.min(pos + rem_tail - 4);
            if max_cp > pos {
                let pref = &data[0].as_bytes()[pos..max_cp];
                let mut ok = true;
                for &v in data.iter() {
                    if &v.as_bytes()[pos..max_cp] != pref {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    let adv = max_cp - pos;
                    pos = max_cp;
                    rem_tail -= adv;
                }
            }
        }
    }
    let take = rem_tail.min(5);
    let complete = rem_tail <= 5;
    let mut keys = [0u32; 24576];
    let mut a = [0u16; 24576];
    let mut b = [0u16; 24576];

    if take <= 4 {
        // Ultra-fast 2-pass 8-bit LSD (16-bit key!)
        let mut h0 = [0u16; 256];
        let mut h1 = [0u16; 256];
        for (value, key) in data.iter().zip(keys.iter_mut()) {
            let tail = &value.as_bytes()[pos..pos + take];
            let mut k = 0u32;
            for &ch in tail {
                let c = codes[ch as usize];
                if c >= 16 { return false; }
                k = (k << 4) | c as u32;
            }
            *key = k;
            h0[(k & 255) as usize] += 1;
            h1[(k >> 8) as usize] += 1;
        }
        let mut s = 0u16;
        for x in &mut h0 { let c = *x; *x = s; s += c; }
        s = 0;
        for x in &mut h1 { let c = *x; *x = s; s += c; }
        for (i, &key) in keys[..n].iter().enumerate() {
            let p = &mut h0[(key & 255) as usize];
            b[*p as usize] = i as u16;
            *p += 1;
        }
        for &i in &b[..n] {
            let p = &mut h1[(keys[i as usize] >> 8) as usize];
            a[*p as usize] = i;
            *p += 1;
        }
    } else {
        // 3-pass 8-bit LSD (20-bit key!)
        let mut hist = [[0u16; 256]; 3];
        for (value, key) in data.iter().zip(keys.iter_mut()) {
            let tail = &value.as_bytes()[pos..pos + 5];
            let c0 = codes[tail[0] as usize];
            let c1 = codes[tail[1] as usize];
            let c2 = codes[tail[2] as usize];
            let c3 = codes[tail[3] as usize];
            let c4 = codes[tail[4] as usize];
            if (c0 | c1 | c2 | c3 | c4) >= 16 { return false; }
            let k = (c0 as u32) << 16 | (c1 as u32) << 12 | (c2 as u32) << 8 | (c3 as u32) << 4 | c4 as u32;
            *key = k;
            hist[0][(k & 255) as usize] += 1;
            hist[1][((k >> 8) & 255) as usize] += 1;
            hist[2][(k >> 16) as usize] += 1;
        }
        for row in &mut hist {
            let mut s = 0u16;
            for x in row { let c = *x; *x = s; s += c; }
        }
        for (i, &key) in keys[..n].iter().enumerate() {
            let p = &mut hist[0][(key & 255) as usize];
            a[*p as usize] = i as u16;
            *p += 1;
        }
        for &i in &a[..n] {
            let p = &mut hist[1][((keys[i as usize] >> 8) & 255) as usize];
            b[*p as usize] = i;
            *p += 1;
        }
        for &i in &b[..n] {
            let p = &mut hist[2][(keys[i as usize] >> 16) as usize];
            a[*p as usize] = i;
            *p += 1;
        }
    }
    if !complete {
        b[..n].copy_from_slice(&a[..n]);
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
        let next_pos = pos + take;
        let next_rem = rem_tail - take;
        let mut lo = 0;
        while lo < n {
            let key = keys[b[lo] as usize];
            let mut hi = lo + 1;
            while hi < n && keys[b[hi] as usize] == key {
                hi += 1;
            }
            if hi - lo > 1 {
                if hi - lo <= 24 {
                    insertion(&mut data[lo..hi], next_pos);
                } else if next_rem >= 1 {
                    // Use insertion/heapsort on small ties, or recurse? Avoid recursion for stack cap:
                    // ties after 5 hex digits on <=16384 strings are tiny!
                    heapsort(&mut data[lo..hi]);
                }
            }
            lo = hi;
        }
    }
    true
}

#[inline(never)]
fn partition_any<F: Fn(&str) -> usize>(
    data: &mut [&str],
    scratch: &mut [u8],
    classify: &F,
    ends: &mut [usize; 256],
) -> Option<usize> {
    let n = data.len();
    if n <= 196608 {
        return partition_stack_cached(data, classify, ends);
    }
    if scratch.len() >= n {
        return partition_scratch_cached(data, &mut scratch[..n], classify, ends);
    }
    // Zero-scratch 4-lane overlapped American Flag partition for huge inputs (100m/1g/10g with 1k/1m scratch)
    let mut counts = [0usize; 256];
    for &v in data.iter() {
        counts[classify(v)] += 1;
    }
    let exceptions = counts[255];
    if exceptions > 512 {
        return None;
    }
    let mut next = [0usize; 256];
    let mut sum = 0usize;
    for b in 0..256 {
        next[b] = sum;
        sum += counts[b];
        ends[b] = sum;
    }
    for bucket in 0..256 {
        while ends[bucket] - next[bucket] >= 4 {
            let base = next[bucket];
            let mut vals = [data[base], data[base + 1], data[base + 2], data[base + 3]];
            let mut dests = [classify(vals[0]), classify(vals[1]), classify(vals[2]), classify(vals[3])];
            next[bucket] += 4;
            while dests[0] != bucket || dests[1] != bucket || dests[2] != bucket || dests[3] != bucket {
                for lane in 0..4 {
                    let d = dests[lane];
                    if d != bucket {
                        let pos = next[d];
                        next[d] = pos + 1;
                        vals[lane] = core::mem::replace(&mut data[pos], vals[lane]);
                        dests[lane] = classify(vals[lane]);
                    }
                }
            }
            data[base] = vals[0];
            data[base + 1] = vals[1];
            data[base + 2] = vals[2];
            data[base + 3] = vals[3];
        }
        while next[bucket] < ends[bucket] {
            let idx = next[bucket];
            let mut val = data[idx];
            let mut dest = classify(val);
            if dest != bucket {
                while dest != bucket {
                    let pos = next[dest];
                    next[dest] = pos + 1;
                    val = core::mem::replace(&mut data[pos], val);
                    dest = classify(val);
                }
                data[idx] = val;
            }
            next[bucket] += 1;
        }
    }
    Some(exceptions)
}

#[inline(never)]
fn partition_stack_cached<F: Fn(&str) -> usize>(
    data: &mut [&str],
    classify: &F,
    ends: &mut [usize; 256],
) -> Option<usize> {
    let mut bcache = [0u8; 196608];
    partition_scratch_cached(data, &mut bcache[..data.len()], classify, ends)
}

#[inline(always)]
fn partition_scratch_cached<F: Fn(&str) -> usize>(
    data: &mut [&str],
    bcache: &mut [u8],
    classify: &F,
    ends: &mut [usize; 256],
) -> Option<usize> {
    let mut counts = [0usize; 256];
    for (&v, bc) in data.iter().zip(bcache.iter_mut()) {
        let b = classify(v);
        *bc = b as u8;
        counts[b] += 1;
    }
    let exceptions = counts[255];
    if exceptions > 512 {
        return None;
    }
    let mut next = [0usize; 256];
    let mut sum = 0usize;
    for b in 0..256 {
        next[b] = sum;
        sum += counts[b];
        ends[b] = sum;
    }
    for bucket in 0..256 {
        while next[bucket] < ends[bucket] {
            let idx = next[bucket];
            let mut dest = bcache[idx] as usize;
            if dest != bucket {
                let mut val = data[idx];
                while dest != bucket {
                    let pos = next[dest];
                    next[dest] = pos + 1;
                    val = core::mem::replace(&mut data[pos], val);
                    dest = core::mem::replace(&mut bcache[pos], dest as u8) as usize;
                }
                data[idx] = val;
                bcache[idx] = bucket as u8;
            }
            next[bucket] += 1;
        }
    }
    Some(exceptions)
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
fn sort_str_10m_10k_sbody(data: &mut [&str], scratch: &mut [u8]) {
    let len = repeated_period_s(data);
    if len != 0 {
        sort_str_10m_1m_body(&mut data[..len], scratch);
        expand_repeated_s(data, len);
        return;
    }
    sort_str_10m_1m_body(data, scratch);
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
fn sort_str_10m_1m_brp<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if neon_adaptive_str(data, scratch) {
        return;
    }
    sort_str_10m_10k_sbody(data, scratch);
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
        sort_str_10m_10k_sbody(&mut data[first_asc_end..], scratch);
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

fn sort_str_10m_1m_pre_w3<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_str_10m_1m_brp) {
        return;
    }
    sort_str_10m_1m_brp(data, scratch);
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

pub fn sort_str_10m_1m<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    let n = data.len();
    if n >= 4096 && nw3_sampled_nearly_sorted_str(data) && nw3_partial_insertion_str(data, n * 8) {
        return;
    }
    if n >= 2048 && nfu_try_str(data, scratch, sort_str_10m_1m_pre_w3) {
        return;
    }
    sort_str_10m_1m_pre_w3(data, scratch);
}

fn nw3_p8(s: &str) -> u64 {
    let b = s.as_bytes();
    if b.len() >= 8 {
        u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    } else {
        let mut a = [0u8; 8];
        a[..b.len()].copy_from_slice(b);
        u64::from_be_bytes(a)
    }
}

#[inline(always)]
fn nw3_lt(a: &str, b: &str) -> bool {
    let ka = nw3_p8(a);
    let kb = nw3_p8(b);
    if ka != kb { ka < kb } else { a.as_bytes() < b.as_bytes() }
}

#[inline(always)]

#[cold]
#[inline(never)]
fn nw3_sampled_nearly_sorted_str(data: &[&str]) -> bool {
    let n = data.len();
    let step = (n / 128).max(1);
    let mut c_inv = 0usize;
    let mut prev = data[0];
    let mut k = step;
    while k < n {
        let cur = data[k];
        if nw3_lt(cur, prev) {
            c_inv += 1;
            if c_inv > 16 {
                return false;
            }
        }
        prev = cur;
        k += step;
    }
    true
}

#[cold]
#[inline(never)]
#[cold]
#[inline(never)]
fn nw3_partial_insertion_str(data: &mut [&str], budget: usize) -> bool {
    let n = data.len();
    let mut shifts = 0usize;
    let early_n = n.min(8192);
    let early_budget = early_n * 8;
    for i in 1..early_n {
        let x = data[i];
        if nw3_lt(x, data[i - 1]) {
            let mut j = i;
            while j > 0 && nw3_lt(x, data[j - 1]) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
            shifts += i - j;
            if shifts > early_budget {
                return false;
            }
        }
    }
    for i in early_n..n {
        let x = data[i];
        if nw3_lt(x, data[i - 1]) {
            let mut j = i;
            while j > 0 && nw3_lt(x, data[j - 1]) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = x;
            shifts += i - j;
            if shifts > budget {
                return false;
            }
        }
    }
    true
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


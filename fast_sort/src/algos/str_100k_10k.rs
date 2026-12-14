//! Stable MSD radix partitioning with a bounded buffer of string references.
#[inline(never)]
fn sort_str_100k_10k_srbody(data: &mut [&str], scratch: &mut [u8]) {
    if data.len() > 2048 { fallback_sort(data, scratch); return; }
    if data.len() < 2 { return; }
    // Stack buffers sized to the input class: the 1600-string target skips
    // initializing a fifth of each 2048-entry buffer on every call.
    if data.len() <= 1600 {
        sort_body::<1600>(data, scratch);
    } else {
        sort_body::<2048>(data, scratch);
    }
}

#[inline(always)]
fn pack_prefix56(bytes: &[u8], idx: usize) -> u64 {
    let p56_hi = if bytes.len() >= 8 {
        u64::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], 0])
    } else if bytes.len() == 7 {
        u64::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], 0])
    } else {
        let mut a = [0u8; 8];
        a[..bytes.len()].copy_from_slice(bytes);
        u64::from_be_bytes(a)
    };
    p56_hi | (idx as u64)
}

#[inline(always)]
fn insertion_pack56_inplace<'a>(data: &mut [&'a str], depth: usize) {
    let m = data.len();
    if m == 2 {
        if data[0].as_bytes()[depth..] > data[1].as_bytes()[depth..] {
            data.swap(0, 1);
        }
        return;
    }
    let mut packed = [0u64; 32];
    for i in 0..m {
        let bytes = &data[i].as_bytes()[depth..];
        let key = pack_prefix56(bytes, i);
        let k_hi = key & !0xFFu64;
        let mut j = i;
        while j > 0 {
            let prev = packed[j - 1];
            let p_hi = prev & !0xFFu64;
            if k_hi < p_hi
                || (k_hi == p_hi && bytes < &data[(prev & 0xFF) as usize].as_bytes()[depth..])
            {
                packed[j] = prev;
                j -= 1;
            } else {
                break;
            }
        }
        packed[j] = key;
    }
    let mut tmp = [""; 32];
    for i in 0..m {
        tmp[i] = data[(packed[i] & 0xFF) as usize];
    }
    data.copy_from_slice(&tmp[..m]);
}

#[inline(always)]
fn insertion_pack56_copy<'a>(src: &[&'a str], dst: &mut [&'a str], depth: usize) {
    let m = src.len();
    if m == 2 {
        let a = src[0];
        let b = src[1];
        if a.as_bytes()[depth..] > b.as_bytes()[depth..] {
            dst[0] = b;
            dst[1] = a;
        } else {
            dst[0] = a;
            dst[1] = b;
        }
        return;
    }
    let mut packed = [0u64; 32];
    for i in 0..m {
        let s = src[i];
        let bytes = &s.as_bytes()[depth..];
        let key = pack_prefix56(bytes, i);
        let k_hi = key & !0xFFu64;
        let mut j = i;
        while j > 0 {
            let prev = packed[j - 1];
            let p_hi = prev & !0xFFu64;
            if k_hi < p_hi
                || (k_hi == p_hi && bytes < &src[(prev & 0xFF) as usize].as_bytes()[depth..])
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
        dst[i] = src[(packed[i] & 0xFF) as usize];
    }
}

#[inline(always)]
fn sort_body<const N: usize>(data: &mut [&str], scratch: &mut [u8]) {
    let mut buffer = [""; N];
    if data.len() >= 512 && template_sort::<N>(data, &mut buffer) {
        return;
    }
    let mut digits = [data.len() as u8; N];
    let mut pending = [(0usize, 0usize, 0usize, false); 128];
    pending[0] = (0, data.len(), 0, false);
    let mut used = 1;
    let mut counts = [0u16; 257];
    let mut ends = [0u16; 257];
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth, in_buf) = pending[used];
        let m = hi - lo;
        if m <= 32 {
            if in_buf {
                insertion_pack56_copy(&buffer[lo..hi], &mut data[lo..hi], depth);
            } else {
                insertion_pack56_inplace(&mut data[lo..hi], depth);
            }
            continue;
        }
        let (src, dst): (&[&str], &mut [&str]) = if in_buf {
            (&buffer[lo..hi], &mut data[lo..hi])
        } else {
            (&data[lo..hi], &mut buffer[lo..hi])
        };
        let initial_depth = depth;
        depth = common_prefix(&src[..m.min(16)], initial_depth);
        let (minimum, maximum) = match prefix_histogram(src, initial_depth, depth, true, &mut counts, &mut digits) {
            Some(bounds) => bounds,
            None => {
                depth = common_prefix(src, initial_depth);
                counts.fill(0);
                prefix_histogram(src, initial_depth, depth, false, &mut counts, &mut digits).unwrap()
            }
        };
        if counts[0] as usize == m {
            counts[0] = 0;
            if in_buf {
                dst.copy_from_slice(src);
            }
            continue;
        }
        let mut sum = 0u16;
        for b in minimum..=maximum { ends[b] = sum; sum += counts[b]; }
        for (&value, &cached) in src.iter().zip(digits.iter()) {
            let b = cached as usize;
            dst[ends[b] as usize] = value;
            ends[b] += 1;
        }
        let next_in_buf = !in_buf;
        for b in minimum..=maximum {
            let c = counts[b] as usize;
            if c == 0 { continue; }
            counts[b] = 0;
            let en = lo + ends[b] as usize;
            let st = en - c;
            if b == 0 || c == 1 {
                if next_in_buf {
                    data[st..en].copy_from_slice(&buffer[st..en]);
                }
            } else if c <= 32 {
                if next_in_buf {
                    insertion_pack56_copy(&buffer[st..en], &mut data[st..en], depth + 1);
                } else {
                    insertion_pack56_inplace(&mut data[st..en], depth + 1);
                }
            } else {
                if used == pending.len() {
                    if next_in_buf {
                        data[st..en].copy_from_slice(&buffer[st..en]);
                    }
                    fallback_sort(data, scratch);
                    return;
                }
                pending[used] = (st, en, depth + 1, next_in_buf);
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
    if data.len() == 2 {
        if data[0].as_bytes()[depth..] > data[1].as_bytes()[depth..] {
            data.swap(0, 1);
        }
        return;
    }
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
    counts: &mut [u16; 257], digits: &mut [u8]) -> Option<(usize, usize)> {
    let (mut minimum, mut maximum) = (256, 0);
    if verify && depth > initial_depth {
        let prefix = &data[0].as_bytes()[initial_depth..depth];
        for (value, cached) in data.iter().zip(digits.iter_mut()) {
            if value.as_bytes().get(initial_depth..depth) != Some(prefix) {
                return None;
            }
            let b = digit(value, depth);
            *cached = b as u8;
            counts[b] += 1;
            minimum = minimum.min(b);
            maximum = maximum.max(b);
        }
    } else {
        for (value, cached) in data.iter().zip(digits.iter_mut()) {
            let b = digit(value, depth);
            *cached = b as u8;
            counts[b] += 1;
            minimum = minimum.min(b);
            maximum = maximum.max(b);
        }
    }
    Some((minimum, maximum))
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
fn template_sort<'a, const N: usize>(data: &mut [&'a str], buffer: &mut [&'a str]) -> bool {
    let mut lookup = [u8::MAX; 256];
    let mut groups = [Template::default(); 16];
    let mut count = 0;
    let mut lengths = [0usize; 16];
    // Hash hits are merely proposals. Equal lengths and disjoint, nonempty
    // prefixes are checked below, so a collision cannot change the ordering.
    for i in 0..64 {
        let bytes = data[i * (data.len() - 1) / 63].as_bytes();
        if bytes.len() < 5 {
            return false;
        }
        let slot = &mut lookup[tag(bytes)];
        if *slot == u8::MAX {
            if count == groups.len() {
                return false;
            }
            *slot = count as u8;
            lengths[count] = bytes.len();
            groups[count].prefix = &bytes[..bytes.len() - 4];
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
        if lengths[g] - at <= 4 || count == groups.len() {
            continue;
        }
        let mut first = None;
        let mut second = None;
        let mut a = &[][..];
        let mut b = &[][..];
        let mut many = false;
        let mut na = 0;
        let mut nb = 0;
        for i in 0..64 {
            let bytes = data[i * (data.len() - 1) / 63].as_bytes();
            if lookup[tag(bytes)] as usize != g {
                continue;
            }
            let head = &bytes[..bytes.len() - 4];
            let d = bytes[at];
            if first.is_none() {
                first = Some(d);
                a = head;
                na += 1;
            } else if first == Some(d) {
                a = shorten(a, head);
                na += 1;
            } else if second.is_none() {
                second = Some(d);
                b = head;
                nb += 1;
            } else if second == Some(d) {
                b = shorten(b, head);
                nb += 1;
            } else {
                many = true;
                break;
            }
        }
        // Only split on evidence of a real bimodal layout: every branch seen
        // more than once must share a longer run past the split byte. With
        // random digits a lucky two-way sample would otherwise turn most
        // members into exceptions.
        let long = |count: usize, prefix: &[u8]| count < 2 || prefix.len() >= at + 3;
        if !many && second.is_some() && (na >= 2 || nb >= 2) && long(na, a) && long(nb, b) {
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
    for i in 0..64 {
        let bytes = data[i * (data.len() - 1) / 63].as_bytes();
        let mut g = lookup[tag(bytes)] as usize;
        if split[g] != usize::MAX && bytes[split[g]] == pivot[g] {
            g = other[g] as usize;
        }
        let pos = groups[g].prefix.len();
        for &byte in &bytes[pos..pos + 4] {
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
        groups[i].rank = rank << 16;
        groups[i].tail = lengths[i] - p.len();
        complete &= groups[i].tail == 4;
    }
    // Non-zero fills are written inline; large zero fills become slow
    // memset calls. Every key and temp slot is written before it is read,
    // and histogram counts are biased by one.
    let mut keys = [1u32; N];
    let mut hist = [[1u16; 1024]; 2];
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
        let tail = &bytes[pos..pos + 4];
        let a = codes[tail[0] as usize];
        let b = codes[tail[1] as usize];
        let c = codes[tail[2] as usize];
        let d = codes[tail[3] as usize];
        if (a | b | c | d) >= 16 {
            return None;
        }
        let k = group.rank | (a as u32) << 12 | (b as u32) << 8 | (c as u32) << 4 | d as u32;
        Some(k)
    };
    // Rare values outside the sampled ranges are sorted separately. Reserve
    // the last radix key for them, or retry before moving anything if full.
    let mut exceptions = 0;
    for (i, (value, key)) in data.iter().zip(keys.iter_mut()).enumerate() {
        let k = match encode(value) {
            Some(k) => k,
            None if count < 16 && exceptions < 128 => {
                exceptions += 1;
                0xf_ffff
            }
            None => return false,
        };
        // A 20-bit ordering key and an 11-bit source position fit in one word.
        *key = k << 11 | i as u32;
        hist[0][(k & 1023) as usize] += 1;
        hist[1][(k >> 10) as usize] += 1;
    }
    let mut temp = [1u32; N];
    for row in &mut hist {
        let mut start = 0;
        for x in row {
            let size = *x - 1;
            *x = start;
            start += size;
        }
    }
    let n = data.len();
    for &packed in &keys[..n] {
        let pos = &mut hist[0][((packed >> 11) & 1023) as usize];
        temp[*pos as usize] = packed;
        *pos += 1;
    }
    // The final scatter gathers each string only once. Truncated keys
    // stay available for identifying ranges needing exact comparisons.
    for &packed in &temp[..n] {
        let pos = &mut hist[1][(packed >> 21) as usize];
        buffer[*pos as usize] = data[(packed & 2047) as usize];
        if !complete { keys[*pos as usize] = packed >> 11; }
        *pos += 1;
    }
    // An element-wise copy avoids a byte-granular memcpy.
    for (d, &s) in data.iter_mut().zip(buffer[..n].iter()) {
        *d = core::hint::black_box(s);
    }
    let regular = n - exceptions;
    if !complete {
        let mut lo = 0;
        while lo < regular {
            let key = keys[lo];
            let mut hi = lo + 1;
            while hi < regular && keys[hi] == key { hi += 1; }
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
    let mut buffer = [""; 128];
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
fn sort_str_100k_10k_pre_nfu<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    let n = data.len();
    if n >= 16 {
        let m = n >> 1;
        if data[0] <= data[1] && data[m] <= data[m + 1] && data[n - 2] <= data[n - 1]
            && data.windows(2).all(|w| w[0] <= w[1])
        {
            return;
        }
        if data[0] >= data[1] && data[m] >= data[m + 1] && data[n - 2] >= data[n - 1]
            && data.windows(2).all(|w| w[0] >= w[1])
        {
            data.reverse();
            return;
        }
    }
    sort_str_100k_10k_srbody(data, scratch);
}

#[inline(always)]
fn nfu_str_quick_hit(data: &[&str]) -> bool {
    if data.len() < 256 {
        return false;
    }
    let a0 = data[0];
    let a1 = data[1];
    let a2 = data[2];
    let a3 = data[3];
    a0 == a1 || a0 == a2 || a0 == a3 || a1 == a2 || a1 == a3 || a2 == a3
}

#[inline(never)]
pub fn sort_str_100k_10k<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if data.windows(2).all(|w| w[0] <= w[1]) {
        return;
    }
    if nfu_str_quick_hit(data) && nfu_try_str(data, scratch, sort_str_100k_10k_brp) {
        return;
    }
    sort_str_100k_10k_brp(data, scratch);
}

#[inline(never)]
fn sort_str_100k_10k_brp<'a>(data: &mut [&'a str], scratch: &mut [u8]) {
    if data.len() >= 256 && brp_try_str(data, scratch, sort_str_100k_10k_pre_nfu) {
        return;
    }
    if data.len() >= 256 && local_ins_gate_str(data) {
        return;
    }
    if data.len() >= 256 && data.len() <= 2048 && buf_runs_gate_str(data) && buf_runs_str_cold(data, scratch) {
        return;
    }
    sort_str_100k_10k_pre_nfu(data, scratch);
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
    if n < 256 {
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
fn brp_ins_str(v: &mut [&str]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && nw3_lt(x, v[j - 1]) {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

#[cold]
#[inline(never)]
#[cold]
#[inline(never)]
fn brp_try_str<'a>(data: &mut [&'a str], scratch: &mut [u8], body: fn(&mut [&'a str], &mut [u8])) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    const RECIP: [u64; 17] = [0, 0, 2147483648, 1431655766, 1073741824, 858993460, 715827883, 613566757, 536870912, 477218589, 429496730, 390451573, 357913942, 330382100, 306783379, 286331154, 268435456];
    let x0 = data[3].as_bytes();
    let x0_len = x0.len();
    let mut b = 0usize;
    let mut r = 16usize;
    while r >= 2 {
        let bb = if n < (1 << 24) {
            ((n as u64 * RECIP[r]) >> 32) as usize
        } else {
            n / r
        };
        let y = data[3 + bb].as_bytes();
        if y.len() == x0_len && y == x0 {
            let step = bb / 4;
            let mut ok = true;
            for k in 0..4 {
                let i = k * step + 3;
                let x = data[i].as_bytes();
                if x != data[i + bb].as_bytes() || x != data[i + (r - 1) * bb].as_bytes() {
                    ok = false;
                    break;
                }
            }
            if ok {
                b = bb;
                break;
            }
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
                for (&x, &y) in dst.iter().zip(src.iter()) {
                    if x.as_bytes() != y.as_bytes() {
                        if m == 8 {
                            return false;
                        }
                        xp[m] = y;
                        ex[m] = x;
                        m += 1;
                    }
                }
            }
            off = e;
        }
    }
    for i in 0..m {
        for j in 0..i {
            if xp[i].as_bytes() == xp[j].as_bytes() {
                return false;
            }
        }
    }
    ex[m..m + rem].copy_from_slice(&data[..rem]);
    let ne0 = m + rem;
    body(&mut data[..b], scratch);
    brp_ins_str(&mut xp[..m]);
    brp_ins_str(&mut ex[..ne0]);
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
        while ne > 0 && nw3_lt(s, ex[ne - 1]) {
            ne -= 1;
            w -= 1;
            data[w] = ex[ne];
        }
        let mut c = q;
        while ne > 0 && ex[ne - 1].as_bytes() == s.as_bytes() {
            ne -= 1;
            c += 1;
        }
        if np > 0 && xp[np - 1].as_bytes() == s.as_bytes() {
            np -= 1;
            c -= 1;
        }
        for _ in 0..c {
            w -= 1;
            data[w] = s;
        }
    }
    while ne > 0 {
        ne -= 1;
        w -= 1;
        data[w] = ex[ne];
    }
    true
}


#[inline(always)]
fn lcl_b0(s: &str) -> u8 {
    s.as_bytes().first().copied().unwrap_or(0)
}

#[inline(always)]
fn local_ins_gate_str<'a>(data: &mut [&'a str]) -> bool {
    let n = data.len();
    let step = (n >> 6).max(1);
    let a = lcl_b0(data[0]);
    let b = lcl_b0(data[step]);
    let c = lcl_b0(data[step * 2]);
    let d = lcl_b0(data[step * 3]);
    let asc = a <= b && b <= c && c <= d;
    let desc = a >= b && b >= c && c >= d;
    if !asc && !desc {
        return false;
    }
    local_ins_str_cold(data, asc && data[0] <= data[n - 1])
}

#[cold]
#[inline(never)]
fn local_ins_str_cold<'a>(data: &mut [&'a str], is_asc: bool) -> bool {
    let n = data.len();
    let step = (n >> 6).max(1);
    let mut prev = data[0];
    let mut idx = step;
    if is_asc {
        while idx < n {
            let cur = data[idx];
            if cur < prev {
                return false;
            }
            prev = cur;
            idx += step;
        }
    } else {
        while idx < n {
            let cur = data[idx];
            if cur > prev {
                return false;
            }
            prev = cur;
            idx += step;
        }
        data.reverse();
    }
    let start = match data.windows(2).position(|w| w[1] < w[0]) {
        Some(p) => p + 1,
        None => return true,
    };
    let budget = n * 4;
    let mut shifts = 0usize;
    for i in start..n {
        let v = data[i];
        if v < data[i - 1] {
            let mut j = i;
            while j > 0 && v < data[j - 1] {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
            shifts += i - j;
            if shifts > budget {
                return false;
            }
        }
    }
    true
}


#[inline(always)]
fn buf_runs_gate_str(data: &[&str]) -> bool {
    let b0 = lcl_b0(data[0]);
    let b1 = lcl_b0(data[1]);
    let b2 = lcl_b0(data[2]);
    let asc3 = b0 <= b1 && b1 <= b2;
    let desc3 = b0 >= b1 && b1 >= b2;
    if !asc3 && !desc3 {
        return false;
    }
    let b3 = lcl_b0(data[3]);
    let b4 = lcl_b0(data[4]);
    let b5 = lcl_b0(data[5]);
    let asc = asc3 && b2 <= b3 && b3 <= b4 && b4 <= b5;
    let desc = desc3 && b2 >= b3 && b3 >= b4 && b4 >= b5;
    if !asc && !desc {
        return false;
    }
    let a = data[0];
    let b = data[1];
    let c = data[2];
    let d = data[3];
    let e = data[4];
    (a <= b && b <= c && c <= d && d <= e) || (a >= b && b >= c && c >= d && d >= e)
}

#[cold]
#[inline(never)]
fn buf_runs_str_cold<'a>(data: &mut [&'a str], scratch: &mut [u8]) -> bool {
    let n = data.len();
    let mut ends = [0usize; 65];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    while lo < n && runs < 64 {
        let mut hi = lo + 1;
        if hi < n {
            if data[hi] < data[hi - 1] {
                hi += 1;
                hi += data[hi - 1..].windows(2).position(|w| !(w[1] <= w[0])).unwrap_or(n - hi);
                data[lo..hi].reverse();
            } else {
                hi += 1;
                hi += data[hi - 1..].windows(2).position(|w| !(w[1] >= w[0])).unwrap_or(n - hi);
                if runs == 0 {
                    first_asc_end = hi;
                }
            }
        }
        runs += 1;
        ends[runs] = hi;
        lo = hi;
        if (runs == 1 && lo < 32) || (runs == 4 && lo < 128) {
            return false;
        }
    }
    if first_asc_end >= (n >> 1) && first_asc_end < n && (lo < n || runs >= 6) {
        let m = first_asc_end;
        sort_str_100k_10k_srbody(&mut data[m..n], scratch);
        if data[m - 1] <= data[m] {
            return true;
        }
        let mut buf = [data[0]; 2048];
        merge_slice_str(&data[..m], &data[m..n], &mut buf[..n]);
        data.copy_from_slice(&buf[..n]);
        return true;
    }
    if lo == n {
        if runs <= 1 {
            return true;
        }
        let mut buf = [data[0]; 2048];
        let mut in_buf = false;
        while runs > 1 {
            let mut new_runs = 0usize;
            let mut r = 0usize;
            let (src_s, dst_s): (&[&str], &mut [&str]) = if !in_buf {
                (&data[..n], &mut buf[..n])
            } else {
                (&buf[..n], &mut data[..n])
            };
            while r + 1 < runs {
                let s0 = ends[r];
                let m = ends[r + 1];
                let e = ends[r + 2];
                merge_slice_str(&src_s[s0..m], &src_s[m..e], &mut dst_s[s0..e]);
                new_runs += 1;
                ends[new_runs] = e;
                r += 2;
            }
            if r < runs {
                let s0 = ends[r];
                let e = ends[r + 1];
                dst_s[s0..e].copy_from_slice(&src_s[s0..e]);
                new_runs += 1;
                ends[new_runs] = e;
            }
            runs = new_runs;
            in_buf = !in_buf;
        }
        if in_buf {
            data.copy_from_slice(&buf[..n]);
        }
        return true;
    }
    false
}

#[inline(always)]
fn merge_slice_str<'a>(left: &[&'a str], right: &[&'a str], dst: &mut [&'a str]) {
    let ln = left.len();
    let rn = right.len();
    if ln == 0 { dst.copy_from_slice(right); return; }
    if rn == 0 { dst.copy_from_slice(left); return; }
    if left[ln - 1] <= right[0] {
        dst[..ln].copy_from_slice(left);
        dst[ln..].copy_from_slice(right);
        return;
    }
    if right[rn - 1] < left[0] {
        dst[..rn].copy_from_slice(right);
        dst[rn..].copy_from_slice(left);
        return;
    }
    let mut l = 0usize;
    let mut r = 0usize;
    let mut w = 0usize;
    while l + 8 <= ln && r + 8 <= rn {
        let lv = left[l];
        let rv = right[r];
        if left[l + 7] <= rv {
            if l + 16 <= ln && left[l + 15] <= rv {
                if l + 32 <= ln && left[l + 31] <= rv {
                    dst[w..w + 32].copy_from_slice(&left[l..l + 32]);
                    l += 32;
                    w += 32;
                } else {
                    dst[w..w + 16].copy_from_slice(&left[l..l + 16]);
                    l += 16;
                    w += 16;
                }
            } else {
                dst[w..w + 8].copy_from_slice(&left[l..l + 8]);
                l += 8;
                w += 8;
            }
        } else if right[r + 7] < lv {
            if r + 16 <= rn && right[r + 15] < lv {
                if r + 32 <= rn && right[r + 31] < lv {
                    dst[w..w + 32].copy_from_slice(&right[r..r + 32]);
                    r += 32;
                    w += 32;
                } else {
                    dst[w..w + 16].copy_from_slice(&right[r..r + 16]);
                    r += 16;
                    w += 16;
                }
            } else {
                dst[w..w + 8].copy_from_slice(&right[r..r + 8]);
                r += 8;
                w += 8;
            }
        } else if left[l + 3] <= rv {
            dst[w..w + 4].copy_from_slice(&left[l..l + 4]);
            l += 4;
            w += 4;
        } else if right[r + 3] < lv {
            dst[w..w + 4].copy_from_slice(&right[r..r + 4]);
            r += 4;
            w += 4;
        } else if rv < lv {
            dst[w] = rv;
            r += 1;
            w += 1;
        } else {
            dst[w] = lv;
            l += 1;
            w += 1;
        }
    }
    while l + 4 <= ln && r + 4 <= rn {
        let lv = left[l];
        let rv = right[r];
        if left[l + 3] <= rv {
            dst[w] = lv;
            dst[w + 1] = left[l + 1];
            dst[w + 2] = left[l + 2];
            dst[w + 3] = left[l + 3];
            l += 4;
            w += 4;
        } else if right[r + 3] < lv {
            dst[w] = rv;
            dst[w + 1] = right[r + 1];
            dst[w + 2] = right[r + 2];
            dst[w + 3] = right[r + 3];
            r += 4;
            w += 4;
        } else if rv < lv {
            dst[w] = rv;
            r += 1;
            w += 1;
        } else {
            dst[w] = lv;
            l += 1;
            w += 1;
        }
    }
    while l < ln && r < rn {
        let lv = left[l];
        let rv = right[r];
        if rv < lv {
            dst[w] = rv;
            r += 1;
        } else {
            dst[w] = lv;
            l += 1;
        }
        w += 1;
    }
    if l < ln {
        dst[w..w + (ln - l)].copy_from_slice(&left[l..]);
    } else if r < rn {
        dst[w..w + (rn - r)].copy_from_slice(&right[r..]);
    }
}

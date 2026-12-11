//! Specialist for `(str, input=100k, mem_budget=10k)`.
//! L1-resident stack-packed `(key << 16) | idx` template radix sort with constant-byte
//! skipping (36 KiB stack, zero scratch required), with common-prefix MSD fallback.

#[inline(never)]
pub fn sort_str_100k_10k(data: &mut [&str], _scratch: &mut [u8]) {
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
    if data.len() <= 32 {
        insertion(data, 0);
        return;
    }
    if (128..=2048).contains(&data.len()) && template_sort_packed(data) {
        return;
    }
    if data.len() <= 2048 {
        buffered_msd(data);
        return;
    }
    inplace_msd(data);
}

#[inline(always)]
fn digit(value: &str, depth: usize) -> usize {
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
fn template_sort_packed(data: &mut [&str]) -> bool {
    let n = data.len();
    let samples = 128usize.min(n);
    let denom = (samples - 1).max(1);
    let mut lookup = [u8::MAX; 256];
    let mut groups = [Template::default(); 16];
    let mut count = 0;
    let mut lengths = [0usize; 16];

    for i in 0..samples {
        let bytes = data[i * (n - 1) / denom].as_bytes();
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
        for i in 0..samples {
            let bytes = data[i * (n - 1) / denom].as_bytes();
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
    for i in 0..samples {
        let bytes = data[i * (n - 1) / denom].as_bytes();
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

    let mut buf_a = [0u64; 2048];
    let mut buf_b = [0u64; 2048];
    let mut hist = [[0u16; 256]; 3];
    let mut exceptions = 0usize;
    let mut first_k = 0u32;
    let mut diff_mask = 0u32;

    for (i, &value) in data.iter().enumerate() {
        let bytes = value.as_bytes();
        let k_opt = if bytes.is_empty() {
            None
        } else {
            let mut g = lookup[tag(bytes)] as usize;
            if g >= 16 {
                None
            } else {
                if split[g] != usize::MAX && bytes.get(split[g]) == Some(&pivot[g]) {
                    g = other[g] as usize;
                }
                let group = &groups[g];
                let pos = group.prefix.len();
                if bytes.len() != pos + group.tail || !bytes.starts_with(group.prefix) {
                    None
                } else {
                    let tail = &bytes[pos..pos + 5];
                    let a = codes[tail[0] as usize];
                    let b = codes[tail[1] as usize];
                    let c = codes[tail[2] as usize];
                    let d = codes[tail[3] as usize];
                    let e = codes[tail[4] as usize];
                    if (a | b | c | d | e) >= 16 {
                        None
                    } else {
                        Some(
                            group.rank
                                | (a as u32) << 16
                                | (b as u32) << 12
                                | (c as u32) << 8
                                | (d as u32) << 4
                                | e as u32,
                        )
                    }
                }
            }
        };
        let k = match k_opt {
            Some(k) => k,
            None if count < 16 && exceptions < 256 => {
                exceptions += 1;
                0xff_ffff
            }
            None => return false,
        };
        if i == 0 {
            first_k = k;
        } else {
            diff_mask |= k ^ first_k;
        }
        buf_a[i] = ((k as u64) << 16) | (i as u64);
        hist[0][(k & 255) as usize] += 1;
        hist[1][((k >> 8) & 255) as usize] += 1;
        hist[2][(k >> 16) as usize] += 1;
    }

    let mut in_b = false;
    for pass in 0..3usize {
        let shift = pass * 8;
        if ((diff_mask >> shift) & 255) == 0 {
            continue;
        }
        let row = &mut hist[pass];
        let mut start = 0u16;
        for x in row.iter_mut() {
            let size = *x;
            *x = start;
            start = start.wrapping_add(size);
        }
        let key_shift = 16 + shift;
        if !in_b {
            for &entry in &buf_a[..n] {
                let b = ((entry >> key_shift) & 255) as usize;
                let pos = row[b] as usize;
                row[b] += 1;
                buf_b[pos] = entry;
            }
        } else {
            for &entry in &buf_b[..n] {
                let b = ((entry >> key_shift) & 255) as usize;
                let pos = row[b] as usize;
                row[b] += 1;
                buf_a[pos] = entry;
            }
        }
        in_b = !in_b;
    }

    let sorted = if in_b { &buf_b[..n] } else { &buf_a[..n] };
    let mut perm = [0u16; 2048];
    for (i, &entry) in sorted.iter().enumerate() {
        perm[i] = (entry & 0xffff) as u16;
    }

    for i in 0..n {
        if perm[i] as usize == i {
            continue;
        }
        let saved = data[i];
        let mut at = i;
        loop {
            let src = perm[at] as usize;
            perm[at] = at as u16;
            if src == i {
                break;
            }
            data[at] = data[src];
            at = src;
        }
        data[at] = saved;
    }

    let regular = n - exceptions;
    if !complete {
        let mut lo = 0;
        while lo < regular {
            let key = sorted[lo] >> 16;
            let mut hi = lo + 1;
            while hi < regular && (sorted[hi] >> 16) == key {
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
    let mut buffer = [""; 256];
    let extra = data.len() - regular;
    let saved = &mut buffer[..extra];
    saved.copy_from_slice(&data[regular..]);
    heapsort(saved);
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
fn buffered_msd(data: &mut [&str]) {
    let mut buffer = [""; 2048];
    let mut digits = [0u16; 2048];
    let mut pending = [(0usize, 0usize, 0usize); 128];
    pending[0] = (0, data.len(), 0);
    let mut used = 1;
    while used != 0 {
        used -= 1;
        let (lo, hi, mut depth) = pending[used];
        let slice = &mut data[lo..hi];
        if slice.len() <= 32 {
            insertion(slice, depth);
            continue;
        }
        let first = slice[0].as_bytes();
        let mut common = first.len();
        for value in &slice[1..] {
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
        depth = common;
        let mut counts = [0u16; 257];
        let mut minimum = 256usize;
        let mut maximum = 0usize;
        for (i, &value) in slice.iter().enumerate() {
            let b = digit(value, depth);
            digits[i] = b as u16;
            counts[b] += 1;
            minimum = minimum.min(b);
            maximum = maximum.max(b);
        }
        if counts[0] as usize == slice.len() {
            continue;
        }
        let mut ends = [0u16; 257];
        let mut sum = 0u16;
        for b in minimum..=maximum {
            ends[b] = sum;
            sum += counts[b];
        }
        for (&value, &cached) in slice.iter().zip(digits.iter()) {
            let b = cached as usize;
            buffer[ends[b] as usize] = value;
            ends[b] += 1;
        }
        slice.copy_from_slice(&buffer[..slice.len()]);
        for b in minimum.max(1)..=maximum {
            if counts[b] > 1 {
                let start = lo + (ends[b] - counts[b]) as usize;
                let end = lo + ends[b] as usize;
                if end - start <= 32 {
                    insertion(&mut data[start..end], depth + 1);
                } else if used < pending.len() {
                    pending[used] = (start, end, depth + 1);
                    used += 1;
                } else {
                    heapsort(&mut data[start..end]);
                }
            }
        }
    }
}

#[inline(never)]
fn inplace_msd(data: &mut [&str]) {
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

//! Head-grouped tail radix (exact, falls back on any unsupported shape), then stable MSD radix partitioning with a template radix fast path.
#[inline(never)]
pub fn sort_str_10k_1k(data: &mut [&str], scratch: &mut [u8]) {
    if brp_try(data, scratch, sort_str_10k_1k) {
        return;
    }
    if fus_try(data) {
        return;
    }
    if data.len() > 256 {
        fallback_sort(data, scratch);
        return;
    }
    if data.len() < 2 {
        return;
    }
    if data.len() <= 32 {
        insertion(data, 0);
        return;
    }
    if group_sort::<160>(data) {
        return;
    }
    if data[0] <= data[1] && data[1] <= data[2] && data.windows(2).all(|p| p[0] <= p[1]) {
        return;
    }
    if data[0] >= data[1] && data[1] >= data[2] && data.windows(2).all(|p| p[0] >= p[1]) {
        data.reverse();
        return;
    }
    let mut buffer = [""; 256];
    if data.len() >= 64 && template_sort(data, &mut buffer) {
        return;
    }
    let mut digits = [0u8; 256];
    let mut pending = [(0usize, 0usize, 0usize); 32];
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
        let initial_depth = depth;
        depth = common_prefix(&slice[..slice.len().min(16)], initial_depth);
        let mut counts = [0u16; 257];
        let (minimum, maximum) =
            match prefix_histogram(slice, initial_depth, depth, true, &mut counts, &mut digits) {
                Some(bounds) => bounds,
                None => {
                    depth = common_prefix(slice, initial_depth);
                    counts.fill(0);
                    prefix_histogram(slice, initial_depth, depth, false, &mut counts, &mut digits)
                        .unwrap()
                }
            };
        if counts[0] as usize == slice.len() {
            continue;
        }
        let mut ends = [0u16; 257];
        let mut sum = 0;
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
                if used == pending.len() {
                    fallback_sort(data, scratch);
                    return;
                }
                pending[used] = (
                    lo + (ends[b] - counts[b]) as usize,
                    lo + ends[b] as usize,
                    depth + 1,
                );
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
    let mut stack = [(0usize, 0usize, 0usize); 16];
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
        depth = common_prefix(slice, depth);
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
    value.as_bytes().get(depth).map_or(0, |&b| b as usize + 1)
}

#[inline(always)]
fn insertion(data: &mut [&str], depth: usize) {
    let n = data.len();
    if n < 2 { return; }
    if n == 2 {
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
        while j > 0
            && (key < keys[j - 1]
                || (key == keys[j - 1]
                    && value.as_bytes()[depth..] < data[j - 1].as_bytes()[depth..]))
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
    counts: &mut [u16; 257],
    digits: &mut [u8; 256],
) -> Option<(usize, usize)> {
    let prefix = &data[0].as_bytes()[initial_depth..depth];
    let (mut minimum, mut maximum) = (256, 0);
    for (value, cached) in data.iter().zip(digits.iter_mut()) {
        if verify
            && depth > initial_depth
            && value.as_bytes().get(initial_depth..depth) != Some(prefix)
        {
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
fn template_sort<'a>(data: &mut [&'a str], buffer: &mut [&'a str]) -> bool {
    let mut lookup = [u8::MAX; 256];
    let mut groups = [Template::default(); 16];
    let mut count = 0;
    let mut lengths = [0usize; 16];
    for i in 0..32 {
        let bytes = data[i * (data.len() - 1) / 31].as_bytes();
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
        for i in 0..32 {
            let bytes = data[i * (data.len() - 1) / 31].as_bytes();
            if lookup[tag(bytes)] as usize != g {
                continue;
            }
            let head = &bytes[..bytes.len() - 4];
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
    for i in 0..32 {
        let bytes = data[i * (data.len() - 1) / 31].as_bytes();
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
    let mut keys = [0u32; 256];
    let mut h0 = [0u16; 128];
    let mut h1 = [0u16; 128];
    let mut h2 = [0u16; 64];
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
    let mut exceptions = 0;
    for (i, (value, key)) in data.iter().zip(keys.iter_mut()).enumerate() {
        let k = match encode(value) {
            Some(k) => k,
            None if count < 16 && exceptions < 32 => {
                exceptions += 1;
                0xf_ffff
            }
            None => return false,
        };
        *key = (k << 8) | i as u32;
        h0[(k & 127) as usize] += 1;
        h1[((k >> 7) & 127) as usize] += 1;
        h2[(k >> 14) as usize] += 1;
    }
    let mut s = 0u16;
    for x in &mut h0 {
        let c = *x;
        *x = s;
        s += c;
    }
    s = 0;
    for x in &mut h1 {
        let c = *x;
        *x = s;
        s += c;
    }
    s = 0;
    for x in &mut h2 {
        let c = *x;
        *x = s;
        s += c;
    }
    let n = data.len();
    let mut temp = [0u32; 256];
    for &packed in &keys[..n] {
        let pos = &mut h0[((packed >> 8) & 127) as usize];
        temp[*pos as usize] = packed;
        *pos += 1;
    }
    for &packed in &temp[..n] {
        let pos = &mut h1[((packed >> 15) & 127) as usize];
        keys[*pos as usize] = packed;
        *pos += 1;
    }
    for &packed in &keys[..n] {
        let pos = &mut h2[(packed >> 22) as usize];
        buffer[*pos as usize] = data[(packed & 255) as usize];
        if !complete {
            temp[*pos as usize] = packed >> 8;
        }
        *pos += 1;
    }
    data.copy_from_slice(&buffer[..n]);
    let regular = n - exceptions;
    if !complete {
        let mut lo = 0;
        while lo < regular {
            let key = temp[lo];
            let mut hi = lo + 1;
            while hi < regular && temp[hi] == key {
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
    let mut buffer = [""; 32];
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

#[inline(always)]
fn load8(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

// Equality of bytes 8..n (n >= 8) using overlapping 8-byte words.
#[inline(always)]
fn head_eq(a: &[u8], b: &[u8], n: usize) -> bool {
    if n <= 40 {
        let l = n - 8;
        let d = (load8(a, l.min(8)) ^ load8(b, l.min(8)))
            | (load8(a, l.min(16)) ^ load8(b, l.min(16)))
            | (load8(a, l.min(24)) ^ load8(b, l.min(24)))
            | (load8(a, l) ^ load8(b, l));
        return d == 0;
    }
    let mut i = 8;
    while i + 8 < n {
        if load8(a, i) != load8(b, i) {
            return false;
        }
        i += 8;
    }
    load8(a, n - 8) == load8(b, n - 8)
}

#[inline(always)]
fn tail(s: &str) -> u128 {
    let b = s.as_bytes();
    u128::from_be_bytes(b[b.len() - 16..].try_into().unwrap())
}

// Strings are split into a head (all but the last 16 bytes) and a 16-byte
// tail. Strings with identical heads have equal lengths, so their order is
// the order of their tails. Groups whose heads are not prefixes of one
// another are ordered by head for every member. Anything else returns false
// before `data` is modified.
#[inline(never)]
fn group_sort<'a, const MAX: usize>(data: &mut [&'a str]) -> bool {
    const G: usize = 16;
    let n = data.len();
    if n > MAX || n > 4096 {
        return false;
    }
    let mut gid = [0u8; MAX];
    let mut slot = [u8::MAX; 256];
    let mut rep = [0usize; G];
    let mut gk = [0u64; G];
    let mut gl = [0usize; G];
    let mut gv = [0u128; G];
    let mut acc = [0u128; G];
    let mut ng = 0usize;
    for i in 0..n {
        let b = data[i].as_bytes();
        let len = b.len();
        if len < 24 {
            return false;
        }
        let k = load8(b, 0);
        let v = u128::from_be_bytes(b[len - 16..].try_into().unwrap());
        let mut h = ((k ^ len as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize;
        let g;
        loop {
            let s = slot[h] as usize;
            if s == u8::MAX as usize {
                if ng == G {
                    return false;
                }
                slot[h] = ng as u8;
                rep[ng] = i;
                gk[ng] = k;
                gl[ng] = len;
                gv[ng] = v;
                g = ng;
                ng += 1;
                break;
            }
            if gk[s] == k && gl[s] == len && head_eq(b, data[rep[s]].as_bytes(), len - 16) {
                g = s;
                break;
            }
            h = (h + 1) & 255;
        }
        gid[i] = g as u8;
        acc[g] |= v ^ gv[g];
    }
    let mut order = [0u8; G];
    for g in 0..ng {
        let h = &data[rep[g]].as_bytes()[..gl[g] - 16];
        let mut j = g;
        while j > 0 {
            let o = order[j - 1] as usize;
            let less = if gk[g] != gk[o] {
                gk[g] < gk[o]
            } else {
                h < &data[rep[o]].as_bytes()[..gl[o] - 16]
            };
            if !less {
                break;
            }
            order[j] = order[j - 1];
            j -= 1;
        }
        order[j] = g as u8;
    }
    let mut rank = [0u64; G];
    let mut shift = [0u32; G];
    for r in 0..ng {
        let g = order[r] as usize;
        if r > 0 {
            let p = order[r - 1] as usize;
            if gk[g] == gk[p] {
                let hp = &data[rep[p]].as_bytes()[..gl[p] - 16];
                let hg = &data[rep[g]].as_bytes()[..gl[g] - 16];
                if hg.starts_with(hp) {
                    return false;
                }
            }
        }
        rank[g] = (r as u64) << 60;
        shift[g] = acc[g].leading_zeros() & 127;
    }
    // rank:4 | normalized tail:48 | index:12
    let mut keys = [0u64; MAX];
    let mut tmp = [0u64; MAX];
    let mut h1 = [0u16; 256];
    let mut h2 = [0u16; G];
    for i in 0..n {
        let g = gid[i] as usize;
        let k = rank[g] | (((tail(data[i]) << shift[g]) >> 80) as u64) << 12 | i as u64;
        keys[i] = k;
        h1[((k >> 52) & 255) as usize] += 1;
        h2[g] += 1;
    }
    let mut s = 0u16;
    for x in h1.iter_mut() {
        let c = *x;
        *x = s;
        s += c;
    }
    let mut start = [0u16; G];
    s = 0;
    for r in 0..ng {
        let g = order[r] as usize;
        start[r] = s;
        s += h2[g];
    }
    for &k in &keys[..n] {
        let p = &mut h1[((k >> 52) & 255) as usize];
        tmp[*p as usize] = k;
        *p += 1;
    }
    for &k in &tmp[..n] {
        let p = &mut start[(k >> 60) as usize];
        keys[*p as usize] = k;
        *p += 1;
    }
    // Neighbours sharing the truncated key are ordered by the full tail.
    for i in 1..n {
        let x = keys[i];
        if (x >> 12) > (keys[i - 1] >> 12) {
            continue;
        }
        let vx = tail(data[(x & 4095) as usize]);
        let mut j = i;
        while j > 0 {
            let y = keys[j - 1];
            if (x >> 12) < (y >> 12) || ((x >> 12) == (y >> 12) && vx < tail(data[(y & 4095) as usize])) {
                keys[j] = y;
                j -= 1;
            } else {
                break;
            }
        }
        keys[j] = x;
    }
    let mut out = [""; MAX];
    for i in 0..n {
        out[i] = data[(keys[i] & 4095) as usize];
    }
    data.copy_from_slice(&out[..n]);
    true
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

/// Small alphabets (<= 512 distinct strings): a 64-sample probe needs a
/// repeated string, then every string is counted in a 1024-slot table
/// (read-only until the table is known to hold the whole input), the distinct
/// strings are sorted and the input is rewritten from the counts.
#[cold]
#[inline(never)]
fn fus_try(data: &mut [&str]) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    {
        let mut pk = [""; 128];
        let mut pu = [false; 128];
        let step = n / 64;
        let mut dup = false;
        for k in 0..64 {
            let x = data[k * step];
            let mut s = (fus_hash(x) >> 57) as usize;
            while pu[s] {
                if pk[s] == x {
                    dup = true;
                    break;
                }
                s = (s + 1) & 127;
            }
            if dup {
                break;
            }
            pu[s] = true;
            pk[s] = x;
        }
        if !dup {
            return false;
        }
    }
    let mut keys = [""; 1024];
    let mut cnt = [0u32; 1024];
    let mut used = 0usize;
    for (pos, &x) in data.iter().enumerate() {
        let mut s = (fus_hash(x) >> 54) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 512 || (pos >= 256 && used * 2 > pos) {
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
            s = (s + 1) & 1023;
        }
    }
    let mut uk = [""; 512];
    let mut uc = [0u32; 512];
    let mut m = 0usize;
    for s in 0..1024 {
        if cnt[s] != 0 {
            uk[m] = keys[s];
            uc[m] = cnt[s];
            m += 1;
        }
    }
    for &gap in &[301usize, 132, 57, 23, 10, 4, 1] {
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

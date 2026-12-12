//! Isolated specialist sort for `(int, input=1k, mem_budget=1k)`.
//! Adaptive micro-sort: ordered fast paths, dense-permutation bitmap, tiny counting sort for
//! ranges < 65, otherwise one 8-bit counting scatter on (x - min) top bits into caller scratch
//! (SWAR byte prefix sum) fused with an insertion pass on copy-back.

#[inline(never)]
pub fn sort_int_1k_1k(data: &mut [i64], scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 || ordered::<false>(data) {
        return;
    }
    if ordered::<true>(data) {
        data.reverse();
        return;
    }
    if n <= 32 {
        insertion(data);
        return;
    }

    let (min, max) = min_max(data);
    let range = (max as u64).wrapping_sub(min as u64);

    if range == (n as u64 - 1) && n <= 256 && dense_permutation_256(data, min) {
        return;
    }
    if range < THRESH && n <= u16::MAX as usize {
        count_tiny::<128>(data, min, range as usize + 1);
        return;
    }
    if n <= 128 && scratch.len() >= 1024 {
        scatter_scratch(data, min, range, &mut scratch[..1024]);
        return;
    }
    if range < 512 && n <= u16::MAX as usize {
        count_tiny::<512>(data, min, range as usize + 1);
        return;
    }
    if n <= 255 {
        let diff = (min as u64) ^ (max as u64);
        msd_radix_small(data, diff);
        return;
    }
    inplace_radix(data);
}

#[inline(always)]
fn dense_permutation_256(data: &mut [i64], min: i64) -> bool {
    let mut bits = [0u64; 4];
    for &x in data.iter() {
        let idx = (x as u64).wrapping_sub(min as u64) as usize;
        let mask = 1u64 << (idx & 63);
        let word = &mut bits[idx >> 6];
        if (*word & mask) != 0 {
            return false;
        }
        *word |= mask;
    }
    for (i, x) in data.iter_mut().enumerate() {
        *x = (min as u64).wrapping_add(i as u64) as i64;
    }
    true
}

#[inline(always)]
fn count_tiny<const B: usize>(data: &mut [i64], min: i64, bins: usize) {
    let mut counts = [0u16; B];
    for &x in data.iter() {
        counts[(x as u64).wrapping_sub(min as u64) as usize] += 1;
    }
    let mut rest = data;
    for (i, &c) in counts[..bins].iter().enumerate() {
        let cnt = c as usize;
        let val = (min as u64).wrapping_add(i as u64) as i64;
        if cnt <= 2 && rest.len() >= 2 {
            rest[..2].fill(val);
            rest = &mut rest[cnt..];
        } else if cnt != 0 {
            let (out, tail) = rest.split_at_mut(cnt);
            out.fill(val);
            rest = tail;
        }
    }
}

#[inline(always)]
fn insertion(data: &mut [i64]) {
    for i in 1..data.len() {
        let x = data[i];
        let mut j = i;
        while j > 0 && x < data[j - 1] {
            data[j] = data[j - 1];
            j -= 1;
        }
        data[j] = x;
    }
}

#[inline(always)]
fn cswap(s: &mut [i64], i: usize, j: usize) {
    let a = s[i];
    let b = s[j];
    s[i] = a.min(b);
    s[j] = a.max(b);
}

#[inline(always)]
fn small_sort(s: &mut [i64]) {
    match s.len() {
        0 | 1 => {}
        2 => {
            cswap(s, 0, 1);
        }
        3 => {
            cswap(s, 0, 1);
            cswap(s, 1, 2);
            cswap(s, 0, 1);
        }
        4 => {
            cswap(s, 0, 1);
            cswap(s, 2, 3);
            cswap(s, 0, 2);
            cswap(s, 1, 3);
            cswap(s, 1, 2);
        }
        5 => {
            cswap(s, 0, 1);
            cswap(s, 3, 4);
            cswap(s, 2, 4);
            cswap(s, 2, 3);
            cswap(s, 1, 4);
            cswap(s, 0, 3);
            cswap(s, 0, 2);
            cswap(s, 1, 3);
            cswap(s, 1, 2);
        }
        6 => {
            cswap(s, 1, 2);
            cswap(s, 4, 5);
            cswap(s, 0, 2);
            cswap(s, 3, 5);
            cswap(s, 0, 1);
            cswap(s, 3, 4);
            cswap(s, 2, 5);
            cswap(s, 0, 3);
            cswap(s, 1, 4);
            cswap(s, 2, 4);
            cswap(s, 1, 3);
            cswap(s, 2, 3);
        }
        _ => insertion(s),
    }
}

#[inline(always)]
fn msd_radix_small(data: &mut [i64], mut known_diff: u64) {
    let mut buf = [0i64; 256];
    let mut pending = [(0usize, 0usize); 32];
    pending[0] = (0, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, hi) = pending[used];
        let slice = &mut data[lo..hi];
        let mut diff = known_diff;
        known_diff = 0;
        if diff == 0 {
            let f = slice[0] as u64;
            for &x in slice.iter() {
                diff |= (x as u64) ^ f;
            }
        }
        if diff == 0 {
            continue;
        }
        let shift = (64u32 - diff.leading_zeros()).saturating_sub(6);
        let mut counts = [0u8; 64];
        for &x in slice.iter() {
            counts[((((x as u64) ^ (1u64 << 63)) >> shift) & 63) as usize] += 1;
        }
        let mut offsets = [0u8; 64];
        let mut sum = 0u8;
        for b in 0..64 {
            offsets[b] = sum;
            sum += counts[b];
        }
        for &x in slice.iter() {
            let b = ((((x as u64) ^ (1u64 << 63)) >> shift) & 63) as usize;
            let dst = offsets[b] as usize;
            offsets[b] += 1;
            buf[dst] = x;
        }
        slice.copy_from_slice(&buf[..slice.len()]);
        if shift == 0 {
            continue;
        }
        let mut start = 0usize;
        for &c in counts.iter() {
            let cnt = c as usize;
            if cnt > 1 {
                let end = start + cnt;
                if cnt <= 24 {
                    small_sort(&mut slice[start..end]);
                } else {
                    pending[used] = (lo + start, lo + end);
                    used += 1;
                }
            }
            start += cnt;
        }
    }
}

#[inline(never)]
fn inplace_radix(data: &mut [i64]) {
    let mut pending = [(0usize, 0usize); 2048];
    pending[0] = (0, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, hi) = pending[used];
        let slice = &mut data[lo..hi];
        if slice.len() <= 32 {
            small_sort(slice);
            continue;
        }
        let first = (slice[0] as u64) ^ (1 << 63);
        let mut diff = 0u64;
        for &x in slice.iter() {
            diff |= ((x as u64) ^ (1 << 63)) ^ first;
        }
        if diff == 0 {
            continue;
        }
        let shift = (63 - diff.leading_zeros()) & !7;
        let mut ends = [0usize; 256];
        for &x in slice.iter() {
            ends[((((x as u64) ^ (1 << 63)) >> shift) & 255) as usize] += 1;
        }
        let mut next = [0usize; 256];
        let mut sum = 0;
        for i in 0..256 {
            next[i] = sum;
            sum += ends[i];
            ends[i] = sum;
        }
        for bucket in 0..256 {
            while next[bucket] < ends[bucket] {
                let pos = next[bucket];
                let mut val = slice[pos];
                let mut dest = ((((val as u64) ^ (1 << 63)) >> shift) & 255) as usize;
                if dest != bucket {
                    while dest != bucket {
                        val = core::mem::replace(&mut slice[next[dest]], val);
                        next[dest] += 1;
                        dest = ((((val as u64) ^ (1 << 63)) >> shift) & 255) as usize;
                    }
                    slice[pos] = val;
                }
                next[bucket] += 1;
            }
        }
        if shift == 0 {
            continue;
        }
        let mut start = 0;
        for end in ends {
            if end - start > 1 {
                pending[used] = (lo + start, lo + end);
                used += 1;
            }
            start = end;
        }
    }
}

const THRESH: u64 = 65;

#[inline(always)]
fn min_max(data: &[i64]) -> (i64, i64) {
    let mut mn0 = data[0];
    let mut mx0 = mn0;
    let mut mn1 = mn0;
    let mut mx1 = mn0;
    let mut it = data.chunks_exact(2);
    for c in &mut it {
        let a = c[0];
        let b = c[1];
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
        if b < mn1 { mn1 = b; }
        if b > mx1 { mx1 = b; }
    }
    for &a in it.remainder() {
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
    }
    (mn0.min(mn1), mx0.max(mx1))
}

#[inline(always)]
fn scatter_scratch(data: &mut [i64], min: i64, range: u64, sb: &mut [u8]) {
    let bits = 64 - range.leading_zeros();
    let shift = bits.saturating_sub(8);
    let mut counts = [0u8; 256];
    for &x in data.iter() {
        let k = ((x as u64).wrapping_sub(min as u64) >> shift) as u8;
        counts[k as usize] += 1;
    }
    let mut base = 0u64;
    for c in counts.chunks_exact_mut(8) {
        let w = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        let p = w.wrapping_mul(0x0101_0101_0101_0101);
        let ex = (p - w).wrapping_add(base.wrapping_mul(0x0101_0101_0101_0101));
        base += p >> 56;
        c.copy_from_slice(&ex.to_le_bytes());
    }
    let sb: &mut [u8; 1024] = sb.try_into().unwrap();
    for &x in data.iter() {
        let k = ((x as u64).wrapping_sub(min as u64) >> shift) as u8;
        let d = counts[k as usize];
        counts[k as usize] = d.wrapping_add(1);
        let o = ((d & 127) as usize) * 8;
        sb[o..o + 8].copy_from_slice(&x.to_le_bytes());
    }
    for (x, c) in data.iter_mut().zip(sb.chunks_exact(8)) {
        *x = i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
    }
    if shift > 0 {
        let mut last = i64::MIN;
        for i in 0..data.len() {
            let x = data[i];
            if x >= last {
                last = x;
            } else {
                let mut j = i;
                while j > 0 && x < data[j - 1] {
                    data[j] = data[j - 1];
                    j -= 1;
                }
                data[j] = x;
            }
        }
    }
}

/// Blocked order check: one branch per 8 adjacent pairs.
#[inline(always)]
fn ordered<const DESC: bool>(data: &[i64]) -> bool {
    let mut start = 0;
    while start + 16 < data.len() {
        let block = &data[start..start + 17];
        let mut ok = true;
        for k in 0..16 {
            ok &= if DESC { block[k] >= block[k + 1] } else { block[k] <= block[k + 1] };
        }
        if !ok {
            return false;
        }
        start += 16;
    }
    data[start..].windows(2).all(|p| if DESC { p[0] >= p[1] } else { p[0] <= p[1] })
}

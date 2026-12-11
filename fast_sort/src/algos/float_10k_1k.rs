//! Isolated specialist sort for `(float, input=10k, mem_budget=1k)`.
//! L1-resident stack-buffered float sorter for n <= 2048:
//! - Compact 256-slot (2.5 KiB) hash alphabet counting (45x smaller than 112 KiB table)
//! - Single-pass encode into stack `u64` keys
//! - Partial insertion, stack natural-run merge, and out-of-place 10-bit MSD radix
//! - Fused decode on final write-back to `data`.

#[inline(never)]
pub fn sort_float_10k_1k(data: &mut [f64], _scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_gt()) {
        return;
    }
    if data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_lt()) {
        data.reverse();
        return;
    }
    if n <= 2048 {
        sort_u64_stack(data);
        return;
    }
    // General fallback for n > 2048.
    let first = encode(data[0].to_bits());
    let mut diff = 0u64;
    for v in data.iter_mut() {
        let k = encode(v.to_bits());
        diff |= k ^ first;
        *v = f64::from_bits(k);
    }
    radix_inplace(data, diff);
    for v in data.iter_mut() {
        *v = f64::from_bits(decode(v.to_bits()));
    }
}

#[inline(always)]
fn encode(bits: u64) -> u64 {
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn decode(key: u64) -> u64 {
    key ^ ((key >> 63).wrapping_sub(1) | (1u64 << 63))
}

#[inline(never)]
fn sort_u64_stack(data: &mut [f64]) {
    let n = data.len();
    let mut keys = [0u64; 2048];
    let mut first = 0u64;
    let mut diff = 0u64;
    for (i, &v) in data.iter().enumerate() {
        let k = encode(v.to_bits());
        keys[i] = k;
        if i == 0 {
            first = k;
        } else {
            diff |= k ^ first;
        }
    }
    if diff == 0 {
        return;
    }
    let slice = &mut keys[..n];

    if n <= 32 {
        insertion_u64(slice);
        for (dst, &k) in data.iter_mut().zip(slice.iter()) {
            *dst = f64::from_bits(decode(k));
        }
        return;
    }

    // 1. Compact L1-resident hash counting (256 slots = 2.5 KiB) for FewUnique16 / FewUniqueSqrt.
    if count_small_alphabet_256(slice) {
        for (dst, &k) in data.iter_mut().zip(slice.iter()) {
            *dst = f64::from_bits(decode(k));
        }
        return;
    }

    // 2. Natural run detection & fast stack ping-pong merge (OrganPipe, Sawtooth, SortedRuns, AppendTail).
    let mut ends = [0usize; 17];
    let mut runs = 0usize;
    let mut start = 0usize;
    while start < n && runs < 16 {
        let mut end = start + 1;
        if end < n {
            let down = slice[start] > slice[end];
            end += 1;
            if down {
                while end < n && slice[end - 1] > slice[end] {
                    end += 1;
                }
                slice[start..end].reverse();
            } else {
                while end < n && slice[end - 1] <= slice[end] {
                    end += 1;
                }
            }
        }
        runs += 1;
        ends[runs] = end;
        start = end;
    }

    if start == n {
        merge_runs_u64(slice, &mut ends, runs);
        for (dst, &k) in data.iter_mut().zip(slice.iter()) {
            *dst = f64::from_bits(decode(k));
        }
        return;
    }

    // AppendTail: long sorted prefix + small disordered tail.
    if ends[1] >= n / 2 {
        let mid = ends[1];
        let f = slice[mid];
        let d = slice[mid..].iter().fold(0u64, |acc, &x| acc | (x ^ f));
        if d != 0 {
            msd_radix_u64(&mut slice[mid..], d);
        }
        ends[0] = 0;
        ends[1] = mid;
        ends[2] = n;
        merge_runs_u64(slice, &mut ends, 2);
        for (dst, &k) in data.iter_mut().zip(slice.iter()) {
            *dst = f64::from_bits(decode(k));
        }
        return;
    }

    // 3. Nearly-sorted probe + partial insertion (NearlySorted1Pct / NearlySorted5Pct).
    if slice[..32].windows(2).all(|p| p[0] <= p[1]) && partial_insertion_u64(slice, n) {
        for (dst, &k) in data.iter_mut().zip(slice.iter()) {
            *dst = f64::from_bits(decode(k));
        }
        return;
    }

    // 4. Out-of-place 10-bit MSD radix (avg bucket size 1.25 for n=1280!).
    msd_radix_u64(slice, diff);
    for (dst, &k) in data.iter_mut().zip(slice.iter()) {
        *dst = f64::from_bits(decode(k));
    }
}

#[inline(always)]
fn count_small_alphabet_256(a: &mut [u64]) -> bool {
    let mut keys = [0u64; 256];
    let mut counts = [0u16; 256];
    let mut ordered = [0u64; 80];
    let mut distinct = 0usize;
    for &k in a.iter() {
        let mut slot = ((k ^ (k >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 56) as usize;
        let mut probes = 0usize;
        while counts[slot] != 0 && keys[slot] != k {
            probes += 1;
            if probes > 10 {
                return false;
            }
            slot = (slot + 1) & 255;
        }
        if counts[slot] == 0 {
            if distinct == 80 {
                return false;
            }
            keys[slot] = k;
            ordered[distinct] = k;
            distinct += 1;
        }
        counts[slot] += 1;
    }
    insertion_u64(&mut ordered[..distinct]);
    let mut out = 0usize;
    for &k in &ordered[..distinct] {
        let mut slot = ((k ^ (k >> 32)).wrapping_mul(0x9e3779b97f4a7c15) >> 56) as usize;
        while keys[slot] != k {
            slot = (slot + 1) & 255;
        }
        let end = out + counts[slot] as usize;
        a[out..end].fill(k);
        out = end;
    }
    true
}

#[inline(always)]
fn partial_insertion_u64(a: &mut [u64], budget: usize) -> bool {
    let mut moves = 0usize;
    for i in 1..a.len() {
        let x = a[i];
        let mut j = i;
        while j > 0 && x < a[j - 1] {
            a[j] = a[j - 1];
            j -= 1;
            moves += 1;
        }
        a[j] = x;
        if moves > budget {
            return false;
        }
    }
    true
}

#[inline(always)]
fn merge_runs_u64(data: &mut [u64], ends: &mut [usize; 17], mut runs: usize) {
    let n = data.len();
    let mut buf = [0u64; 2048];
    let mut in_buf = false;
    while runs > 1 {
        let mut out_runs = 0usize;
        let mut r = 0usize;
        let mut lo = 0usize;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            if !in_buf {
                merge_two(&data[lo..mid], &data[mid..hi], &mut buf[lo..hi]);
            } else {
                merge_two(&buf[lo..mid], &buf[mid..hi], &mut data[lo..hi]);
            }
            out_runs += 1;
            ends[out_runs] = hi;
            lo = hi;
            r += 2;
        }
        if r < runs {
            if !in_buf {
                buf[lo..n].copy_from_slice(&data[lo..n]);
            } else {
                data[lo..n].copy_from_slice(&buf[lo..n]);
            }
            out_runs += 1;
            ends[out_runs] = n;
        }
        runs = out_runs;
        in_buf = !in_buf;
    }
    if in_buf {
        data.copy_from_slice(&buf[..n]);
    }
}

#[inline(always)]
fn merge_two(left: &[u64], right: &[u64], out: &mut [u64]) {
    let (ln, rn) = (left.len(), right.len());
    if ln > 0 && rn > 0 && left[ln - 1] <= right[0] {
        out[..ln].copy_from_slice(left);
        out[ln..].copy_from_slice(right);
        return;
    }
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < ln && j < rn {
        let l = left[i];
        let r = right[j];
        if r < l {
            out[k] = r;
            j += 1;
        } else {
            out[k] = l;
            i += 1;
        }
        k += 1;
    }
    if i < ln {
        out[k..k + (ln - i)].copy_from_slice(&left[i..]);
    } else if j < rn {
        out[k..k + (rn - j)].copy_from_slice(&right[j..]);
    }
}

#[inline(always)]
fn insertion_u64(a: &mut [u64]) {
    for i in 1..a.len() {
        let x = a[i];
        let mut j = i;
        while j > 0 && x < a[j - 1] {
            a[j] = a[j - 1];
            j -= 1;
        }
        a[j] = x;
    }
}

#[inline(always)]
fn small_sort_u64(s: &mut [u64]) {
    match s.len() {
        0 | 1 => {}
        2 => {
            if s[1] < s[0] {
                s.swap(0, 1);
            }
        }
        3 => {
            if s[1] < s[0] {
                s.swap(0, 1);
            }
            if s[2] < s[1] {
                s.swap(1, 2);
                if s[1] < s[0] {
                    s.swap(0, 1);
                }
            }
        }
        _ => insertion_u64(s),
    }
}

#[inline(never)]
fn msd_radix_u64(data: &mut [u64], mut known_diff: u64) {
    let mut buf = [0u64; 2048];
    let mut pending = [(0usize, 0usize); 64];
    pending[0] = (0, data.len());
    let mut used = 1;
    while used > 0 {
        used -= 1;
        let (lo, hi) = pending[used];
        let slice = &mut data[lo..hi];
        let mut diff = known_diff;
        known_diff = 0;
        if diff == 0 {
            let f = slice[0];
            for &x in slice.iter() {
                diff |= x ^ f;
            }
        }
        if diff == 0 {
            continue;
        }
        let bits = (usize::BITS - slice.len().leading_zeros())
            .saturating_sub(1)
            .clamp(4, 10);
        let bins = 1usize << bits;
        let mask = bins as u64 - 1;
        let shift = (64u32 - diff.leading_zeros()).saturating_sub(bits);
        let mut counts = [0u16; 1024];
        for &x in slice.iter() {
            counts[((x >> shift) & mask) as usize] += 1;
        }
        let mut offsets = [0u16; 1024];
        let mut sum = 0u16;
        for b in 0..bins {
            offsets[b] = sum;
            sum += counts[b];
        }
        for &x in slice.iter() {
            let b = ((x >> shift) & mask) as usize;
            let dst = offsets[b] as usize;
            offsets[b] += 1;
            buf[dst] = x;
        }
        slice.copy_from_slice(&buf[..slice.len()]);
        if shift == 0 {
            continue;
        }
        let mut start = 0usize;
        for &c in &counts[..bins] {
            let cnt = c as usize;
            if cnt > 1 {
                let end = start + cnt;
                if cnt <= 24 {
                    small_sort_u64(&mut slice[start..end]);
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
fn radix_inplace(data: &mut [f64], different: u64) {
    let mut pending = [(0usize, 0usize, 0u64); 1024];
    pending[0] = (0, data.len(), different);
    let mut used = 1;
    let mut counts = [0usize; 256];
    let mut next = [0usize; 256];
    while used > 0 {
        used -= 1;
        let (base, limit, diff) = pending[used];
        let slice = &mut data[base..limit];
        if diff == 0 || slice.len() < 2 {
            continue;
        }
        if slice.len() <= 32 {
            for i in 1..slice.len() {
                let k = slice[i].to_bits();
                let mut j = i;
                while j > 0 && k < slice[j - 1].to_bits() {
                    slice[j] = slice[j - 1];
                    j -= 1;
                }
                slice[j] = f64::from_bits(k);
            }
            continue;
        }
        let shift = (63 - diff.leading_zeros()).saturating_sub(7);
        counts.fill(0);
        for v in slice.iter() {
            counts[((v.to_bits() >> shift) & 255) as usize] += 1;
        }
        let mut sum = 0;
        for b in 0..256 {
            next[b] = sum;
            sum += counts[b];
        }
        let mut start = 0;
        for b in 0..256 {
            let end = start + counts[b];
            while next[b] < end {
                let pos = next[b];
                let mut value = slice[pos];
                loop {
                    let dest = ((value.to_bits() >> shift) & 255) as usize;
                    let idx = next[dest];
                    next[dest] += 1;
                    let displaced = slice[idx];
                    slice[idx] = value;
                    value = displaced;
                    if dest == b {
                        break;
                    }
                }
            }
            start = end;
        }
        if shift == 0 {
            continue;
        }
        let mut start = 0;
        for &c in counts.iter() {
            let end = start + c;
            if c > 1 {
                let f = slice[start].to_bits();
                let mut d = 0u64;
                for v in &slice[start..end] {
                    d |= v.to_bits() ^ f;
                }
                if d != 0 && used < pending.len() {
                    pending[used] = (base + start, base + end, d);
                    used += 1;
                }
            }
            start = end;
        }
    }
}

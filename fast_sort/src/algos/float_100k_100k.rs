//! Zero-collision Suite v2 float specialist (1k-100k Callgrind tier):
//! - Fast O(1)-exit sorted / reversed check (total_cmp bit encoding)
//! - Adaptive natural-run merge (up to 64 runs, non-increasing descending runs) + tail-sort
//! - Sampled partial insertion for nearly-sorted inputs
//! - 8-bit stack-buffered MSD radix sort over reversible IEEE-754 total-order u64 keys
//!   (O(n) worst-case; immune to NaN/inf/log-uniform/skewed bucket collisions).

#[inline(never)]
fn sort_float_100k_100k_nfu(data: &mut [f64], _scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n <= 32 {
        insertion_f(data);
        return;
    }
    if is_sorted_f(data) {
        return;
    }
    if is_reversed_f(data) {
        data.reverse();
        return;
    }
    if adaptive_runs_f(data) {
        return;
    }
    if fu_try(data) {
        return;
    }
    if n <= 12800 {
        msd_stack_f(data);
    } else {
        heapsort_f(data);
    }
}

#[inline(always)]
fn enc(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ ((((b as i64) >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn dec(ord: u64) -> f64 {
    let bits = if (ord >> 63) != 0 {
        ord ^ (1u64 << 63)
    } else {
        !ord
    };
    f64::from_bits(bits)
}

#[inline(always)]
fn is_sorted_f(data: &[f64]) -> bool {
    let n = data.len();
    if enc(data[0]) > enc(data[1]) || enc(data[n - 2]) > enc(data[n - 1]) {
        return false;
    }
    for i in 1..n {
        if enc(data[i - 1]) > enc(data[i]) {
            return false;
        }
    }
    true
}

#[inline(always)]
fn is_reversed_f(data: &[f64]) -> bool {
    let n = data.len();
    if enc(data[0]) < enc(data[1]) || enc(data[n - 2]) < enc(data[n - 1]) {
        return false;
    }
    for i in 1..n {
        if enc(data[i - 1]) < enc(data[i]) {
            return false;
        }
    }
    true
}

#[inline(always)]
fn sampled_nearly_sorted_dir_f(data: &[f64]) -> i8 {
    let n = data.len();
    if n < 256 {
        return 0;
    }
    let step = (n / 64).max(1);
    let mut asc_inv = 0usize;
    let mut desc_inv = 0usize;
    let mut i = step;
    while i < n {
        let a = enc(data[i - step]);
        let b = enc(data[i]);
        if b < a {
            asc_inv += 1;
        } else if b > a {
            desc_inv += 1;
        }
        if asc_inv > 4 && desc_inv > 4 {
            return 0;
        }
        i += step;
    }
    if asc_inv <= 4 { 1 } else { -1 }
}

#[inline(never)]
fn adaptive_runs_f(data: &mut [f64]) -> bool {
    let n = data.len();
    if n < 64 {
        return false;
    }
    let dir = sampled_nearly_sorted_dir_f(data);
    if dir != 0 {
        if dir < 0 {
            data.reverse();
        }
        if partial_insertion_f(data, n / 2) {
            return true;
        }
    }
    let mut ends = [0usize; 65];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    while lo < n && runs < 64 {
        let mut hi = lo + 1;
        if hi < n {
            if enc(data[hi]) < enc(data[hi - 1]) {
                hi += 1;
                while hi < n && enc(data[hi]) <= enc(data[hi - 1]) {
                    hi += 1;
                }
                data[lo..hi].reverse();
            } else {
                hi += 1;
                while hi < n && enc(data[hi]) >= enc(data[hi - 1]) {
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
        if runs == 8 && lo < 128 {
            return false;
        }
    }
    if lo == n {
        if runs <= 1 {
            return true;
        }
        merge_runs_f(data, &mut ends, runs);
        return true;
    }
    if first_asc_end >= (n * 3) / 5 && first_asc_end < n {
        let tail = &mut data[first_asc_end..];
        if tail.len() <= 32 {
            insertion_f(tail);
        } else if tail.len() <= 12800 {
            msd_stack_f(tail);
        } else {
            heapsort_f(tail);
        }
        merge_two_f(data, first_asc_end);
        return true;
    }
    if n >= 256 && sampled_nearly_sorted_f(data) && partial_insertion_f(data, n / 2) {
        return true;
    }
    false
}

#[inline(always)]
fn sampled_nearly_sorted_f(data: &[f64]) -> bool {
    let n = data.len();
    let stride = (n - 1) / 64;
    if stride == 0 {
        return false;
    }
    let mut inv = 0usize;
    for s in 0..64 {
        let i = 1 + s * stride;
        if s != 0 && enc(data[i - stride]) > enc(data[i]) {
            return false;
        }
        if enc(data[i - 1]) > enc(data[i]) {
            inv += 1;
            if inv > 4 {
                return false;
            }
        }
    }
    true
}

#[inline(never)]
fn partial_insertion_f(data: &mut [f64], limit: usize) -> bool {
    let mut moves = 0usize;
    for i in 1..data.len() {
        let v = data[i];
        let kv = enc(v);
        if kv < enc(data[i - 1]) {
            let mut j = i;
            while j > 0 && kv < enc(data[j - 1]) {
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
fn merge_runs_f(data: &mut [f64], ends: &mut [usize; 65], mut runs: usize) {
    let n = data.len();
    if runs >= 3 && n <= 12800 {
        for x in data.iter_mut() {
            *x = f64::from_bits(enc(*x));
        }
        let mut buf = [data[0]; 12800];
        let mut in_buf = false;
        while runs > 1 {
            let mut out = 0usize;
            let mut i = 0usize;
            if !in_buf {
                while i + 1 < runs {
                    let lo = ends[i];
                    let mid = ends[i + 1];
                    let hi = ends[i + 2];
                    let mut l = lo;
                    let mut r = mid;
                    let mut d = lo;
                    while l < mid && r < hi {
                        if data[l].to_bits() <= data[r].to_bits() {
                            buf[d] = data[l];
                            l += 1;
                        } else {
                            buf[d] = data[r];
                            r += 1;
                        }
                        d += 1;
                    }
                    if l < mid {
                        buf[d..hi].copy_from_slice(&data[l..mid]);
                    } else if r < hi {
                        buf[d..hi].copy_from_slice(&data[r..hi]);
                    }
                    out += 1;
                    ends[out] = hi;
                    i += 2;
                }
                if i < runs {
                    let lo = ends[i];
                    let hi = ends[runs];
                    buf[lo..hi].copy_from_slice(&data[lo..hi]);
                    out += 1;
                    ends[out] = hi;
                }
            } else {
                while i + 1 < runs {
                    let lo = ends[i];
                    let mid = ends[i + 1];
                    let hi = ends[i + 2];
                    let mut l = lo;
                    let mut r = mid;
                    let mut d = lo;
                    while l < mid && r < hi {
                        if buf[l].to_bits() <= buf[r].to_bits() {
                            data[d] = buf[l];
                            l += 1;
                        } else {
                            data[d] = buf[r];
                            r += 1;
                        }
                        d += 1;
                    }
                    if l < mid {
                        data[d..hi].copy_from_slice(&buf[l..mid]);
                    } else if r < hi {
                        data[d..hi].copy_from_slice(&buf[r..hi]);
                    }
                    out += 1;
                    ends[out] = hi;
                    i += 2;
                }
                if i < runs {
                    let lo = ends[i];
                    let hi = ends[runs];
                    data[lo..hi].copy_from_slice(&buf[lo..hi]);
                    out += 1;
                    ends[out] = hi;
                }
            }
            in_buf = !in_buf;
            runs = out;
        }
        if in_buf {
            for i in 0..n {
                data[i] = dec(buf[i].to_bits());
            }
        } else {
            for x in data.iter_mut() {
                *x = dec(x.to_bits());
            }
        }
        return;
    }
    while runs > 1 {
        let mut out = 0usize;
        let mut i = 0usize;
        while i + 1 < runs {
            let lo = ends[i];
            let mid = ends[i + 1];
            let hi = ends[i + 2];
            merge_two_f(&mut data[lo..hi], mid - lo);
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
fn merge_two_f(data: &mut [f64], mid: usize) {
    const BUF_CAP: usize = 6400; // 50 KiB on stack
    let n = data.len();
    if mid == 0 || mid == n || enc(data[mid - 1]) <= enc(data[mid]) {
        return;
    }
    let fr = enc(data[mid]);
    let lo = data[..mid].partition_point(|&x| enc(x) <= fr);
    let ll = enc(data[mid - 1]);
    let hi = mid + data[mid..].partition_point(|&x| enc(x) < ll);
    let slice = &mut data[lo..hi];
    let m = mid - lo;
    let slen = slice.len();
    let rlen = slen - m;
    if m == 0 || rlen == 0 {
        return;
    }
    if m <= BUF_CAP {
        let mut buf = [slice[0]; BUF_CAP];
        buf[..m].copy_from_slice(&slice[..m]);
        let mut l = 0usize;
        let mut r = m;
        let mut dst = 0usize;
        while l < m && r < slen {
            if enc(buf[l]) <= enc(slice[r]) {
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
        let mut buf = [slice[0]; BUF_CAP];
        buf[..rlen].copy_from_slice(&slice[m..slen]);
        let mut l = m;
        let mut r = rlen;
        let mut dst = slen;
        while l > 0 && r > 0 {
            dst -= 1;
            if enc(slice[l - 1]) > enc(buf[r - 1]) {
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
    // Fallback symmerge split if > 12800
    let lm = m / 2;
    let pk = enc(slice[lm]);
    let rm = m + slice[m..].partition_point(|&x| enc(x) < pk);
    slice[lm..rm].rotate_left(m - lm);
    let new_mid = lm + (rm - m);
    merge_two_f(&mut slice[..new_mid], lm);
    merge_two_f(&mut slice[new_mid..], rm - new_mid);
}

/// 8-bit stack-buffered MSD radix sort for <= 12800 floats (100 KiB stack, O(n) worst case).
#[inline(never)]
fn insertion_enc_f(slice: &mut [f64]) {
    for i in 1..slice.len() {
        let v = slice[i];
        let vk = v.to_bits();
        if vk < slice[i - 1].to_bits() {
            let mut j = i;
            while j > 0 && vk < slice[j - 1].to_bits() {
                slice[j] = slice[j - 1];
                j -= 1;
            }
            slice[j] = v;
        }
    }
}

#[inline(never)]
fn msd_stack_f(data: &mut [f64]) {
    let n = data.len();
    let first = enc(data[0]);
    let mut buf = [first; 12800];
    let mut root_diff = 0u64;
    for i in 0..n {
        let k = enc(data[i]);
        data[i] = f64::from_bits(k);
        root_diff |= k ^ first;
    }
    if root_diff == 0 {
        let v = dec(first);
        data.fill(v);
        return;
    }

    // (lo, hi, diff, in_buf): in_buf=true means keys live in buf[lo..hi], false means encoded f64 in data[lo..hi]
    let mut stack = [(0usize, 0usize, 0u64, false); 1024];
    let mut sp = 0usize;

    let top_highest = 63 - root_diff.leading_zeros();
    if n >= 2048 && top_highest >= 10 {
        let shift = top_highest - 10;
        let next_diff = root_diff & !((0x7ffu64) << shift);
        let mut counts = [0u16; 2048];
        for i in 0..n {
            counts[((data[i].to_bits() >> shift) & 0x7ff) as usize] += 1;
        }
        let mut offsets = [0u16; 2048];
        let mut sum = 0u16;
        let mut non_empty = 0usize;
        for b in 0..2048 {
            let c = counts[b];
            offsets[b] = sum;
            sum += c;
            if c > 0 { non_empty += 1; }
        }
        if non_empty <= 1 {
            if next_diff != 0 {
                stack[0] = (0, n, next_diff, false);
                sp = 1;
            } else {
                for x in data.iter_mut() { *x = dec(x.to_bits()); }
                return;
            }
        } else {
            let mut write = offsets;
            for i in 0..n {
                let k = data[i].to_bits();
                let b = ((k >> shift) & 0x7ff) as usize;
                let p = write[b] as usize;
                write[b] = (p + 1) as u16;
                buf[p] = k;
            }
            if next_diff == 0 {
                for i in 0..n {
                    data[i] = dec(buf[i]);
                }
                return;
            }
            for b in 0..2048 {
                let c = counts[b] as usize;
                if c == 0 { continue; }
                let st = offsets[b] as usize;
                let en = st + c;
                if c == 1 {
                    data[st] = dec(buf[st]);
                } else if c <= 24 {
                    insertion_u64(&mut buf[st..en]);
                    for i in st..en {
                        data[i] = dec(buf[i]);
                    }
                } else if sp < stack.len() {
                    stack[sp] = (st, en, if c > 256 { 0 } else { next_diff }, true);
                    sp += 1;
                } else {
                    heapsort_u64(&mut buf[st..en]);
                    for i in st..en {
                        data[i] = dec(buf[i]);
                    }
                }
            }
        }
    } else {
        stack[0] = (0, n, root_diff, false);
        sp = 1;
    }

    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff, in_buf) = stack[sp];
        let len = hi - lo;
        if in_buf {
            let slice = &mut buf[lo..hi];
            if len <= 24 {
                insertion_u64(slice);
                for i in lo..hi { data[i] = dec(buf[i]); }
                continue;
            }
            if diff == 0 {
                let f = slice[0];
                for &k in slice.iter() { diff |= k ^ f; }
                if diff == 0 {
                    let v = dec(f);
                    data[lo..hi].fill(v);
                    continue;
                }
            }
            let highest = 63 - diff.leading_zeros();
            if len >= 2048 && highest >= 10 {
                let shift = highest - 10;
                let next_diff = diff & !((0x7ffu64) << shift);
                let mut counts = [0u16; 2048];
                for &k in slice.iter() {
                    counts[((k >> shift) & 0x7ff) as usize] += 1;
                }
                let mut offsets = [0u16; 2048];
                let mut sum = 0u16;
                let mut non_empty = 0usize;
                for b in 0..2048 {
                    let c = counts[b];
                    offsets[b] = sum;
                    sum += c;
                    if c > 0 { non_empty += 1; }
                }
                if non_empty <= 1 {
                    if next_diff != 0 && sp < stack.len() {
                        stack[sp] = (lo, hi, next_diff, true);
                        sp += 1;
                    } else {
                        for i in lo..hi { data[i] = dec(buf[i]); }
                    }
                    continue;
                }
                let mut write = offsets;
                for i in lo..hi {
                    let k = buf[i];
                    let b = ((k >> shift) & 0x7ff) as usize;
                    let p = lo + write[b] as usize;
                    write[b] += 1;
                    data[p] = f64::from_bits(k);
                }
                if next_diff == 0 {
                    for x in &mut data[lo..hi] { *x = dec(x.to_bits()); }
                    continue;
                }
                for b in 0..2048 {
                    let c = counts[b] as usize;
                    if c == 0 { continue; }
                    let st = lo + offsets[b] as usize;
                    let en = st + c;
                    if c == 1 {
                        data[st] = dec(data[st].to_bits());
                    } else if c <= 24 {
                        insertion_enc_f(&mut data[st..en]);
                        for x in &mut data[st..en] { *x = dec(x.to_bits()); }
                    } else if sp < stack.len() {
                        stack[sp] = (st, en, if c > 256 { 0 } else { next_diff }, false);
                        sp += 1;
                    } else {
                        for i in st..en { buf[i] = data[i].to_bits(); }
                        heapsort_u64(&mut buf[st..en]);
                        for i in st..en { data[i] = dec(buf[i]); }
                    }
                }
                continue;
            }
            let bits = (highest + 1).min(8);
            let shift = highest + 1 - bits;
            let num_b = 1usize << bits;
            let mask = (num_b - 1) as u64;
            let next_diff = diff & !(mask << shift);
            let mut counts = [0u16; 256];
            for &k in slice.iter() {
                counts[((k >> shift) & mask) as usize] += 1;
            }
            let mut offsets = [0u16; 256];
            let mut sum = 0u16;
            let mut non_empty = 0usize;
            for b in 0..num_b {
                let c = counts[b];
                offsets[b] = sum;
                sum += c;
                if c > 0 { non_empty += 1; }
            }
            if non_empty <= 1 {
                if next_diff != 0 && sp < stack.len() {
                    stack[sp] = (lo, hi, next_diff, true);
                    sp += 1;
                } else {
                    for i in lo..hi { data[i] = dec(buf[i]); }
                }
                continue;
            }
            let mut write = offsets;
            for i in lo..hi {
                let k = buf[i];
                let b = ((k >> shift) & mask) as usize;
                let p = lo + write[b] as usize;
                write[b] += 1;
                data[p] = f64::from_bits(k);
            }
            if next_diff == 0 {
                for x in &mut data[lo..hi] { *x = dec(x.to_bits()); }
                continue;
            }
            for b in 0..num_b {
                let c = counts[b] as usize;
                if c == 0 { continue; }
                let st = lo + offsets[b] as usize;
                let en = st + c;
                if c == 1 {
                    data[st] = dec(data[st].to_bits());
                } else if c <= 24 {
                    insertion_enc_f(&mut data[st..en]);
                    for x in &mut data[st..en] { *x = dec(x.to_bits()); }
                } else if sp < stack.len() {
                    stack[sp] = (st, en, if c > 256 { 0 } else { next_diff }, false);
                    sp += 1;
                } else {
                    for i in st..en { buf[i] = data[i].to_bits(); }
                    heapsort_u64(&mut buf[st..en]);
                    for i in st..en { data[i] = dec(buf[i]); }
                }
            }
        } else {
            if len <= 24 {
                insertion_enc_f(&mut data[lo..hi]);
                for x in &mut data[lo..hi] { *x = dec(x.to_bits()); }
                continue;
            }
            if diff == 0 {
                let f = data[lo].to_bits();
                for x in &data[lo..hi] { diff |= x.to_bits() ^ f; }
                if diff == 0 {
                    let v = dec(f);
                    data[lo..hi].fill(v);
                    continue;
                }
            }
            let highest = 63 - diff.leading_zeros();
            if len >= 2048 && highest >= 10 {
                let shift = highest - 10;
                let next_diff = diff & !((0x7ffu64) << shift);
                let mut counts = [0u16; 2048];
                for x in &data[lo..hi] {
                    counts[((x.to_bits() >> shift) & 0x7ff) as usize] += 1;
                }
                let mut offsets = [0u16; 2048];
                let mut sum = 0u16;
                let mut non_empty = 0usize;
                for b in 0..2048 {
                    let c = counts[b];
                    offsets[b] = sum;
                    sum += c;
                    if c > 0 { non_empty += 1; }
                }
                if non_empty <= 1 {
                    if next_diff != 0 && sp < stack.len() {
                        stack[sp] = (lo, hi, next_diff, false);
                        sp += 1;
                    } else {
                        for x in &mut data[lo..hi] { *x = dec(x.to_bits()); }
                    }
                    continue;
                }
                let mut write = offsets;
                for i in lo..hi {
                    let k = data[i].to_bits();
                    let b = ((k >> shift) & 0x7ff) as usize;
                    let p = lo + write[b] as usize;
                    write[b] += 1;
                    buf[p] = k;
                }
                if next_diff == 0 {
                    for i in lo..hi { data[i] = dec(buf[i]); }
                    continue;
                }
                for b in 0..2048 {
                    let c = counts[b] as usize;
                    if c == 0 { continue; }
                    let st = lo + offsets[b] as usize;
                    let en = st + c;
                    if c == 1 {
                        data[st] = dec(buf[st]);
                    } else if c <= 24 {
                        insertion_u64(&mut buf[st..en]);
                        for i in st..en { data[i] = dec(buf[i]); }
                    } else if sp < stack.len() {
                        stack[sp] = (st, en, if c > 256 { 0 } else { next_diff }, true);
                        sp += 1;
                    } else {
                        heapsort_u64(&mut buf[st..en]);
                        for i in st..en { data[i] = dec(buf[i]); }
                    }
                }
                continue;
            }
            let bits = (highest + 1).min(8);
            let shift = highest + 1 - bits;
            let num_b = 1usize << bits;
            let mask = (num_b - 1) as u64;
            let next_diff = diff & !(mask << shift);
            let mut counts = [0u16; 256];
            for x in &data[lo..hi] {
                counts[((x.to_bits() >> shift) & mask) as usize] += 1;
            }
            let mut offsets = [0u16; 256];
            let mut sum = 0u16;
            let mut non_empty = 0usize;
            for b in 0..num_b {
                let c = counts[b];
                offsets[b] = sum;
                sum += c;
                if c > 0 { non_empty += 1; }
            }
            if non_empty <= 1 {
                if next_diff != 0 && sp < stack.len() {
                    stack[sp] = (lo, hi, next_diff, false);
                    sp += 1;
                } else {
                    for x in &mut data[lo..hi] { *x = dec(x.to_bits()); }
                }
                continue;
            }
            let mut write = offsets;
            for i in lo..hi {
                let k = data[i].to_bits();
                let b = ((k >> shift) & mask) as usize;
                let p = lo + write[b] as usize;
                write[b] += 1;
                buf[p] = k;
            }
            if next_diff == 0 {
                for i in lo..hi { data[i] = dec(buf[i]); }
                continue;
            }
            for b in 0..num_b {
                let c = counts[b] as usize;
                if c == 0 { continue; }
                let st = lo + offsets[b] as usize;
                let en = st + c;
                if c == 1 {
                    data[st] = dec(buf[st]);
                } else if c <= 24 {
                    insertion_u64(&mut buf[st..en]);
                    for i in st..en { data[i] = dec(buf[i]); }
                } else if sp < stack.len() {
                    stack[sp] = (st, en, if c > 256 { 0 } else { next_diff }, true);
                    sp += 1;
                } else {
                    heapsort_u64(&mut buf[st..en]);
                    for i in st..en { data[i] = dec(buf[i]); }
                }
            }
        }
    }
}

#[inline(always)]
fn insertion_u64(data: &mut [u64]) {
    for i in 1..data.len() {
        let v = data[i];
        if v < data[i - 1] {
            let mut j = i;
            while j > 0 && v < data[j - 1] {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
        }
    }
}

#[inline(always)]
fn insertion_f(data: &mut [f64]) {
    for i in 1..data.len() {
        let v = data[i];
        let kv = enc(v);
        if kv < enc(data[i - 1]) {
            let mut j = i;
            while j > 0 && kv < enc(data[j - 1]) {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
        }
    }
}

#[inline(never)]

#[inline(never)]
fn heapsort_u64(data: &mut [u64]) {
    let n = data.len();
    if n < 2 { return; }
    let mut start = n / 2;
    while start > 0 {
        start -= 1;
        let mut root = start;
        loop {
            let left = 2 * root + 1;
            if left >= n { break; }
            let mut best = if data[left] > data[root] { left } else { root };
            let right = left + 1;
            if right < n && data[right] > data[best] { best = right; }
            if best == root { break; }
            data.swap(root, best);
            root = best;
        }
    }
    let mut end = n - 1;
    while end > 0 {
        data.swap(0, end);
        let mut root = 0;
        loop {
            let left = 2 * root + 1;
            if left >= end { break; }
            let mut best = if data[left] > data[root] { left } else { root };
            let right = left + 1;
            if right < end && data[right] > data[best] { best = right; }
            if best == root { break; }
            data.swap(root, best);
            root = best;
        }
        end -= 1;
    }
}

fn heapsort_f(data: &mut [f64]) {
    let n = data.len();
    for start in (0..n / 2).rev() {
        sift_down_f(data, start, n);
    }
    for end in (1..n).rev() {
        data.swap(0, end);
        sift_down_f(data, 0, end);
    }
}

#[inline(always)]
fn sift_down_f(data: &mut [f64], mut root: usize, end: usize) {
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut best = root;
        if enc(data[best]) < enc(data[left]) {
            best = left;
        }
        if right < end && enc(data[best]) < enc(data[right]) {
            best = right;
        }
        if best == root {
            break;
        }
        data.swap(root, best);
        root = best;
    }
}

#[inline(never)]
fn sort_float_100k_100k_pre_brp(data: &mut [f64], scratch: &mut [u8]) {
    if nfu_try(data, scratch, sort_float_100k_100k_nfu) {
        return;
    }
    sort_float_100k_100k_nfu(data, scratch);
}

#[inline(always)]
fn nfu_enc(bits: u64) -> u64 {
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn nfu_dec(key: u64) -> u64 {
    key ^ ((key >> 63).wrapping_sub(1) | (1u64 << 63))
}

/// Few distinct keys followed by a short tail of fresh values: count the
/// prefix in a tiny hash table (read-only until it is known to apply), sort
/// only the tail, then merge the counted keys with it.
#[cold]
#[inline(never)]
fn nfu_try(data: &mut [f64], scratch: &mut [u8], body: fn(&mut [f64], &mut [u8])) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let mut keys = [0u64; 128];
    let mut cnt = [0usize; 128];
    let mut used = 0usize;
    let mut p = n;
    let mut last_k = nfu_enc(data[0].to_bits());
    let mut last_s = usize::MAX;
    // Cheap gates first: a head of few keys, and a tail of fresh ones.
    for (i, x) in data[..4096].iter().enumerate() {
        let k = nfu_enc(x.to_bits());
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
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
        if i == 4095 {
            last_k = k;
            last_s = s;
        }
    }

    'scan: for i in 4096..n {
        let k = nfu_enc(data[i].to_bits());
        if k == last_k && last_s != usize::MAX {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 64 {
                    p = i;
                    break 'scan;
                }
                keys[s] = k;
                cnt[s] = 1;
                used += 1;
                break;
            }
            if keys[s] == k {
                cnt[s] += 1;
                break;
            }
            s = (s + 1) & 127;
        }
        last_k = k;
        last_s = s;
    }
    // No tail: the file's own few-unique path is faster. Long tail: not this shape.
    if p < n - n / 8 {
        return false;
    }
    let mut uk = [0u64; 64];
    let mut uc = [0usize; 64];
    let mut m = 0usize;
    for s in 0..128 {
        if cnt[s] != 0 {
            let (k, c) = (keys[s], cnt[s]);
            let mut j = m;
            while j > 0 && uk[j - 1] > k {
                uk[j] = uk[j - 1];
                uc[j] = uc[j - 1];
                j -= 1;
            }
            uk[j] = k;
            uc[j] = c;
            m += 1;
        }
    }
    if p < n {
        body(&mut data[p..], scratch);
    }
    // The counted prefix is free space now: merge forward, the write cursor
    // never passes the tail read cursor (placed prefix keys <= p).
    let mut w = 0usize;
    let mut t = p;
    for j in 0..m {
        let k = uk[j];
        while t < n && nfu_enc(data[t].to_bits()) < k {
            data[w] = data[t];
            w += 1;
            t += 1;
        }
        let c = uc[j];
        data[w..w + c].fill(f64::from_bits(nfu_dec(k)));
        w += c;
    }
    true
}

#[inline(never)]
pub fn sort_float_100k_100k(data: &mut [f64], scratch: &mut [u8]) {
    if brp_try_f(data, scratch, sort_float_100k_100k_pre_brp) {
        return;
    }
    sort_float_100k_100k_pre_brp(data, scratch);
}

#[inline(always)]
fn brpf_key(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ ((((b as i64) >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn brpf_ins(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let xk = brpf_key(x);
        let mut j = i;
        while j > 0 && brpf_key(v[j - 1]) > xk {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

#[cold]
#[inline(never)]
fn brp_try_f(data: &mut [f64], scratch: &mut [u8], body: fn(&mut [f64], &mut [u8])) -> bool {
    let n = data.len();
    if n < 2048 {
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
            let x = data[i].to_bits();
            if x != data[i + bb].to_bits() || x != data[i + (r - 1) * bb].to_bits() {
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
    let mut xp = [0.0f64; 8];
    let mut ex = [0.0f64; 24];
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
            let mut same = true;
            for (&x, &y) in dst.iter().zip(src.iter()) {
                if x.to_bits() != y.to_bits() {
                    same = false;
                    break;
                }
            }
            if !same {
                for (&x, &y) in dst.iter().zip(src.iter()) {
                    if x.to_bits() != y.to_bits() {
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
            if xp[i].to_bits() == xp[j].to_bits() {
                return false;
            }
        }
    }
    ex[m..m + rem].copy_from_slice(&data[..rem]);
    let ne0 = m + rem;
    body(&mut data[..b], scratch);
    brpf_ins(&mut xp[..m]);
    brpf_ins(&mut ex[..ne0]);
    let hn = b.min(16);
    let mut head = [0.0f64; 16];
    head[..hn].copy_from_slice(&data[..hn]);
    let mut w = n;
    let mut ne = ne0;
    let mut np = m;
    let mut i = b;
    while i > 0 {
        i -= 1;
        let s = if i < 16 { head[i] } else { data[i] };
        let ks = brpf_key(s);
        while ne > 0 && brpf_key(ex[ne - 1]) > ks {
            ne -= 1;
            w -= 1;
            data[w] = ex[ne];
        }
        let mut c = q;
        while ne > 0 && brpf_key(ex[ne - 1]) == ks {
            ne -= 1;
            c += 1;
        }
        if np > 0 && brpf_key(xp[np - 1]) == ks {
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



#[inline(never)]
fn fu_try(data: &mut [f64]) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    let step = n / 64;
    let mut tab = [0u64; 128];
    let mut dup = false;
    for k in 0..64 {
        let b = data[k * step].to_bits() | 1;
        let s = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        dup |= tab[s] == b;
        tab[s] = b;
    }
    dup && fu_count(data)
}

#[cold]
#[inline(never)]
fn fu_count(data: &mut [f64]) -> bool {
    let n = data.len();
    let mut keys = [0u64; 1024];
    let mut cnt = [0u32; 1024];
    let mut used = 0usize;
    for x in data.iter() {
        let k = nfu_enc(x.to_bits());
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 54) as usize;
        loop {
            if cnt[s] == 0 {
                if used == 512 {
                    return false;
                }
                keys[s] = k;
                cnt[s] = 1;
                used += 1;
                break;
            }
            if keys[s] == k {
                cnt[s] += 1;
                break;
            }
            s = (s + 1) & 1023;
        }
    }
    let mut uk = [0u64; 512];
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
        data[w..w + c].fill(f64::from_bits(nfu_dec(uk[j])));
        w += c;
    }
    true
}


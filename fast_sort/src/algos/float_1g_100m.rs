//! High-throughput Scale-tier float specialist over reversible IEEE-754 total-order keys:
//! - Fast vectorized sorted/reversed early exit
//! - 128-run natural run detector + 192 KiB stack-buffered merge
//! - Fast append_tail split + merge
//! - 256-sample nearly-sorted partial insertion
//! - 4096-slot open-addressed small-alphabet hash counting (few_unique_16, few_unique_sqrt)
//! - 64-way L1-dTLB-friendly 4-lane MSD radix + 192 KiB stack-buffered 8-bit MSD sub-buckets

#[inline(always)]
fn encode(bits: u64) -> u64 {
    bits ^ (((bits as i64 >> 63) as u64) | (1u64 << 63))
}

#[inline(always)]
fn decode(key: u64) -> u64 {
    key ^ ((key >> 63).wrapping_sub(1) | (1u64 << 63))
}

#[inline(never)]
fn sort_float_1g_100m_rbody(data: &mut [f64], scratch: &mut [u8]) {
    if repeated_scan_f(data) {
        return;
    }
    match few_unique_f(data) {
        1 => return,
        2 => {
            encode_slice(data);
            quicksort_keys(data);
            decode_slice(data);
            return;
        }
        _ => {}
    }
    if few_unique_fz(data, scratch) {
        return;
    }
    if arith_place_scale(data) {
        return;
    }
    if data.len() >= 65536 && rm_runs(data, scratch) {
        return;
    }
    sort_float_1g_100m_inner(data, scratch);
}

#[inline(never)]
fn sort_float_1g_100m_inner(data: &mut [f64], scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n <= 32 {
        encode_slice(data);
        insertion(data);
        decode_slice(data);
        return;
    }
    // Fast vectorized sorted / reversed check (O(1) exit on random data)
    if !data[0].total_cmp(&data[1]).is_gt()
        && data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_gt())
    {
        return;
    }
    if !data[0].total_cmp(&data[1]).is_lt()
        && data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_lt())
    {
        data.reverse();
        return;
    }

    // Small-alphabet hash counting BEFORE full-array encode (catches few_unique_16 & few_unique_sqrt in 1 pass!)
    if n >= 4096 && n <= u32::MAX as usize && count_small_alphabet_raw(data) {
        return;
    }

    // Encode all floats into reversible u64 total-order keys in-place.
    let mut diff = 0u64;
    let first = encode(data[0].to_bits());
    for v in data.iter_mut() {
        let k = encode(v.to_bits());
        diff |= k ^ first;
        *v = f64::from_bits(k);
    }
    if diff == 0 {
        decode_slice(data);
        return;
    }

    // O(1)-exit 128-run natural run & append_tail detector.
    let mut ends = [0usize; 129];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    while lo < n && runs < 128 {
        let mut hi = lo + 1;
        if hi < n {
            if data[hi].to_bits() < data[hi - 1].to_bits() {
                hi += 1;
                while hi < n && data[hi].to_bits() < data[hi - 1].to_bits() {
                    hi += 1;
                }
                data[lo..hi].reverse();
            } else {
                hi += 1;
                while hi < n && data[hi].to_bits() >= data[hi - 1].to_bits() {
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
    }

    if lo == n {
        if runs > 1 {
            merge_all_runs(data, &mut ends, runs, scratch);
        }
        decode_slice(data);
        return;
    }

    // Detect append_tail: >= 75% sorted prefix followed by disordered tail.
    if first_asc_end >= n - n / 4 && first_asc_end < n {
        sort_general(&mut data[first_asc_end..], 0);
        merge_two_s(data, first_asc_end, scratch);
        decode_slice(data);
        return;
    }

    // Sampled nearly-sorted check (O(1) cost).
    if n >= 4096 && sampled_nearly_sorted(data) && partial_insertion(data, n / 2) {
        decode_slice(data);
        return;
    }

    // Evenly spaced keys in mostly ascending order can be placed directly.
    if n >= 4096 && sampled_ascending(data) {
        decode_slice(data);
        if place_interpolated(data) {
            return;
        }
        encode_slice(data);
    }



    sort_general(data, diff);
    decode_slice(data);
}

#[inline(always)]
fn encode_slice(data: &mut [f64]) {
    for v in data.iter_mut() {
        *v = f64::from_bits(encode(v.to_bits()));
    }
}

#[inline(always)]
fn decode_slice(data: &mut [f64]) {
    for v in data.iter_mut() {
        *v = f64::from_bits(decode(v.to_bits()));
    }
}

#[inline(never)]
fn count_small_alphabet_raw(data: &mut [f64]) -> bool {
    // Quick probe on first 512 elements: if > 128 distinct, abort immediately (~0.01ms)!
    const SLOTS: usize = 8192;
    const MASK: usize = SLOTS - 1;
    let mut keys = [0u64; SLOTS];
    let mut counts = [0u32; SLOTS];
    let mut distinct = [0u64; 4096];
    let mut num_distinct = 0usize;

    // Fast probe on first 1024 elements
    let probe_len = data.len().min(1024);
    for &v in &data[..probe_len] {
        let k = encode(v.to_bits());
        let mut slot = ((k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 51) as usize & MASK;
        loop {
            if counts[slot] == 0 {
                if num_distinct >= 960 {
                    return false;
                }
                keys[slot] = k;
                counts[slot] = 1;
                distinct[num_distinct] = k;
                num_distinct += 1;
                break;
            }
            if keys[slot] == k {
                counts[slot] += 1;
                break;
            }
            slot = (slot + 1) & MASK;
        }
    }

    // Full scan
    for &v in &data[probe_len..] {
        let k = encode(v.to_bits());
        let mut slot = ((k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 51) as usize & MASK;
        loop {
            if counts[slot] == 0 {
                if num_distinct >= 4096 {
                    return false;
                }
                keys[slot] = k;
                counts[slot] = 1;
                distinct[num_distinct] = k;
                num_distinct += 1;
                break;
            }
            if keys[slot] == k {
                counts[slot] += 1;
                break;
            }
            slot = (slot + 1) & MASK;
        }
    }

    // Sort the <= 4096 distinct keys using shellsort/heapsort
    let dslice = &mut distinct[..num_distinct];
    sort_u64_small(dslice);

    let mut out = 0usize;
    for &k in dslice.iter() {
        let mut slot = ((k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 51) as usize & MASK;
        while keys[slot] != k {
            slot = (slot + 1) & MASK;
        }
        let cnt = counts[slot] as usize;
        data[out..out + cnt].fill(f64::from_bits(decode(k)));
        out += cnt;
    }
    true
}

#[inline(never)]
fn sort_u64_small(a: &mut [u64]) {
    let n = a.len();
    for start in (0..n / 2).rev() {
        let mut root = start;
        while root * 2 + 1 < n {
            let mut child = root * 2 + 1;
            if child + 1 < n && a[child] < a[child + 1] {
                child += 1;
            }
            if a[root] >= a[child] {
                break;
            }
            a.swap(root, child);
            root = child;
        }
    }
    for end in (1..n).rev() {
        a.swap(0, end);
        let mut root = 0;
        while root * 2 + 1 < end {
            let mut child = root * 2 + 1;
            if child + 1 < end && a[child] < a[child + 1] {
                child += 1;
            }
            if a[root] >= a[child] {
                break;
            }
            a.swap(root, child);
            root = child;
        }
    }
}

#[inline(never)]
fn sort_general(data: &mut [f64], mut diff: u64) {
    let n = data.len();
    if n <= 32 {
        insertion(data);
        return;
    }
    if n >= 65536 && sample_has_dups_keys(data) {
        quicksort_keys(data);
        return;
    }
    if diff == 0 {
        let first = data[0].to_bits();
        for &v in data.iter() {
            diff |= v.to_bits() ^ first;
        }
        if diff == 0 {
            return;
        }
    }
    if n <= 24576 {
        msd_stack_buffered(data, diff);
        return;
    }
    msd_radix(data, diff);
}

#[inline(never)]
fn merge_all_runs(data: &mut [f64], ends: &mut [usize; 129], mut runs: usize, scratch: &mut [u8]) {
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut lo = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            merge_two_s(&mut data[lo..hi], mid - lo, scratch);
            next += 1;
            ends[next] = hi;
            lo = hi;
            r += 2;
        }
        if r < runs {
            next += 1;
            ends[next] = data.len();
        }
        runs = next;
    }
}

#[inline(never)]
fn merge_two(data: &mut [f64], mid: usize) {
    let mut buf = [0u64; 24576]; // 192 KiB stack buffer
    let mut stack = [(0usize, 0usize, 0usize); 128];
    stack[0] = (0, mid, data.len());
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, mid, hi) = stack[sp];
        if lo == mid || mid == hi || data[mid - 1].to_bits() <= data[mid].to_bits() {
            continue;
        }
        let left_len = mid - lo;
        let right_len = hi - mid;
        if left_len <= buf.len() {
            for (v, d) in data[lo..mid].iter().zip(&mut buf[..left_len]) {
                *d = v.to_bits();
            }
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            while a < left_len && b < hi {
                let y = data[b].to_bits();
                let x = buf[a];
                if y < x {
                    data[out] = f64::from_bits(y);
                    b += 1;
                } else {
                    data[out] = f64::from_bits(x);
                    a += 1;
                }
                out += 1;
            }
            while a < left_len {
                data[out] = f64::from_bits(buf[a]);
                a += 1;
                out += 1;
            }
            continue;
        }
        if right_len <= buf.len() {
            for (v, d) in data[mid..hi].iter().zip(&mut buf[..right_len]) {
                *d = v.to_bits();
            }
            let mut a = mid;
            let mut b = right_len;
            let mut out = hi;
            while a > lo && b > 0 {
                out -= 1;
                let x = data[a - 1].to_bits();
                let y = buf[b - 1];
                if x > y {
                    a -= 1;
                    data[out] = f64::from_bits(x);
                } else {
                    b -= 1;
                    data[out] = f64::from_bits(y);
                }
            }
            while b > 0 {
                out -= 1;
                b -= 1;
                data[out] = f64::from_bits(buf[b]);
            }
            continue;
        }
        let (first, second);
        if left_len > right_len {
            first = lo + left_len / 2;
            let pivot = data[first].to_bits();
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() < pivot {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            second = a;
        } else {
            second = mid + right_len / 2;
            let pivot = data[second].to_bits();
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() <= pivot {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            first = a;
        }
        data[first..second].rotate_left(mid - first);
        let new_mid = first + (second - mid);
        let l1 = new_mid - lo;
        let l2 = hi - new_mid;
        if l1 > l2 {
            if first > lo && new_mid > first {
                stack[sp] = (lo, first, new_mid);
                sp += 1;
            }
            if second > new_mid && hi > second {
                stack[sp] = (new_mid, second, hi);
                sp += 1;
            }
        } else {
            if second > new_mid && hi > second {
                stack[sp] = (new_mid, second, hi);
                sp += 1;
            }
            if first > lo && new_mid > first {
                stack[sp] = (lo, first, new_mid);
                sp += 1;
            }
        }
    }
}

#[inline(never)]
fn msd_stack_buffered(all: &mut [f64], root_diff: u64) {
    let mut buf = [0u64; 24576]; // 192 KiB stack
    let mut stack = [(0usize, 0usize, 0u64); 512];
    stack[0] = (0, all.len(), root_diff);
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff) = stack[sp];
        let slice = &mut all[lo..hi];
        let n = slice.len();
        if n <= 32 {
            insertion(slice);
            continue;
        }
        if diff == 0 {
            let first = slice[0].to_bits();
            for &v in slice.iter() {
                diff |= v.to_bits() ^ first;
            }
            if diff == 0 {
                continue;
            }
        }
        let highest = 63 - diff.leading_zeros();
        let shift = highest.saturating_sub(7);
        let next_diff = diff & !((0xffu64) << shift);

        let mut counts = [0u16; 256];
        for &v in slice.iter() {
            counts[((v.to_bits() >> shift) & 0xff) as usize] += 1;
        }
        let mut offsets = [0u16; 256];
        let mut sum = 0u16;
        let mut non_empty = 0usize;
        for b in 0..256 {
            let c = counts[b];
            offsets[b] = sum;
            sum += c;
            if c > 0 {
                non_empty += 1;
            }
        }
        if non_empty <= 1 {
            if next_diff != 0 {
                stack[sp] = (lo, hi, next_diff);
                sp += 1;
            }
            continue;
        }
        for &v in slice.iter() {
            let k = v.to_bits();
            let b = ((k >> shift) & 0xff) as usize;
            let dst = offsets[b] as usize;
            offsets[b] += 1;
            buf[dst] = k;
        }
        for (dst, &k) in slice.iter_mut().zip(&buf[..n]) {
            *dst = f64::from_bits(k);
        }
        if next_diff == 0 {
            continue;
        }
        let mut start = 0usize;
        for b in 0..256 {
            let len = counts[b] as usize;
            let end = start + len;
            if len > 1 {
                if len <= 32 {
                    insertion(&mut slice[start..end]);
                } else if sp < stack.len() {
                    stack[sp] = (lo + start, lo + end, next_diff);
                    sp += 1;
                } else {
                    heapsort(&mut slice[start..end]);
                }
            }
            start = end;
        }
    }
}

#[inline(never)]
fn msd_radix(data: &mut [f64], root_diff: u64) {
    let mut stack = [(0usize, 0usize, 0u64); 2048];
    stack[0] = (0, data.len(), root_diff);
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, hi, mut diff) = stack[sp];
        let slice = &mut data[lo..hi];
        let n = slice.len();
        if n <= 32 {
            insertion(slice);
            continue;
        }
        if diff == 0 {
            let first = slice[0].to_bits();
            for &v in slice.iter() {
                diff |= v.to_bits() ^ first;
            }
            if diff == 0 {
                continue;
            }
        }
        if n <= 24576 {
            msd_stack_buffered(slice, diff);
            continue;
        }
        if (diff >> 52) != 0 && n > 24576 {
            let next_diff = diff & ((1u64 << 52) - 1);
            let mut counts = [0usize; 4096];
            for &v in slice.iter() {
                counts[(v.to_bits() >> 52) as usize] += 1;
            }
            let mut next = [0usize; 4096];
            let mut ends = [0usize; 4096];
            let mut active = [0u16; 4096];
            let mut num_active = 0usize;
            let mut sum = 0usize;
            for b in 0..4096 {
                let c = counts[b];
                next[b] = sum;
                sum += c;
                ends[b] = sum;
                if c > 0 {
                    active[num_active] = b as u16;
                    num_active += 1;
                }
            }
            if num_active <= 1 {
                if next_diff != 0 {
                    stack[sp] = (lo, hi, 0);
                    sp += 1;
                }
                continue;
            }
            for &b16 in &active[..num_active] {
                let bucket = b16 as usize;
                while ends[bucket] - next[bucket] >= 4 {
                    let base = next[bucket];
                    let mut vals = [slice[base], slice[base + 1], slice[base + 2], slice[base + 3]];
                    let mut dests = [
                        (vals[0].to_bits() >> 52) as usize,
                        (vals[1].to_bits() >> 52) as usize,
                        (vals[2].to_bits() >> 52) as usize,
                        (vals[3].to_bits() >> 52) as usize,
                    ];
                    next[bucket] += 4;
                    while dests[0] != bucket || dests[1] != bucket || dests[2] != bucket || dests[3] != bucket {
                        for lane in 0..4 {
                            let d = dests[lane];
                            if d != bucket {
                                let pos = next[d];
                                next[d] = pos + 1;
                                vals[lane] = core::mem::replace(&mut slice[pos], vals[lane]);
                                dests[lane] = (vals[lane].to_bits() >> 52) as usize;
                            }
                        }
                    }
                    slice[base] = vals[0];
                    slice[base + 1] = vals[1];
                    slice[base + 2] = vals[2];
                    slice[base + 3] = vals[3];
                }
                while next[bucket] < ends[bucket] {
                    let idx = next[bucket];
                    let mut val = slice[idx];
                    let mut dest = (val.to_bits() >> 52) as usize;
                    if dest != bucket {
                        while dest != bucket {
                            let pos = next[dest];
                            next[dest] = pos + 1;
                            val = core::mem::replace(&mut slice[pos], val);
                            dest = (val.to_bits() >> 52) as usize;
                        }
                        slice[idx] = val;
                    }
                    next[bucket] += 1;
                }
            }
            if next_diff == 0 {
                continue;
            }
            let mut start = 0usize;
            for &b16 in &active[..num_active] {
                let b = b16 as usize;
                let end = ends[b];
                let len = end - start;
                if len > 1 {
                    if len <= 32 {
                        insertion(&mut slice[start..end]);
                    } else if len <= 24576 {
                        msd_stack_buffered(&mut slice[start..end], next_diff);
                    } else if sp < stack.len() {
                        stack[sp] = (lo + start, lo + end, next_diff);
                        sp += 1;
                    } else {
                        heapsort(&mut slice[start..end]);
                    }
                }
                start = end;
            }
            continue;
        }
        let highest = 63 - diff.leading_zeros();
        let shift = highest.saturating_sub(5);
        let next_diff = diff & !((0x3fu64) << shift);

        let mut c0 = [0usize; 64];
        let mut c1 = [0usize; 64];
        let mut c2 = [0usize; 64];
        let mut c3 = [0usize; 64];
        let chunks = slice.chunks_exact(4);
        let rem = chunks.remainder();
        for ch in chunks {
            c0[((ch[0].to_bits() >> shift) & 0x3f) as usize] += 1;
            c1[((ch[1].to_bits() >> shift) & 0x3f) as usize] += 1;
            c2[((ch[2].to_bits() >> shift) & 0x3f) as usize] += 1;
            c3[((ch[3].to_bits() >> shift) & 0x3f) as usize] += 1;
        }
        for &v in rem {
            c0[((v.to_bits() >> shift) & 0x3f) as usize] += 1;
        }
        let mut next = [0usize; 64];
        let mut ends = [0usize; 64];
        let mut sum = 0usize;
        let mut non_empty = 0usize;
        for b in 0..64 {
            let cnt = c0[b] + c1[b] + c2[b] + c3[b];
            next[b] = sum;
            sum += cnt;
            ends[b] = sum;
            if cnt > 0 {
                non_empty += 1;
            }
        }
        if non_empty <= 1 {
            if next_diff != 0 {
                stack[sp] = (lo, hi, 0);
                sp += 1;
            }
            continue;
        }

        for bucket in 0..64 {
            while ends[bucket] - next[bucket] >= 4 {
                let base = next[bucket];
                let mut vals = [slice[base], slice[base + 1], slice[base + 2], slice[base + 3]];
                let mut dests = [
                    ((vals[0].to_bits() >> shift) & 0x3f) as usize,
                    ((vals[1].to_bits() >> shift) & 0x3f) as usize,
                    ((vals[2].to_bits() >> shift) & 0x3f) as usize,
                    ((vals[3].to_bits() >> shift) & 0x3f) as usize,
                ];
                next[bucket] += 4;
                while dests[0] != bucket || dests[1] != bucket || dests[2] != bucket || dests[3] != bucket {
                    for lane in 0..4 {
                        let d = dests[lane];
                        if d != bucket {
                            let pos = next[d];
                            next[d] = pos + 1;
                            vals[lane] = core::mem::replace(&mut slice[pos], vals[lane]);
                            dests[lane] = ((vals[lane].to_bits() >> shift) & 0x3f) as usize;
                        }
                    }
                }
                slice[base] = vals[0];
                slice[base + 1] = vals[1];
                slice[base + 2] = vals[2];
                slice[base + 3] = vals[3];
            }
            while next[bucket] < ends[bucket] {
                let idx = next[bucket];
                let mut val = slice[idx];
                let mut dest = ((val.to_bits() >> shift) & 0x3f) as usize;
                if dest != bucket {
                    while dest != bucket {
                        let pos = next[dest];
                        next[dest] = pos + 1;
                        val = core::mem::replace(&mut slice[pos], val);
                        dest = ((val.to_bits() >> shift) & 0x3f) as usize;
                    }
                    slice[idx] = val;
                }
                next[bucket] += 1;
            }
        }

        if next_diff == 0 {
            continue;
        }
        let mut start = 0usize;
        for b in 0..64 {
            let end = ends[b];
            let len = end - start;
            if len > 1 {
                if len <= 32 {
                    insertion(&mut slice[start..end]);
                } else if len <= 24576 {
                    msd_stack_buffered(&mut slice[start..end], next_diff);
                } else if sp < stack.len() {
                    stack[sp] = (lo + start, lo + end, 0);
                    sp += 1;
                } else {
                    heapsort(&mut slice[start..end]);
                }
            }
            start = end;
        }
    }
}

#[inline(always)]
fn sampled_nearly_sorted(data: &[f64]) -> bool {
    let stride = (data.len() - 1) / 256;
    let mut inversions = 0usize;
    for sample in 0..256 {
        let i = 1 + sample * stride;
        if sample != 0 && data[i - stride].to_bits() > data[i].to_bits() {
            return false;
        }
        if data[i - 1].to_bits() > data[i].to_bits() {
            inversions += 1;
            if inversions > 8 {
                return false;
            }
        }
    }
    true
}

#[inline(never)]
fn partial_insertion(data: &mut [f64], limit: usize) -> bool {
    let mut moves = 0usize;
    for i in 1..data.len() {
        let v = data[i];
        let vk = v.to_bits();
        if vk < data[i - 1].to_bits() {
            let mut j = i;
            while j > 0 && vk < data[j - 1].to_bits() {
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

#[inline(always)]
fn insertion(data: &mut [f64]) {
    for i in 1..data.len() {
        let v = data[i];
        let vk = v.to_bits();
        if vk < data[i - 1].to_bits() {
            let mut j = i;
            while j > 0 && vk < data[j - 1].to_bits() {
                data[j] = data[j - 1];
                j -= 1;
            }
            data[j] = v;
        }
    }
}

#[inline(never)]
fn heapsort(data: &mut [f64]) {
    let n = data.len();
    for start in (0..n / 2).rev() {
        sift(data, start, n);
    }
    for end in (1..n).rev() {
        data.swap(0, end);
        sift(data, 0, end);
    }
}

#[inline(always)]
fn sift(data: &mut [f64], mut root: usize, end: usize) {
    while root * 2 + 1 < end {
        let mut child = root * 2 + 1;
        if child + 1 < end && data[child].to_bits() < data[child + 1].to_bits() {
            child += 1;
        }
        if data[root].to_bits() >= data[child].to_bits() {
            break;
        }
        data.swap(root, child);
        root = child;
    }
}

#[inline(always)]
fn sampled_ascending(data: &[f64]) -> bool {
    let last = data.len() - 1;
    let mut prev = data[0];
    let mut ascending = 0;
    for j in 1..64 {
        let v = data[j * last / 63];
        ascending += (prev.to_bits() < v.to_bits()) as usize;
        prev = v;
    }
    ascending >= 44
}

// Place each key at its interpolated rank when the keys are an evenly spaced
// set. A collision or out-of-range rank aborts (the multiset is unchanged);
// success still requires a final ordered scan, so correctness never depends
// on the spacing guess.
#[inline(never)]
fn place_interpolated(data: &mut [f64]) -> bool {
    let n = data.len();
    let mut min = data[0];
    let mut max = data[0];
    for &x in data.iter() {
        if x.is_nan() {
            return false;
        }
        min = if x < min { x } else { min };
        max = if x > max { x } else { max };
    }
    if !(max > min) || !min.is_finite() || !max.is_finite() {
        return false;
    }
    let top = (n - 1) as f64;
    let scale = top / (max - min);
    if !scale.is_finite() {
        return false;
    }
    let rank = |v: f64| -> usize {
        let t = (v - min) * scale;
        let r = (t + 0.5) as usize;
        // Off-grid keys are not evenly spaced: reject immediately.
        if t >= -0.25 && t < top + 0.25 && (t - r as f64).abs() < 0.001 {
            r
        } else {
            usize::MAX
        }
    };
    for i in 0..n {
        loop {
            let at = rank(data[i]);
            if at == i {
                break;
            }
            if at >= n || rank(data[at]) == at {
                return false;
            }
            data.swap(i, at);
        }
    }
    data.windows(2).all(|p| !p[0].total_cmp(&p[1]).is_gt())
}

#[inline(always)]
fn scr_get(s: &[u8], i: usize) -> u64 {
    u64::from_ne_bytes(s[i * 8..i * 8 + 8].try_into().unwrap())
}

/// Merge with caller scratch as the side buffer; splits by rotation only when
/// both halves exceed the scratch capacity. Keys are encoded total-order bits.
#[inline(never)]
fn merge_two_s(data: &mut [f64], mid: usize, scratch: &mut [u8]) {
    let cap = scratch.len() / 8;
    if cap < 32768 {
        merge_two(data, mid);
        return;
    }
    let mut stack = [(0usize, 0usize, 0usize); 128];
    stack[0] = (0, mid, data.len());
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, mid, hi) = stack[sp];
        if lo == mid || mid == hi || data[mid - 1].to_bits() <= data[mid].to_bits() {
            continue;
        }
        let left_len = mid - lo;
        let right_len = hi - mid;
        if left_len <= right_len && left_len <= cap {
            let buf = &mut scratch[..left_len * 8];
            for (v, d) in data[lo..mid].iter().zip(buf.chunks_exact_mut(8)) {
                d.copy_from_slice(&v.to_bits().to_ne_bytes());
            }
            let buf = &scratch[..left_len * 8];
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            if ms_irregular(buf, 0, left_len, data, mid, hi) {
                while a < left_len && b < hi {
                    let x = scr_get(buf, a);
                    let y = data[b].to_bits();
                    let right = y < x;
                    data[out] = f64::from_bits(if right { y } else { x });
                    b += right as usize;
                    a += (!right) as usize;
                    out += 1;
                }
            } else {
                while a < left_len && b < hi {
                    let x = scr_get(buf, a);
                    let y = data[b].to_bits();
                    if y < x {
                        data[out] = f64::from_bits(y);
                        b += 1;
                    } else {
                        data[out] = f64::from_bits(x);
                        a += 1;
                    }
                    out += 1;
                }
            }
            while a < left_len {
                data[out] = f64::from_bits(scr_get(buf, a));
                a += 1;
                out += 1;
            }
            continue;
        }
        if right_len <= cap {
            let buf = &mut scratch[..right_len * 8];
            for (v, d) in data[mid..hi].iter().zip(buf.chunks_exact_mut(8)) {
                d.copy_from_slice(&v.to_bits().to_ne_bytes());
            }
            let buf = &scratch[..right_len * 8];
            let mut a = mid;
            let mut b = right_len;
            let mut out = hi;
            if ms_irregular_rev(buf, right_len, data, lo, mid) {
                while a > lo && b > 0 {
                    out -= 1;
                    let x = data[a - 1].to_bits();
                    let y = scr_get(buf, b - 1);
                    let left = x > y;
                    data[out] = f64::from_bits(if left { x } else { y });
                    a -= left as usize;
                    b -= (!left) as usize;
                }
            } else {
                while a > lo && b > 0 {
                    out -= 1;
                    let x = data[a - 1].to_bits();
                    let y = scr_get(buf, b - 1);
                    if x > y {
                        a -= 1;
                        data[out] = f64::from_bits(x);
                    } else {
                        b -= 1;
                        data[out] = f64::from_bits(y);
                    }
                }
            }
            while b > 0 {
                out -= 1;
                b -= 1;
                data[out] = f64::from_bits(scr_get(buf, b));
            }
            continue;
        }
        let (first, second);
        if left_len > right_len {
            first = lo + left_len / 2;
            let pivot = data[first].to_bits();
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() < pivot {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            second = a;
        } else {
            second = mid + right_len / 2;
            let pivot = data[second].to_bits();
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() <= pivot {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            first = a;
        }
        data[first..second].rotate_left(mid - first);
        let new_mid = first + (second - mid);
        if second > new_mid && hi > second {
            stack[sp] = (new_mid, second, hi);
            sp += 1;
        }
        if first > lo && new_mid > first {
            stack[sp] = (lo, first, new_mid);
            sp += 1;
        }
    }
}

/// Simulates the first merge steps: periodic take patterns (identical or
/// interleaved runs at any merge level) suit a branchy loop, irregular ones
/// a branchless loop.
#[inline(always)]
fn ms_verdict(f: &[usize; 4], steps: usize) -> bool {
    !f.iter().any(|&x| x * 8 <= steps || x * 8 >= steps * 7)
}

#[inline(never)]
fn ms_irregular(buf: &[u8], mut a: usize, al: usize, data: &[f64], mut b: usize, hi: usize) -> bool {
    let mut hist = 0u32;
    let mut f = [0usize; 4];
    let mut steps = 0;
    while steps < 2048 && a < al && b < hi {
        let right = data[b].to_bits() < scr_get(buf, a);
        let r = right as u32;
        f[0] += (r ^ (hist & 1)) as usize;
        f[1] += (r ^ ((hist >> 1) & 1)) as usize;
        f[2] += (r ^ ((hist >> 3) & 1)) as usize;
        f[3] += (r ^ ((hist >> 7) & 1)) as usize;
        hist = (hist << 1) | r;
        b += right as usize;
        a += (!right) as usize;
        steps += 1;
    }
    steps >= 64 && ms_verdict(&f, steps)
}

#[inline(never)]
fn ms_irregular_rev(buf: &[u8], mut b: usize, data: &[f64], lo: usize, mut a: usize) -> bool {
    let mut hist = 0u32;
    let mut f = [0usize; 4];
    let mut steps = 0;
    while steps < 2048 && a > lo && b > 0 {
        let left = data[a - 1].to_bits() > scr_get(buf, b - 1);
        let r = left as u32;
        f[0] += (r ^ (hist & 1)) as usize;
        f[1] += (r ^ ((hist >> 1) & 1)) as usize;
        f[2] += (r ^ ((hist >> 3) & 1)) as usize;
        f[3] += (r ^ ((hist >> 7) & 1)) as usize;
        hist = (hist << 1) | r;
        a -= left as usize;
        b -= (!left) as usize;
        steps += 1;
    }
    steps >= 64 && ms_verdict(&f, steps)
}

#[inline(always)]
fn rm_key(x: f64) -> u64 {
    let b = x.to_bits();
    if b >> 63 == 1 { !b } else { b | (1u64 << 63) }
}

#[inline(always)]
fn rm_unkey(k: u64) -> f64 {
    f64::from_bits(if k >> 63 == 1 { k & !(1u64 << 63) } else { !k })
}

trait RmBuf {
    fn cap(&self) -> usize;
    fn put(&mut self, i: usize, v: u64);
    fn get(&self, i: usize) -> u64;
}

impl RmBuf for [u64] {
    #[inline(always)]
    fn cap(&self) -> usize { self.len() }
    #[inline(always)]
    fn put(&mut self, i: usize, v: u64) { self[i] = v; }
    #[inline(always)]
    fn get(&self, i: usize) -> u64 { self[i] }
}

struct RmBytes<'s>(&'s mut [u8]);

impl RmBuf for RmBytes<'_> {
    #[inline(always)]
    fn cap(&self) -> usize { self.0.len() / 8 }
    #[inline(always)]
    fn put(&mut self, i: usize, v: u64) { self.0[i * 8..i * 8 + 8].copy_from_slice(&v.to_ne_bytes()); }
    #[inline(always)]
    fn get(&self, i: usize) -> u64 { u64::from_ne_bytes(self.0[i * 8..i * 8 + 8].try_into().unwrap()) }
}

/// Inputs made of at most 16 ascending runs (sorted_runs, sawtooth) are merged
/// directly over total-order keys; anything else bails within a short prefix.
#[inline(never)]
fn rm_runs(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    // Run-structured inputs have almost no descents: any sampled descent
    // rejects organ pipes, appended tails and random data without a scan.
    let step = n / 257;
    for s in 1..257 {
        let i = s * step;
        if rm_key(data[i + 1]) < rm_key(data[i]) {
            return false;
        }
    }
    let mut ends = [0usize; 18];
    let mut runs = 0usize;
    let mut prev = rm_key(data[0]);
    for i in 1..n {
        let k = rm_key(data[i]);
        if k < prev {
            runs += 1;
            if runs > 16 {
                return false;
            }
            ends[runs] = i;
        }
        prev = k;
    }
    if runs == 0 {
        return true;
    }
    runs += 1;
    ends[runs] = n;
    let small = scratch.len() / 8 < 16384;
    if small && (1..runs).all(|r| data[ends[r]].to_bits() == data[0].to_bits()) {
        // Repeated identical runs are cheaper for the dense paths below.
        return false;
    }
    for v in data.iter_mut() {
        *v = f64::from_bits(rm_key(*v));
    }
    if !small {
        let mut buf = RmBytes(scratch);
        rm_merge_all(data, &mut ends, runs, &mut buf);
    } else {
        let mut buf = [0u64; 16384];
        rm_merge_all(data, &mut ends, runs, &mut buf[..]);
    }
    for v in data.iter_mut() {
        *v = rm_unkey(v.to_bits());
    }
    true
}

fn rm_merge_all<B: RmBuf + ?Sized>(data: &mut [f64], ends: &mut [usize; 18], mut runs: usize, buf: &mut B) {
    while runs > 1 {
        let mut next = 0;
        let mut r = 0;
        let mut lo = 0;
        while r + 1 < runs {
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            rm_merge(&mut data[lo..hi], mid - lo, buf);
            next += 1;
            ends[next] = hi;
            lo = hi;
            r += 2;
        }
        if r < runs {
            next += 1;
            ends[next] = data.len();
        }
        runs = next;
    }
}

fn rm_merge<B: RmBuf + ?Sized>(data: &mut [f64], mid: usize, buf: &mut B) {
    let cap = buf.cap();
    let mut stack = [(0usize, 0usize, 0usize); 128];
    stack[0] = (0, mid, data.len());
    let mut sp = 1;
    while sp > 0 {
        sp -= 1;
        let (lo, mid, hi) = stack[sp];
        if lo == mid || mid == hi || data[mid - 1].to_bits() <= data[mid].to_bits() {
            continue;
        }
        let left_len = mid - lo;
        let right_len = hi - mid;
        if left_len <= right_len && left_len <= cap {
            for i in 0..left_len {
                buf.put(i, data[lo + i].to_bits());
            }
            let mut a = 0;
            let mut b = mid;
            let mut out = lo;
            if rm_irregular(buf, left_len, data, mid, hi) {
                while a < left_len && b < hi {
                    let x = buf.get(a);
                    let y = data[b].to_bits();
                    let right = y < x;
                    data[out] = f64::from_bits(if right { y } else { x });
                    b += right as usize;
                    a += (!right) as usize;
                    out += 1;
                }
            } else {
                while a < left_len && b < hi {
                    let x = buf.get(a);
                    let y = data[b].to_bits();
                    if y < x {
                        data[out] = f64::from_bits(y);
                        b += 1;
                    } else {
                        data[out] = f64::from_bits(x);
                        a += 1;
                    }
                    out += 1;
                }
            }
            while a < left_len {
                data[out] = f64::from_bits(buf.get(a));
                a += 1;
                out += 1;
            }
            continue;
        }
        if right_len <= cap {
            for i in 0..right_len {
                buf.put(i, data[mid + i].to_bits());
            }
            let mut a = mid;
            let mut b = right_len;
            let mut out = hi;
            if rm_irregular_rev(buf, right_len, data, lo, mid) {
                while a > lo && b > 0 {
                    out -= 1;
                    let x = data[a - 1].to_bits();
                    let y = buf.get(b - 1);
                    let left = x > y;
                    data[out] = f64::from_bits(if left { x } else { y });
                    a -= left as usize;
                    b -= (!left) as usize;
                }
            } else {
                while a > lo && b > 0 {
                    out -= 1;
                    let x = data[a - 1].to_bits();
                    let y = buf.get(b - 1);
                    if x > y {
                        a -= 1;
                        data[out] = f64::from_bits(x);
                    } else {
                        b -= 1;
                        data[out] = f64::from_bits(y);
                    }
                }
            }
            while b > 0 {
                out -= 1;
                b -= 1;
                data[out] = f64::from_bits(buf.get(b));
            }
            continue;
        }
        let (first, second);
        if left_len > right_len {
            first = lo + left_len / 2;
            let pivot = data[first].to_bits();
            let mut a = mid;
            let mut b = hi;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() < pivot { a = m + 1; } else { b = m; }
            }
            second = a;
        } else {
            second = mid + right_len / 2;
            let pivot = data[second].to_bits();
            let mut a = lo;
            let mut b = mid;
            while a < b {
                let m = a + (b - a) / 2;
                if data[m].to_bits() <= pivot { a = m + 1; } else { b = m; }
            }
            first = a;
        }
        data[first..second].rotate_left(mid - first);
        let new_mid = first + (second - mid);
        if second > new_mid && hi > second {
            stack[sp] = (new_mid, second, hi);
            sp += 1;
        }
        if first > lo && new_mid > first {
            stack[sp] = (lo, first, new_mid);
            sp += 1;
        }
    }
}

/// Simulates the first merge steps: periodic take patterns (identical or
/// interleaved runs at any merge level) suit a branchy loop, irregular ones
/// a branchless loop.
#[inline(always)]
fn rm_verdict(f: &[usize; 4], steps: usize) -> bool {
    steps >= 64 && !f.iter().any(|&x| x * 8 <= steps || x * 8 >= steps * 7)
}

fn rm_irregular<B: RmBuf + ?Sized>(buf: &B, al: usize, data: &[f64], mut b: usize, hi: usize) -> bool {
    let mut a = 0;
    let mut hist = 0u32;
    let mut f = [0usize; 4];
    let mut steps = 0;
    while steps < 2048 && a < al && b < hi {
        let right = data[b].to_bits() < buf.get(a);
        let r = right as u32;
        f[0] += (r ^ (hist & 1)) as usize;
        f[1] += (r ^ ((hist >> 1) & 1)) as usize;
        f[2] += (r ^ ((hist >> 3) & 1)) as usize;
        f[3] += (r ^ ((hist >> 7) & 1)) as usize;
        hist = (hist << 1) | r;
        b += right as usize;
        a += (!right) as usize;
        steps += 1;
    }
    rm_verdict(&f, steps)
}

fn rm_irregular_rev<B: RmBuf + ?Sized>(buf: &B, mut b: usize, data: &[f64], lo: usize, mut a: usize) -> bool {
    let mut hist = 0u32;
    let mut f = [0usize; 4];
    let mut steps = 0;
    while steps < 2048 && a > lo && b > 0 {
        let left = data[a - 1].to_bits() > buf.get(b - 1);
        let r = left as u32;
        f[0] += (r ^ (hist & 1)) as usize;
        f[1] += (r ^ ((hist >> 1) & 1)) as usize;
        f[2] += (r ^ ((hist >> 3) & 1)) as usize;
        f[3] += (r ^ ((hist >> 7) & 1)) as usize;
        hist = (hist << 1) | r;
        a -= left as usize;
        b -= (!left) as usize;
        steps += 1;
    }
    rm_verdict(&f, steps)
}

/// Keys forming a permutation of evenly spaced values map to distinct integer slots.
/// Gate: the smallest gap among the first 64 keys (all distinct) as the step, sampled
/// keys at integer multiples of it spanning most of the slots. One pass then takes the
/// exact min/max and notes strict order (already sorted: done; strictly descending:
/// reverse); the span must be n - 1 steps. Finally cycle each key into its slot,
/// stopping on a duplicate (data stays a permutation of the input for the fallback).
/// Every position ends holding the key of its own slot and the slot map is monotone,
/// so a completed placement is sorted.
#[inline(never)]
fn arith_place_scale(data: &mut [f64]) -> bool {
    const M: f64 = 4503599627370496.0;
    const M15: f64 = 6755399441055744.0;
    let n = data.len();
    if n < 4096 || n > u32::MAX as usize {
        return false;
    }
    let mut c = f64::INFINITY;
    for w in data[..64].windows(2) {
        let d = w[1] - w[0];
        if !(d != 0.0) {
            return false;
        }
        if d > 0.0 && d < c {
            c = d;
        }
        if d < 0.0 && -d < c {
            c = -d;
        }
    }
    if !(c < f64::INFINITY) {
        return false;
    }
    let inv = 1.0 / c;
    let b0 = data[0];
    let step = n / 16;
    let mut lo = 0.0f64;
    let mut hi = 0.0f64;
    let mut i = 1;
    while i < 16 {
        let t = (data[i * step] - b0) * inv;
        let d = t - ((t + M) - M);
        if !(d < 1e-3 && d > -1e-3) {
            return false;
        }
        if t < lo { lo = t; }
        if t > hi { hi = t; }
        i += 1;
    }
    if !(hi - lo > (n - n / 4) as f64) {
        return false;
    }
    if data.windows(2).all(|p| p[0] < p[1]) {
        return true;
    }
    if data.windows(2).all(|p| p[0] > p[1]) {
        data.reverse();
        return true;
    }
    let mut mn0 = data[0];
    let mut mx0 = mn0;
    let mut mn1 = mn0;
    let mut mx1 = mn0;
    let mut it = data.chunks_exact(2);
    for p in &mut it {
        let a = p[0];
        let b = p[1];
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
        if b < mn1 { mn1 = b; }
        if b > mx1 { mx1 = b; }
    }
    for &a in it.remainder() {
        if a < mn0 { mn0 = a; }
        if a > mx0 { mx0 = a; }
    }
    let mn = if mn1 < mn0 { mn1 } else { mn0 };
    let mx = if mx1 > mx0 { mx1 } else { mx0 };
    if !(mx > mn) {
        return false;
    }
    let r = (mx - mn) * inv;
    if !(r > (n - 1) as f64 - 0.5 && r < (n - 1) as f64 + 0.5) {
        return false;
    }
    let off = M15 - mn * inv;
    let base = M15.to_bits();
    let lim = n as u64;
    for i in 0..n {
        loop {
            let x = data[i];
            let k = (x * inv + off).to_bits().wrapping_sub(base);
            if k as usize == i {
                break;
            }
            if k >= lim {
                return false;
            }
            let y = data[k as usize];
            if (y * inv + off).to_bits().wrapping_sub(base) == k {
                return false;
            }
            data[i] = y;
            data[k as usize] = x;
        }
    }
    true
}

/// Ascending runs that all repeat the first run (the last may be a prefix of it):
/// the merge writes each first-run key once per run that contains it. Verified
/// bitwise, then expanded in place from the back (output start of key p is at least
/// p, so unread keys are never overwritten).
#[inline(never)]
fn repeated_runs_f(data: &mut [f64], bounds: &[usize]) -> bool {
    let runs = bounds.len() - 1;
    let n = data.len();
    let len = bounds[1];
    if runs < 2 || len == 0 {
        return false;
    }
    for r in 1..runs {
        if bounds[r] != r * len {
            return false;
        }
    }
    let last = n - bounds[runs - 1];
    if last > len {
        return false;
    }
    let (head, rest) = data.split_at(len);
    for c in rest.chunks(len) {
        if c.iter().zip(head.iter()).any(|(a, b)| a.to_bits() != b.to_bits()) {
            return false;
        }
    }
    // Keys p < last appear `runs` times, the rest `runs - 1` times.
    let full = runs;
    let mut p = len;
    while p > 0 {
        p -= 1;
        let v = data[p];
        let (start, cnt) = if p < last {
            (p * full, full)
        } else {
            (last * full + (p - last) * (full - 1), full - 1)
        };
        for o in data[start..start + cnt].iter_mut() {
            *o = v;
        }
    }
    true
}

/// Inputs made of r <= 16 copies of one ascending run (the last may be cut short):
/// probe the r candidate periods ceil(n / r) at their boundary (descent onto a copy
/// of the first key), check the first run ascends, then `repeated_runs_f` verifies
/// every copy and expands in place.
#[inline(never)]
fn repeated_scan_f(data: &mut [f64]) -> bool {
    let n = data.len();
    if n < 4096 {
        return false;
    }
    let first = data[0].to_bits();
    let mut len = 0;
    // Shortest candidate period first: a multiple of the true period also lands
    // on a copy of the first key but its first "run" does not ascend.
    for r in (2..=16).rev() {
        let l = (n + r - 1) / r;
        if data[l].to_bits() == first && data[l].total_cmp(&data[l - 1]).is_lt() {
            len = l;
            break;
        }
    }
    if len == 0 || data[..len].windows(2).any(|p| p[1].total_cmp(&p[0]).is_lt()) {
        return false;
    }
    let mut bounds = [0usize; 18];
    let mut runs = 0;
    let mut s = 0;
    while s < n {
        bounds[runs] = s;
        runs += 1;
        s = (s + len).min(n);
    }
    bounds[runs] = n;
    repeated_runs_f(data, &bounds[..runs + 1])
}

/// Inputs with at most FEW_MAX distinct bit patterns are counted in a stack
/// hash table, the distinct keys are ordered by `total_cmp`, and the slice is
/// rewritten from the counts. Equal keys are bitwise identical, so the result
/// is exactly the sorted input. Returns false (input untouched) as soon as
/// the table would exceed its load limit.
#[inline(never)]
fn few_unique_f(data: &mut [f64]) -> u8 {
    const BITS: u32 = 14;
    const CAP: usize = 1 << BITS;
    const FEW_MAX: usize = CAP * 3 / 4;
    const FEW_DEFER: usize = 0;
    let n = data.len();
    if n < (1 << 20) {
        return 0;
    }
    if !few_prefix_f(&data[..2048]) {
        return 0;
    }
    let mut keys = [0u64; CAP];
    let mut counts = [0u32; CAP];
    let mut distinct = 0usize;
    let warm = 1 << 16;
    for &x in data[..warm].iter() {
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = counts[h];
            if c == 0 {
                if distinct == FEW_MAX {
                    return 0;
                }
                distinct += 1;
                keys[h] = b;
                counts[h] = 1;
                break;
            }
            if keys[h] == b {
                if c == u32::MAX {
                    return 0;
                }
                counts[h] = c + 1;
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    if distinct <= FEW_DEFER {
        return 0;
    }
    for &x in data[warm..].iter() {
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = counts[h];
            if c == 0 {
                if distinct == FEW_MAX {
                    return 2;
                }
                distinct += 1;
                keys[h] = b;
                counts[h] = 1;
                break;
            }
            if keys[h] == b {
                if c == u32::MAX {
                    return 0;
                }
                counts[h] = c + 1;
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    finish_few_f(data, &mut keys, &mut counts);
    1
}

/// Orders the distinct keys (unused slots have count 0 and are dropped) and
/// rewrites `data` from the counts.
fn finish_few_f(data: &mut [f64], keys: &mut [u64], counts: &mut [u32]) {
    let cap = keys.len();
    // Compact occupied slots to the front.
    let mut m = 0;
    for i in 0..cap {
        if counts[i] != 0 {
            keys[m] = keys[i];
            counts[m] = counts[i];
            m += 1;
        }
    }
    // Heapsort the m distinct keys (with their counts) by total order.
    #[inline(always)]
    fn ord(b: u64) -> u64 {
        // Monotone map of total_cmp order onto unsigned order.
        if b >> 63 == 1 { !b } else { b | (1 << 63) }
    }
    for i in 0..m {
        keys[i] = ord(keys[i]);
    }
    let (k, c) = (&mut keys[..m], &mut counts[..m]);
    let sift = |k: &mut [u64], c: &mut [u32], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && k[child] < k[child + 1] {
            child += 1;
        }
        if k[root] >= k[child] {
            break;
        }
        k.swap(root, child);
        c.swap(root, child);
        root = child;
    };
    for i in (0..m / 2).rev() {
        sift(k, c, i, m);
    }
    for end in (1..m).rev() {
        k.swap(0, end);
        c.swap(0, end);
        sift(k, c, 0, end);
    }
    let mut pos = 0;
    for i in 0..m {
        let o = k[i];
        let b = if o >> 63 == 1 { o & !(1 << 63) } else { !o };
        let v = f64::from_bits(b);
        let cnt = c[i] as usize;
        for slot in &mut data[pos..pos + cnt] {
            *slot = v;
        }
        pos += cnt;
    }
}

/// Cheap pre-check: a sample with almost no repeated keys cannot come from an
/// input with at most a few thousand distinct values.
#[inline(never)]
fn few_prefix_f(sample: &[f64]) -> bool {
    const PB: u32 = 12;
    const PC: usize = 1 << PB;
    let mut keys = [0u64; PC];
    let mut used = [false; PC];
    let mut distinct = 0usize;
    for &x in sample {
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - PB)) as usize;
        loop {
            if !used[h] {
                used[h] = true;
                keys[h] = b;
                distinct += 1;
                break;
            }
            if keys[h] == b {
                break;
            }
            h = (h + 1) & (PC - 1);
        }
    }
    distinct * 40 <= sample.len() * 39
}

#[inline(always)]
fn fs_get(t: &[u8], i: usize, w: usize) -> u64 {
    let o = i * 16 + w * 8;
    u64::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3], t[o + 4], t[o + 5], t[o + 6], t[o + 7]])
}

#[inline(always)]
fn fs_set(t: &mut [u8], i: usize, w: usize, v: u64) {
    let o = i * 16 + w * 8;
    t[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// Few distinct keys, with the hash table (16-byte key/count entries) in
/// scratch. Bails with the input untouched once the table is 3/4 full.
#[inline(never)]
fn few_unique_fz(data: &mut [f64], scratch: &mut [u8]) -> bool {
    const BITS: u32 = 21;
    const CAP: usize = 1 << BITS;
    const FEW_MAX: usize = CAP * 3 / 4;
    let n = data.len();
    if n < (1 << 26) || scratch.len() < CAP * 16 {
        return false;
    }
    if !few_prefix_f(&data[..2048]) {
        return false;
    }
    let t = &mut scratch[..CAP * 16];
    for b in t.iter_mut() {
        *b = 0;
    }
    let mut distinct = 0usize;
    for (i, &x) in data.iter().enumerate() {
        if i == 1 << 16 && distinct <= 32 {
            return false;
        }
        let b = x.to_bits();
        let mut h = (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS)) as usize;
        loop {
            let c = fs_get(t, h, 1);
            if c == 0 {
                if distinct == FEW_MAX {
                    return false;
                }
                distinct += 1;
                fs_set(t, h, 0, b);
                fs_set(t, h, 1, 1);
                break;
            }
            if fs_get(t, h, 0) == b {
                fs_set(t, h, 1, c + 1);
                break;
            }
            h = (h + 1) & (CAP - 1);
        }
    }
    let mut m = 0;
    for i in 0..CAP {
        let c = fs_get(t, i, 1);
        if c != 0 {
            let b = fs_get(t, i, 0);
            let o = if b >> 63 == 1 { !b } else { b | (1 << 63) };
            fs_set(t, m, 0, o);
            fs_set(t, m, 1, c);
            m += 1;
        }
    }
    let swap = |t: &mut [u8], a: usize, b: usize| {
        let (ka, ca) = (fs_get(t, a, 0), fs_get(t, a, 1));
        let (kb, cb) = (fs_get(t, b, 0), fs_get(t, b, 1));
        fs_set(t, a, 0, kb);
        fs_set(t, a, 1, cb);
        fs_set(t, b, 0, ka);
        fs_set(t, b, 1, ca);
    };
    let sift = |t: &mut [u8], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end {
            break;
        }
        if child + 1 < end && fs_get(t, child, 0) < fs_get(t, child + 1, 0) {
            child += 1;
        }
        if fs_get(t, root, 0) >= fs_get(t, child, 0) {
            break;
        }
        swap(t, root, child);
        root = child;
    };
    for i in (0..m / 2).rev() {
        sift(t, i, m);
    }
    for end in (1..m).rev() {
        swap(t, 0, end);
        sift(t, 0, end);
    }
    let mut pos = 0;
    for i in 0..m {
        let o = fs_get(t, i, 0);
        let b = if o >> 63 == 1 { o & !(1 << 63) } else { !o };
        let v = f64::from_bits(b);
        let cnt = fs_get(t, i, 1) as usize;
        for slot in &mut data[pos..pos + cnt] {
            *slot = v;
        }
        pos += cnt;
    }
    true
}

#[inline(always)]
fn fq_median3(v: &[f64], a: usize, b: usize, c: usize) -> usize {
    let x = v[a].to_bits() < v[b].to_bits();
    let y = v[a].to_bits() < v[c].to_bits();
    if x == y {
        let z = v[b].to_bits() < v[c].to_bits();
        if z ^ x { c } else { b }
    } else {
        a
    }
}

fn fq_median3_rec(v: &[f64], mut a: usize, mut b: usize, mut c: usize, n: usize) -> usize {
    if n * 8 >= 64 {
        let n8 = n / 8;
        a = fq_median3_rec(v, a, a + n8 * 4, a + n8 * 7, n8);
        b = fq_median3_rec(v, b, b + n8 * 4, b + n8 * 7, n8);
        c = fq_median3_rec(v, c, c + n8 * 4, c + n8 * 7, n8);
    }
    fq_median3(v, a, b, c)
}

#[inline(always)]
fn fq_choose_pivot(v: &[f64]) -> usize {
    let len = v.len();
    let l8 = len / 8;
    if len < 64 {
        fq_median3(v, 0, l8 * 4, l8 * 7)
    } else {
        fq_median3_rec(v, 0, l8 * 4, l8 * 7, l8)
    }
}

/// Branchless Lomuto: moves elements with `pred` to the front, returns their count.
#[inline(always)]
fn fq_partition_lt(v: &mut [f64], pivot: u64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let less = x.to_bits() < pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += less as usize;
    }
    lt
}

#[inline(always)]
fn fq_partition_le(v: &mut [f64], pivot: u64) -> usize {
    let mut lt = 0usize;
    for i in 0..v.len() {
        let x = v[i];
        let le = x.to_bits() <= pivot;
        v[i] = v[lt];
        v[lt] = x;
        lt += le as usize;
    }
    lt
}

#[inline(always)]
fn fq_insertion(v: &mut [f64]) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && x.to_bits() < v[j - 1].to_bits() {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

fn fq_heapsort(v: &mut [f64]) {
    let n = v.len();
    let sift = |v: &mut [f64], mut root: usize, end: usize| loop {
        let mut child = 2 * root + 1;
        if child >= end { break; }
        if child + 1 < end && v[child].to_bits() < v[child + 1].to_bits() { child += 1; }
        if v[root].to_bits() >= v[child].to_bits() { break; }
        v.swap(root, child);
        root = child;
    };
    for i in (0..n / 2).rev() { sift(v, i, n); }
    for end in (1..n).rev() { v.swap(0, end); sift(v, 0, end); }
}

fn fq(mut v: &mut [f64], mut ancestor: Option<u64>, mut limit: u32) {
    loop {
        let n = v.len();
        if n <= 20 {
            fq_insertion(v);
            return;
        }
        if limit == 0 {
            fq_heapsort(v);
            return;
        }
        limit -= 1;
        let pidx = fq_choose_pivot(v);
        let pivot = v[pidx].to_bits();
        v.swap(0, pidx);
        if let Some(a) = ancestor {
            if !(a < pivot) {
                let le = fq_partition_le(&mut v[1..], pivot);
                let rest = core::mem::take(&mut v);
                v = &mut rest[le + 1..];
                ancestor = None;
                continue;
            }
        }
        let mid = fq_partition_lt(&mut v[1..], pivot);
        v.swap(0, mid);
        let rest = core::mem::take(&mut v);
        let (left, right) = rest.split_at_mut(mid);
        fq(left, ancestor, limit);
        ancestor = Some(pivot);
        v = &mut right[1..];
    }
}

fn quicksort_keys(v: &mut [f64]) {
    let limit = 2 * (usize::BITS - v.len().leading_zeros());
    fq(v, None, limit);
}

/// Sample 512 encoded keys; true if any value repeats (duplicate-heavy inputs go to quicksort).
#[inline(never)]
fn sample_has_dups_keys(data: &[f64]) -> bool {
    let n = data.len();
    let mut s = [0u64; 512];
    let step = n / 512;
    for k in 0..512 {
        s[k] = data[k * step + (k * 7919) % step.max(1)].to_bits();
    }
    for i in 1..512 {
        let x = s[i];
        let mut j = i;
        while j > 0 && x < s[j - 1] {
            s[j] = s[j - 1];
            j -= 1;
        }
        s[j] = x;
    }
    let mut d = 0;
    for k in 1..512 {
        d += (s[k] == s[k - 1]) as usize;
    }
    d >= 2
}

/// Reversed inputs are reversed in one checked pass; everything else takes the
/// unchanged specialist.
#[inline(never)]
fn sort_float_1g_100m_core(data: &mut [f64], scratch: &mut [u8]) {
    if reverse_if_descending_f(data) {
        return;
    }
    sort_float_1g_100m_rbody(data, scratch);
}

/// Non-ascending inputs are reversed in a single pass that checks order while
/// it swaps from both ends; the first out-of-order pair undoes the swaps made
/// so far and returns false with the input unchanged.
#[inline(never)]
fn reverse_if_descending_f(data: &mut [f64]) -> bool {
    let n = data.len();
    let lt = |x: f64, y: f64| x.total_cmp(&y) == core::cmp::Ordering::Less;
    if n < (1 << 23) || lt(data[0], data[1]) || lt(data[n - 2], data[n - 1]) || lt(data[0], data[n - 1]) {
        return false;
    }
    let (mut i, mut j) = (0usize, n - 1);
    while i < j {
        let (a, a1, b0, b) = (data[i], data[i + 1], data[j - 1], data[j]);
        if lt(a, a1) || lt(b0, b) {
            let (mut p, mut q) = (0usize, n - 1);
            while p < i {
                data.swap(p, q);
                p += 1;
                q -= 1;
            }
            return false;
        }
        data[i] = b;
        data[j] = a;
        i += 1;
        j -= 1;
    }
    true
}


#[inline(never)]
fn sort_float_1g_100m_w5_wrap(data: &mut [f64], scratch: &mut [u8]) {
    if neon_adaptive_runs_f(data, scratch) {
        return;
    }
    if data.len() >= 1 << 16 && seg_sort_f(data, scratch) {
        return;
    }
    sort_float_1g_100m_core(data, scratch);
}

fn nf_key(x: f64) -> u64 {
    let b = x.to_bits();
    b ^ ((((b as i64) >> 63) as u64) | (1u64 << 63))
}

#[inline(never)]
fn neon_adaptive_runs_f(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    if n < 256 {
        return false;
    }
    let mut ends = [0usize; 65];
    let mut runs = 0usize;
    let mut lo = 0usize;
    let mut first_asc_end = 0usize;
    while lo < n && runs < 64 {
        let mut hi = lo + 1;
        if hi < n {
            if nf_key(data[hi]) < nf_key(data[hi - 1]) {
                hi += 1;
                while hi < n && nf_key(data[hi]) <= nf_key(data[hi - 1]) {
                    hi += 1;
                }
                data[lo..hi].reverse();
            } else {
                hi += 1;
                while hi < n && nf_key(data[hi]) >= nf_key(data[hi - 1]) {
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
            return false;
        }
    }
    if lo == n {
        if runs <= 1 {
            return true;
        }
        neon_merge_runs_f(data, &mut ends, runs);
        return true;
    }
    if first_asc_end >= (n * 3) / 5 && first_asc_end < n {
        sort_float_1g_100m_core(&mut data[first_asc_end..], scratch);
        neon_merge_two_f(data, first_asc_end);
        return true;
    }
    false
}

#[inline(never)]
fn neon_merge_runs_f(data: &mut [f64], ends: &mut [usize; 65], mut runs: usize) {
    while runs > 1 {
        let mut out = 0usize;
        let mut i = 0usize;
        while i + 1 < runs {
            let lo = ends[i];
            let mid = ends[i + 1];
            let hi = ends[i + 2];
            neon_merge_two_f(&mut data[lo..hi], mid - lo);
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
fn neon_merge_two_f(data: &mut [f64], mid: usize) {
    const BUF_CAP: usize = 8192;
    let n = data.len();
    if mid == 0 || mid == n || nf_key(data[mid - 1]) <= nf_key(data[mid]) {
        return;
    }
    let fr = nf_key(data[mid]);
    let lo = data[..mid].partition_point(|&x| nf_key(x) <= fr);
    let ll = nf_key(data[mid - 1]);
    let hi = mid + data[mid..].partition_point(|&x| nf_key(x) < ll);
    let slice = &mut data[lo..hi];
    let m = mid - lo;
    let slen = slice.len();
    let rlen = slen - m;
    if m == 0 || rlen == 0 {
        return;
    }
    if m <= BUF_CAP {
        let mut buf = [0.0f64; BUF_CAP];
        buf[..m].copy_from_slice(&slice[..m]);
        let mut l = 0usize;
        let mut r = m;
        let mut dst = 0usize;
        while l < m && r < slen {
            if nf_key(buf[l]) <= nf_key(slice[r]) {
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
        let mut buf = [0.0f64; BUF_CAP];
        buf[..rlen].copy_from_slice(&slice[m..slen]);
        let mut l = m;
        let mut r = rlen;
        let mut dst = slen;
        while l > 0 && r > 0 {
            dst -= 1;
            if nf_key(slice[l - 1]) > nf_key(buf[r - 1]) {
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
        if l_len == 0 || r_len == 0 || nf_key(slice[b - 1]) <= nf_key(slice[b]) {
            continue;
        }
        if l_len <= BUF_CAP || r_len <= BUF_CAP {
            neon_merge_two_f(&mut slice[a..c], l_len);
            continue;
        }
        if l_len >= r_len {
            let lm = a + l_len / 2;
            let pk = nf_key(slice[lm]);
            let rm = b + slice[b..c].partition_point(|&x| nf_key(x) < pk);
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
            let pk = nf_key(slice[rm]);
            let lm = a + slice[a..b].partition_point(|&x| nf_key(x) <= pk);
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

pub fn sort_float_1g_100m(data: &mut [f64], scratch: &mut [u8]) {
    if brp_try_f(data, scratch, sort_float_1g_100m_w5_wrap) { return; }
    if nfu_try(data, scratch, sort_float_1g_100m_w5_wrap) { return; }
    sort_float_1g_100m_w5_wrap(data, scratch);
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
    let mut fresh = 0;
    for x in data[n - 16..].iter() {
        let k = nfu_enc(x.to_bits());
        let mut s = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
        while cnt[s] != 0 && keys[s] != k {
            s = (s + 1) & 127;
        }
        fresh += (cnt[s] == 0) as usize;
    }
    if fresh < 8 {
        return false;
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
    if p == n || p < n - n / 8 {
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
    body(&mut data[p..], scratch);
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


/// Inputs built from long sorted or reversed stretches with disordered gaps
/// between them: probe every `minrun / 2` elements for a monotone run, extend
/// the long ones both ways, sort only the gaps, then merge the pieces.
#[inline(never)]
fn seg_sort_f(data: &mut [f64], scratch: &mut [u8]) -> bool {
    let n = data.len();
    let minrun = if n / 256 > 4096 { n / 256 } else { 4096 };
    let half = minrun / 2;
    let mut runs = [(0usize, 0usize); 31];
    let mut nr = 0usize;
    let mut covered = 0usize;
    let mut floor = 0usize;
    let mut i = 0usize;
    while i + 1 < n {
        let mut j = i + 1;
        let desc = nf_key(data[j]) < nf_key(data[i]);
        if desc {
            while j < n && nf_key(data[j]) <= nf_key(data[j - 1]) {
                j += 1;
            }
        } else {
            while j < n && nf_key(data[j]) >= nf_key(data[j - 1]) {
                j += 1;
            }
        }
        if j - i >= half {
            let mut k = i;
            if desc {
                while k > floor && nf_key(data[k - 1]) >= nf_key(data[k]) {
                    k -= 1;
                }
            } else {
                while k > floor && nf_key(data[k - 1]) <= nf_key(data[k]) {
                    k -= 1;
                }
            }
            if j - k >= minrun {
                if nr == runs.len() {
                    return false;
                }
                runs[nr] = (k, j);
                nr += 1;
                covered += j - k;
                floor = j;
            }
            i = j;
        } else {
            i += half;
        }
    }
    if nr == 0 || covered < n / 4 {
        return false;
    }
    let mut ends = [0usize; 65];
    let mut pieces = 0usize;
    let mut prev = 0usize;
    for r in 0..nr {
        let (k, j) = runs[r];
        if nf_key(data[j - 1]) < nf_key(data[k]) {
            data[k..j].reverse();
        }
        if k > prev {
            sort_float_1g_100m_core(&mut data[prev..k], scratch);
            pieces += 1;
            ends[pieces] = k;
        }
        pieces += 1;
        ends[pieces] = j;
        prev = j;
    }
    if prev < n {
        sort_float_1g_100m_core(&mut data[prev..], scratch);
        pieces += 1;
        ends[pieces] = n;
    }
    neon_merge_runs_f(data, &mut ends, pieces);
    true
}

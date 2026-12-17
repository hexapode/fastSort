//! Isolated specialist for `(str, input=10k, mem_budget=1k)`.
//! O(1)-gated adaptive natural-run merger + cold block-repeat expansion +
//! LCP-shifted 8-byte prefix-key 3-way quicksort in L1 stack storage.

#[inline(always)]
fn load_prefix_u56(s: &str, depth: usize) -> u64 {
    let b = s.as_bytes();
    if depth >= b.len() {
        return 0;
    }
    let rem = &b[depth..];
    if rem.len() >= 7 {
        u64::from_be_bytes([
            rem[0], rem[1], rem[2], rem[3], rem[4], rem[5], rem[6], 0,
        ])
    } else {
        let mut buf = [0u8; 8];
        buf[..rem.len()].copy_from_slice(rem);
        u64::from_be_bytes(buf)
    }
}

#[inline(always)]
fn lcp_two(a: &[u8], b: &[u8], mut d: usize) -> usize {
    let lim = a.len().min(b.len());
    while d + 8 <= lim {
        let wa = u64::from_ne_bytes([
            a[d], a[d + 1], a[d + 2], a[d + 3], a[d + 4], a[d + 5], a[d + 6], a[d + 7],
        ]);
        let wb = u64::from_ne_bytes([
            b[d], b[d + 1], b[d + 2], b[d + 3], b[d + 4], b[d + 5], b[d + 6], b[d + 7],
        ]);
        if wa != wb {
            break;
        }
        d += 8;
    }
    while d < lim && a[d] == b[d] {
        d += 1;
    }
    d
}

#[inline(always)]
fn cmp_str_from(a: &str, b: &str, depth: usize) -> core::cmp::Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let aslice = if depth < ab.len() { &ab[depth..] } else { &[] };
    let bslice = if depth < bb.len() { &bb[depth..] } else { &[] };
    aslice.cmp(bslice)
}

#[inline(always)]
fn insertion_str(data: &mut [&str], depth: usize) {
    for i in 1..data.len() {
        let x = data[i];
        let mut j = i;
        while j > 0 && cmp_str_from(data[j - 1], x, depth) == core::cmp::Ordering::Greater {
            data[j] = data[j - 1];
            j -= 1;
        }
        data[j] = x;
    }
}

#[inline(always)]
fn sort_u64_ins(keys: &mut [u64]) {
    for i in 1..keys.len() {
        let x = keys[i];
        let mut j = i;
        while j > 0 && keys[j - 1] > x {
            keys[j] = keys[j - 1];
            j -= 1;
        }
        keys[j] = x;
    }
}

#[inline(never)]
fn sort_u64_fast(keys: &mut [u64]) {
    let mut stack = [(0usize, 0usize); 32];
    let mut sp = 1usize;
    stack[0] = (0, keys.len());
    while sp > 0 {
        sp -= 1;
        let (lo, hi) = stack[sp];
        let len = hi - lo;
        if len <= 24 {
            sort_u64_ins(&mut keys[lo..hi]);
            continue;
        }
        let s = &mut keys[lo..hi];
        let m = len >> 1;
        let last = len - 1;
        if s[m] < s[0] { s.swap(0, m); }
        if s[last] < s[m] {
            s.swap(m, last);
            if s[m] < s[0] { s.swap(0, m); }
        }
        let pivot = s[m];
        let pfx = pivot & !0xFFu64;
        if (s[0] & !0xFFu64) == pfx || (s[last] & !0xFFu64) == pfx {
            // Duplicate 7-byte prefix detected: 3-way DNF on top 56 bits!
            let mut lt = 0usize;
            let mut i = 0usize;
            let mut gt = len;
            while i < gt {
                let kp = s[i] & !0xFFu64;
                if kp < pfx {
                    s.swap(lt, i);
                    lt += 1;
                    i += 1;
                } else if kp > pfx {
                    gt -= 1;
                    s.swap(i, gt);
                } else {
                    i += 1;
                }
            }
            let left_len = lt;
            let right_len = len - gt;
            if left_len > right_len {
                if left_len > 1 { stack[sp] = (lo, lo + lt); sp += 1; }
                if right_len > 1 { stack[sp] = (lo + gt, hi); sp += 1; }
            } else {
                if right_len > 1 { stack[sp] = (lo + gt, hi); sp += 1; }
                if left_len > 1 { stack[sp] = (lo, lo + lt); sp += 1; }
            }
        } else {
            // Move pivot to s[0]; branchless Lomuto over s[1..len] eliminates branch mispredicts!
            s.swap(0, m);
            let mut left = 1usize;
            let mut i = 1usize;
            while i < len {
                let x = s[i];
                let less = x < pivot;
                s[i] = s[left];
                s[left] = x;
                left += less as usize;
                i += 1;
            }
            let ppos = left - 1;
            s.swap(0, ppos);
            let left_len = ppos;
            let right_len = len - left;
            if left_len > right_len {
                if left_len > 1 { stack[sp] = (lo, lo + ppos); sp += 1; }
                if right_len > 1 { stack[sp] = (lo + left, hi); sp += 1; }
            } else {
                if right_len > 1 { stack[sp] = (lo + left, hi); sp += 1; }
                if left_len > 1 { stack[sp] = (lo, lo + ppos); sp += 1; }
            }
        }
    }
}

#[inline(never)]
fn resolve_ties(keys: &mut [u64], orig: &[&str], depth: usize) {
    let n = keys.len();
    let mut i = 0usize;
    while i + 1 < n {
        let pfx = keys[i] & !0xFFu64;
        if (keys[i + 1] & !0xFFu64) != pfx {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        while j < n && (keys[j] & !0xFFu64) == pfx {
            j += 1;
        }
        let run = &mut keys[i..j];
        let first = orig[(run[0] & 0xFF) as usize];
        let mut all_eq = true;
        for &k in &run[1..] {
            if orig[(k & 0xFF) as usize] != first {
                all_eq = false;
                break;
            }
        }
        if !all_eq {
            let cmp_d = if (pfx & 0xFF00) == 0 { depth } else { depth + 7 };
            if run.len() <= 16 {
                for a in 1..run.len() {
                    let x = run[a];
                    let xs = orig[(x & 0xFF) as usize];
                    let mut b = a;
                    while b > 0 && cmp_str_from(orig[(run[b - 1] & 0xFF) as usize], xs, cmp_d) == core::cmp::Ordering::Greater {
                        run[b] = run[b - 1];
                        b -= 1;
                    }
                    run[b] = x;
                }
            } else {
                let next_d = depth + 7;
                for k in run.iter_mut() {
                    let idx = *k & 0xFF;
                    *k = load_prefix_u56(orig[idx as usize], next_d) | idx;
                }
                sort_u64_fast(run);
                resolve_ties(run, orig, next_d);
            }
        }
        i = j;
    }
}

#[cold]
#[inline(never)]
fn merge_two_buf<'a>(data: &mut [&'a str], mid: usize, buf: &mut [&'a str]) {
    let n = data.len();
    if mid == 0 || mid >= n || data[mid - 1] <= data[mid] {
        return;
    }
    let right_len = n - mid;
    if mid <= right_len {
        buf[..mid].copy_from_slice(&data[..mid]);
        let mut i = 0;
        let mut j = mid;
        let mut k = 0;
        while i + 8 <= mid && j + 8 <= n {
            let bv = buf[i];
            let dv = data[j];
            if buf[i + 7] <= dv {
                data[k..k + 8].copy_from_slice(&buf[i..i + 8]);
                i += 8;
                k += 8;
            } else if data[j + 7] < bv {
                data.copy_within(j..j + 8, k);
                j += 8;
                k += 8;
            } else if buf[i + 3] <= dv {
                data[k..k + 4].copy_from_slice(&buf[i..i + 4]);
                i += 4;
                k += 4;
            } else if data[j + 3] < bv {
                data.copy_within(j..j + 4, k);
                j += 4;
                k += 4;
            } else if bv <= dv {
                data[k] = bv;
                i += 1;
                k += 1;
            } else {
                data[k] = dv;
                j += 1;
                k += 1;
            }
        }
        while i < mid && j < n {
            if buf[i] <= data[j] {
                data[k] = buf[i];
                i += 1;
            } else {
                data[k] = data[j];
                j += 1;
            }
            k += 1;
        }
        if i < mid {
            data[k..k + (mid - i)].copy_from_slice(&buf[i..mid]);
        }
    } else {
        buf[..right_len].copy_from_slice(&data[mid..n]);
        let mut i = mid;
        let mut j = right_len;
        let mut k = n;
        while i >= 8 && j >= 8 {
            let dv = data[i - 1];
            let bv = buf[j - 1];
            if data[i - 8] > bv {
                data.copy_within(i - 8..i, k - 8);
                i -= 8;
                k -= 8;
            } else if buf[j - 8] >= dv {
                data[k - 8..k].copy_from_slice(&buf[j - 8..j]);
                j -= 8;
                k -= 8;
            } else if data[i - 4] > bv {
                data.copy_within(i - 4..i, k - 4);
                i -= 4;
                k -= 4;
            } else if buf[j - 4] >= dv {
                data[k - 4..k].copy_from_slice(&buf[j - 4..j]);
                j -= 4;
                k -= 4;
            } else if dv > bv {
                i -= 1;
                k -= 1;
                data[k] = dv;
            } else {
                j -= 1;
                k -= 1;
                data[k] = bv;
            }
        }
        while i > 0 && j > 0 {
            k -= 1;
            if data[i - 1] > buf[j - 1] {
                i -= 1;
                data[k] = data[i];
            } else {
                j -= 1;
                data[k] = buf[j];
            }
        }
        if j > 0 {
            data[..j].copy_from_slice(&buf[..j]);
        }
    }
}

#[cold]
#[inline(never)]
fn adaptive_runs_small<'a>(data: &mut [&'a str], first: usize) -> bool {
    let n = data.len();
    let mut ends = [0usize; 33];
    ends[0] = 0;
    let mut runs = 0usize;
    let mut i = 0usize;
    if first != 0 {
        runs = 1;
        ends[1] = first;
        i = first;
    }

    while i < n {
        if runs == 16 {
            return false;
        }
        let start = i;
        if i + 1 < n && data[i] > data[i + 1] {
            i += 2;
            while i < n && data[i - 1] >= data[i] {
                i += 1;
            }
            data[start..i].reverse();
        } else {
            i += 1;
            while i < n && data[i - 1] <= data[i] {
                i += 1;
            }
        }
        runs += 1;
        ends[runs] = i;
        // Early bailout if average run length is tiny
        if runs == 4 && i < n / 4 {
            return false;
        }
        if runs == 8 && i < n / 2 {
            return false;
        }
    }

    if runs <= 1 {
        return true;
    }

    let mut buf = [""; 256];
    let mut cur_runs = runs;
    while cur_runs > 1 {
        let mut out = 0usize;
        let mut r = 0usize;
        while r + 1 < cur_runs {
            let lo = ends[r];
            let mid = ends[r + 1];
            let hi = ends[r + 2];
            merge_two_buf(&mut data[lo..hi], mid - lo, &mut buf);
            out += 1;
            ends[out] = hi;
            r += 2;
        }
        if r < cur_runs {
            out += 1;
            ends[out] = ends[cur_runs];
        }
        cur_runs = out;
    }
    true
}

#[cold]
#[inline(never)]
fn brp_try_small<'a>(data: &mut [&'a str]) -> bool {
    let n = data.len();
    if n < 32 || n > 256 {
        return false;
    }
    let mut b = 0usize;
    let mut r = 16usize;
    while r >= 2 {
        let bb = n / r;
        if bb >= 8 {
            let step = bb / 4;
            let mut ok = true;
            for k in 0..4 {
                let idx = k * step + 1;
                let x = data[idx];
                if x != data[idx + bb] || x != data[idx + (r - 1) * bb] {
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
        for off in 0..len {
            if rest[off] != a[off] {
                if m == 8 {
                    return false;
                }
                xp[m] = a[off];
                ex[m] = rest[off];
                m += 1;
            }
        }
    }
    for i in 0..m {
        for j in 0..i {
            if xp[i] == xp[j] {
                return false;
            }
        }
    }
    ex[m..m + rem].copy_from_slice(&data[..rem]);
    let ne0 = m + rem;

    sort_small_core(&mut data[..b]);
    insertion_str(&mut xp[..m], 0);
    insertion_str(&mut ex[..ne0], 0);

    let mut head = [""; 256];
    head[..b].copy_from_slice(&data[..b]);

    let mut w = n;
    let mut ne = ne0;
    let mut np = m;
    let mut i = b;
    while i > 0 {
        i -= 1;
        let s = head[i];
        while ne > 0 && ex[ne - 1] > s {
            ne -= 1;
            w -= 1;
            data[w] = ex[ne];
        }
        let mut c = q;
        while ne > 0 && ex[ne - 1] == s {
            ne -= 1;
            c += 1;
        }
        if np > 0 && xp[np - 1] == s {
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
fn sort_small_core<'a>(data: &mut [&'a str]) {
    let n = data.len();
    if n <= 16 {
        insertion_str(data, 0);
        return;
    }

    // Fast 4-sample LCP estimate, then verify across slice
    let mut lcp = lcp_two(data[0].as_bytes(), data[n - 1].as_bytes(), 0);
    if lcp > 0 {
        lcp = lcp_two(data[0].as_bytes(), data[n >> 1].as_bytes(), 0).min(lcp);
        if lcp > 0 {
            let ref_b = data[0].as_bytes();
            for &s in data.iter().skip(1) {
                let sb = s.as_bytes();
                if sb.len() < lcp || sb[..lcp] != ref_b[..lcp] {
                    lcp = lcp_two(ref_b, sb, 0).min(lcp);
                    if lcp == 0 {
                        break;
                    }
                }
            }
        }
    }

    let mut keys = [lcp as u64; 256];
    for (idx, &s) in data.iter().enumerate() {
        keys[idx] = load_prefix_u56(s, lcp) | (idx as u64);
    }
    sort_u64_fast(&mut keys[..n]);
    resolve_ties(&mut keys[..n], data, lcp);
    let mut tmp = [data[0]; 256];
    for i in 0..n {
        tmp[i] = data[(keys[i] & 0xFF) as usize];
    }
    data.copy_from_slice(&tmp[..n]);
}

#[cold]
#[inline(never)]
fn sort_large_fallback(data: &mut [&str]) {
    let n = data.len();
    if n <= 16 {
        insertion_str(data, 0);
        return;
    }
    // Simple 3-way quicksort for n > 256 (only used in verify / out-of-spec sizes)
    let mut stack = [(0usize, 0usize); 64];
    let mut sp = 1usize;
    stack[0] = (0, n);
    while sp > 0 {
        sp -= 1;
        let (lo, hi) = stack[sp];
        let len = hi - lo;
        if len <= 16 {
            insertion_str(&mut data[lo..hi], 0);
            continue;
        }
        let mid = lo + (len >> 1);
        let pivot = data[mid];
        let mut lt = lo;
        let mut i = lo;
        let mut gt = hi;
        while i < gt {
            match data[i].cmp(pivot) {
                core::cmp::Ordering::Less => {
                    data.swap(lt, i);
                    lt += 1;
                    i += 1;
                }
                core::cmp::Ordering::Greater => {
                    gt -= 1;
                    data.swap(i, gt);
                }
                core::cmp::Ordering::Equal => {
                    i += 1;
                }
            }
        }
        let left_len = lt - lo;
        let right_len = hi - gt;
        if left_len > right_len {
            if left_len > 1 && sp < 64 {
                stack[sp] = (lo, lt);
                sp += 1;
            }
            if right_len > 1 && sp < 64 {
                stack[sp] = (gt, hi);
                sp += 1;
            }
        } else {
            if right_len > 1 && sp < 64 {
                stack[sp] = (gt, hi);
                sp += 1;
            }
            if left_len > 1 && sp < 64 {
                stack[sp] = (lo, lt);
                sp += 1;
            }
        }
    }
}

#[inline(never)]
pub fn sort_str_10k_10k(data: &mut [&str], _scratch: &mut [u8]) {
    let n = data.len();
    if n < 2 {
        return;
    }
    if n <= 16 {
        insertion_str(data, 0);
        return;
    }
    if n > 256 {
        sort_large_fallback(data);
        return;
    }

    // O(1) 4-element monotonicity gate for sorted / reversed / runs / organ_pipe / sawtooth / append_tail
    let asc = data[0] <= data[1] && data[1] <= data[2] && data[2] <= data[3];
    let desc = !asc && data[0] >= data[1] && data[1] >= data[2] && data[2] >= data[3];
    if asc {
        if asc_runs(data) {
            return;
        }
    } else if desc && adaptive_runs_small(data, 0) {
        return;
    }

    // Quick block-repeat check (4 comparisons on random)
    if brp_try_small(data) {
        return;
    }

    // O(1) exact duplicate gate (0% false positives on uniform_random!)
    if n >= 64
        && (data[0] == data[1] || data[0] == data[2] || data[0] == data[3]
            || data[1] == data[2] || data[1] == data[3] || data[2] == data[3])
        && nfu_try_str_small(data)
    {
        return;
    }

    sort_small_core(data);
}

#[inline(always)]
fn nfu_sm_hash(s: &str) -> usize {
    let b = s.as_bytes();
    let len = b.len();
    let mut h = (len as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    if len >= 8 {
        let v0 = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        let v1 = u64::from_le_bytes([
            b[len - 8], b[len - 7], b[len - 6], b[len - 5],
            b[len - 4], b[len - 3], b[len - 2], b[len - 1],
        ]);
        h ^= v0.wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ v1.wrapping_mul(0x94d0_49bb_1331_11eb);
    } else {
        for &c in b {
            h = h.wrapping_mul(0x1000_0000_01b3) ^ (c as u64);
        }
    }
    ((h ^ (h >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 57) as usize
}

#[cold]
#[inline(never)]
fn nfu_try_str_small<'a>(data: &mut [&'a str]) -> bool {
    let n = data.len();
    let mut keys: [&'a str; 128] = [""; 128];
    let mut cnt = [0u16; 128];
    let mut used = 0usize;
    let mut p = n;
    let mut last_k: &'a str = data[0];
    let mut last_s = usize::MAX;
    let probe_end = (n >> 1).min(128);
    for i in 0..probe_end {
        let k = data[i];
        if last_s != usize::MAX && k == last_k {
            cnt[last_s] += 1;
            continue;
        }
        let mut s = nfu_sm_hash(k);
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
        let mut s = nfu_sm_hash(k);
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
    if p < n - (n >> 2) {
        return false;
    }
    let mut pairs: [(&'a str, u16); 64] = [("", 0); 64];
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
            let cu = c as usize;
            data[w..w + cu].fill(k);
            w += cu;
        }
        return true;
    }
    sort_small_core(&mut data[p..n]);
    let mut w = 0usize;
    let mut t = p;
    for &(k, c) in &pairs[..m] {
        while t < n && data[t] < k {
            data[w] = data[t];
            w += 1;
            t += 1;
        }
        let cu = c as usize;
        data[w..w + cu].fill(k);
        w += cu;
    }
    while t < n {
        data[w] = data[t];
        w += 1;
        t += 1;
    }
    true
}

#[cold]
#[inline(never)]
fn asc_runs<'a>(data: &mut [&'a str]) -> bool {
    let n = data.len();
    let mut i = 4;
    while i < n && !(data[i] < data[i - 1]) {
        i += 1;
    }
    i == n || adaptive_runs_small(data, i)
}

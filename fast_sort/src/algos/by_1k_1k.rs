//! Isolated specialist sort for `(by, input=1k, mem_budget=1k)`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.
//! The 32-element path sorts references, then applies the permutation to T once.

use core::cmp::Ordering;

// Batcher odd-even merge network for 32 references (191 compare-exchanges).
// Keeping the positions constant lets each comparison select references without
// moving T or checking an indirect data index.
macro_rules! network_pairs {
    ($refs:ident, $compare:ident; $(($i:literal, $j:literal)),* $(,)?) => {
        $({
            let x = $refs[$i];
            let y = $refs[$j];
            let less = $compare(y, x) == Ordering::Less;
            $refs[$i] = if less { y } else { x };
            $refs[$j] = if less { x } else { y };
        })*
    };
}

macro_rules! record_pairs {
    ($refs:ident, $compare:ident; $(($i:literal, $j:literal)),* $(,)?) => {
        $({
            if $compare(&$refs[$j], &$refs[$i]) == Ordering::Less {
                $refs.swap($i, $j);
            }
        })*
    };
}

#[inline(never)]
pub fn sort_by_1k_1k<T, F>(data: &mut [T], _scratch: &mut [u8], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    if data.len() < 2 || core::mem::size_of::<T>() == 0 {
        return;
    }
    let mut prefix = 1;
    while prefix + 3 < data.len() {
        if compare(&data[prefix - 1], &data[prefix]) == Ordering::Greater { break; }
        if compare(&data[prefix], &data[prefix + 1]) == Ordering::Greater { prefix += 1; break; }
        if compare(&data[prefix + 1], &data[prefix + 2]) == Ordering::Greater { prefix += 2; break; }
        if compare(&data[prefix + 2], &data[prefix + 3]) == Ordering::Greater { prefix += 3; break; }
        prefix += 4;
    }
    if prefix + 3 >= data.len() {
        while prefix < data.len() && compare(&data[prefix - 1], &data[prefix]) != Ordering::Greater {
            prefix += 1;
        }
    }
    if prefix == data.len() {
        return;
    }
    if prefix == 1
        && data[1..]
            .windows(2)
            .all(|p| compare(&p[0], &p[1]) != Ordering::Less)
    {
        data.reverse();
        return;
    }
    if let Ok(data) = <&mut [T; 32]>::try_from(&mut *data) {
        if try_merge(data, compare, prefix) {
            return;
        }
        if prefix < 24 && repair_pair(data, prefix, compare) {
            return;
        }
        // A short unsorted tail is cheaper to insert directly than to build
        // and apply a permutation for all 32 records.
        if prefix >= 24 {
            for i in prefix..32 {
                let mut j = i;
                while j > 0 && compare(&data[i], &data[j - 1]) == Ordering::Less {
                    j -= 1;
                }
                data[j..=i].rotate_right(1);
            }
            return;
        }
        reference_sort(data, compare, prefix);
        return;
    }
    if data.len() <= 32 {
        insertion_sort(data, compare);
    } else {
        introsort(data, compare);
    }
}

fn insertion_sort<T, F>(data: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    for i in 1..data.len() {
        let mut j = i;
        while j > 0 && compare(&data[j], &data[j - 1]) == Ordering::Less {
            data.swap(j, j - 1);
            j -= 1;
        }
    }
}

fn heapsort<T, F>(data: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = data.len();
    if len <= 1 {
        return;
    }
    for start in (0..len / 2).rev() {
        sift_down(data, start, len, compare);
    }
    for end in (1..len).rev() {
        data.swap(0, end);
        sift_down(data, 0, end, compare);
    }
}

fn sift_down<T, F>(data: &mut [T], mut root: usize, end: usize, compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    loop {
        let left = 2 * root + 1;
        if left >= end {
            break;
        }
        let right = left + 1;
        let mut swap_idx = root;
        if compare(&data[swap_idx], &data[left]) == Ordering::Less {
            swap_idx = left;
        }
        if right < end && compare(&data[swap_idx], &data[right]) == Ordering::Less {
            swap_idx = right;
        }
        if swap_idx == root {
            break;
        }
        data.swap(root, swap_idx);
        root = swap_idx;
    }
}

fn introsort<T, F>(data: &mut [T], compare: &mut F)
where
    F: FnMut(&T, &T) -> Ordering,
{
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
                heapsort(&mut data[lo..hi], compare);
                lo = hi;
                break;
            }
            depth -= 1;
            let (lt, gt) = partition_3way(&mut data[lo..hi], compare);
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
            insertion_sort(&mut data[lo..hi], compare);
        }
    }
}

fn partition_3way<T, F>(slice: &mut [T], compare: &mut F) -> (usize, usize)
where
    F: FnMut(&T, &T) -> Ordering,
{
    let len = slice.len();
    let mid = len / 2;
    let last = len - 1;
    if compare(&slice[mid], &slice[0]) == Ordering::Less {
        slice.swap(0, mid);
    }
    if compare(&slice[last], &slice[0]) == Ordering::Less {
        slice.swap(0, last);
    }
    if compare(&slice[last], &slice[mid]) == Ordering::Less {
        slice.swap(mid, last);
    }
    slice.swap(0, mid);

    let mut lt = 0usize;
    let mut i = 1usize;
    let mut gt = len;
    while i < gt {
        match compare(&slice[i], &slice[lt]) {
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
fn reference_sort<T, F: FnMut(&T, &T) -> Ordering>(data: &mut [T], compare: &mut F, prefix: usize) {
    let mut refs: [&T; 32] = [
        &data[0], &data[1], &data[2], &data[3], &data[4], &data[5], &data[6], &data[7], &data[8],
        &data[9], &data[10], &data[11], &data[12], &data[13], &data[14], &data[15], &data[16],
        &data[17], &data[18], &data[19], &data[20], &data[21], &data[22], &data[23], &data[24],
        &data[25], &data[26], &data[27], &data[28], &data[29], &data[30], &data[31],
    ];
    if prefix >= 4
        && refs[prefix..]
            .windows(2)
            .all(|p| compare(p[0], p[1]) == Ordering::Greater)
    {
        refs[prefix..].reverse();
        let temp = refs;
        let mut a = 0;
        let mut b = prefix;
        let mut o = 0;
        while a < prefix && b < 32 {
            if compare(temp[b], temp[a]) == Ordering::Less {
                refs[o] = temp[b];
                b += 1;
            } else {
                refs[o] = temp[a];
                a += 1;
            }
            o += 1;
        }
        refs[o..o + prefix - a].copy_from_slice(&temp[a..prefix]);
        o += prefix - a;
        refs[o..].copy_from_slice(&temp[b..]);
    } else if prefix >= 12 {
        if prefix <= 4 {
            insert_ref::<T, F, 4>(&mut refs, compare);
        }
        if prefix <= 5 {
            insert_ref::<T, F, 5>(&mut refs, compare);
        }
        if prefix <= 6 {
            insert_ref::<T, F, 6>(&mut refs, compare);
        }
        if prefix <= 7 {
            insert_ref::<T, F, 7>(&mut refs, compare);
        }
        if prefix <= 8 {
            insert_ref::<T, F, 8>(&mut refs, compare);
        }
        if prefix <= 9 {
            insert_ref::<T, F, 9>(&mut refs, compare);
        }
        if prefix <= 10 {
            insert_ref::<T, F, 10>(&mut refs, compare);
        }
        if prefix <= 11 {
            insert_ref::<T, F, 11>(&mut refs, compare);
        }
        if prefix <= 12 {
            insert_ref::<T, F, 12>(&mut refs, compare);
        }
        if prefix <= 13 {
            insert_ref::<T, F, 13>(&mut refs, compare);
        }
        if prefix <= 14 {
            insert_ref::<T, F, 14>(&mut refs, compare);
        }
        if prefix <= 15 {
            insert_ref::<T, F, 15>(&mut refs, compare);
        }
        if prefix <= 16 {
            insert_ref::<T, F, 16>(&mut refs, compare);
        }
        if prefix <= 17 {
            insert_ref::<T, F, 17>(&mut refs, compare);
        }
        if prefix <= 18 {
            insert_ref::<T, F, 18>(&mut refs, compare);
        }
        if prefix <= 19 {
            insert_ref::<T, F, 19>(&mut refs, compare);
        }
        if prefix <= 20 {
            insert_ref::<T, F, 20>(&mut refs, compare);
        }
        if prefix <= 21 {
            insert_ref::<T, F, 21>(&mut refs, compare);
        }
        if prefix <= 22 {
            insert_ref::<T, F, 22>(&mut refs, compare);
        }
        if prefix <= 23 {
            insert_ref::<T, F, 23>(&mut refs, compare);
        }
        if prefix <= 24 {
            insert_ref::<T, F, 24>(&mut refs, compare);
        }
        if prefix <= 25 {
            insert_ref::<T, F, 25>(&mut refs, compare);
        }
        if prefix <= 26 {
            insert_ref::<T, F, 26>(&mut refs, compare);
        }
        if prefix <= 27 {
            insert_ref::<T, F, 27>(&mut refs, compare);
        }
        if prefix <= 28 {
            insert_ref::<T, F, 28>(&mut refs, compare);
        }
        if prefix <= 29 {
            insert_ref::<T, F, 29>(&mut refs, compare);
        }
        if prefix <= 30 {
            insert_ref::<T, F, 30>(&mut refs, compare);
        }
        if prefix <= 31 {
            insert_ref::<T, F, 31>(&mut refs, compare);
        }
    } else {
        // Four optimal 8-input networks (19*4 = 76 compares) + two branchless 8+8 merges into src (32) + one 16+16 merge (32) = 140 compares!
        network_pairs!(refs, compare; (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7), (0, 1), (2, 3), (4, 5), (6, 7), (2, 4), (3, 5), (1, 4), (3, 6), (1, 2), (3, 4), (5, 6), (8, 10), (9, 11), (12, 14), (13, 15), (8, 12), (9, 13), (10, 14), (11, 15), (8, 9), (10, 11), (12, 13), (14, 15), (10, 12), (11, 13), (9, 12), (11, 14), (9, 10), (11, 12), (13, 14), (16, 18), (17, 19), (20, 22), (21, 23), (16, 20), (17, 21), (18, 22), (19, 23), (16, 17), (18, 19), (20, 21), (22, 23), (18, 20), (19, 21), (17, 20), (19, 22), (17, 18), (19, 20), (21, 22), (24, 26), (25, 27), (28, 30), (29, 31), (24, 28), (25, 29), (26, 30), (27, 31), (24, 25), (26, 27), (28, 29), (30, 31), (26, 28), (27, 29), (25, 28), (27, 30), (25, 26), (27, 28), (29, 30));
        let mut src = refs;
        let mut ok = true;
        {
            let mut lf = 0usize;
            let mut rf = 8usize;
            let mut lb = 7usize;
            let mut rb = 15usize;
            for k in 0..8 {
                let l = refs[lf & 15];
                let r = refs[rf & 15];
                let take_r = compare(r, l) == Ordering::Less;
                src[k] = if take_r { r } else { l };
                rf += take_r as usize;
                lf += (!take_r) as usize;
                let l = refs[lb & 15];
                let r = refs[rb & 15];
                let take_l = compare(r, l) == Ordering::Less;
                src[15 - k] = if take_l { l } else { r };
                lb = lb.wrapping_sub(take_l as usize);
                rb = rb.wrapping_sub((!take_l) as usize);
            }
            ok &= lf == lb.wrapping_add(1) && rf == rb.wrapping_add(1);
        }
        {
            let mut lf = 16usize;
            let mut rf = 24usize;
            let mut lb = 23usize;
            let mut rb = 31usize;
            for k in 0..8 {
                let l = refs[16 + (lf & 15)];
                let r = refs[16 + (rf & 15)];
                let take_r = compare(r, l) == Ordering::Less;
                src[16 + k] = if take_r { r } else { l };
                rf += take_r as usize;
                lf += (!take_r) as usize;
                let l = refs[16 + (lb & 15)];
                let r = refs[16 + (rb & 15)];
                let take_l = compare(r, l) == Ordering::Less;
                src[31 - k] = if take_l { l } else { r };
                lb = lb.wrapping_sub(take_l as usize);
                rb = rb.wrapping_sub((!take_l) as usize);
            }
            ok &= lf == lb.wrapping_add(1) && rf == rb.wrapping_add(1);
        }
        if !ok {
            src = refs;
        }
        let mut lf = 0usize;
        let mut rf = 16usize;
        let mut lb = 15usize;
        let mut rb = 31usize;
        for k in 0..16 {
            let l = src[lf & 31];
            let r = src[rf & 31];
            let take_r = compare(r, l) == Ordering::Less;
            refs[k] = if take_r { r } else { l };
            rf += take_r as usize;
            lf += (!take_r) as usize;
            let l = src[lb & 31];
            let r = src[rb & 31];
            let take_l = compare(r, l) == Ordering::Less;
            refs[31 - k] = if take_l { l } else { r };
            lb = lb.wrapping_sub(take_l as usize);
            rb = rb.wrapping_sub((!take_l) as usize);
        }
        if !ok || lf != lb.wrapping_add(1) || rf != rb.wrapping_add(1) {
            // Inconsistent comparator: fall back to the reference network.
            refs = src;
            network_pairs!(refs, compare; (0, 16), (8, 24), (8, 16), (4, 20), (12, 28), (12, 20), (4, 8), (12, 16), (20, 24), (2, 18), (10, 26), (10, 18), (6, 22), (14, 30), (14, 22), (6, 10), (14, 18), (22, 26), (2, 4), (6, 8), (10, 12), (14, 16), (18, 20), (22, 24), (26, 28), (1, 17), (9, 25), (9, 17), (5, 21), (13, 29), (13, 21), (5, 9), (13, 17), (21, 25), (3, 19), (11, 27), (11, 19), (7, 23), (15, 31), (15, 23), (7, 11), (15, 19), (23, 27), (3, 5), (7, 9), (11, 13), (15, 17), (19, 21), (23, 25), (27, 29), (1, 2), (3, 4), (5, 6), (7, 8), (9, 10), (11, 12), (13, 14), (15, 16), (17, 18), (19, 20), (21, 22), (23, 24), (25, 26), (27, 28), (29, 30));
        }
    }
    // References never leave this slice, and each reference sort preserves their
    // permutation. Recover source positions before mutating the underlying T's.
    // Pointer-to-address conversion does not dereference or reconstruct pointers.
    let size = core::mem::size_of::<T>();
    if size == 0 {
        return;
    }
    let base = data.as_ptr() as usize;
    let mut indices: [usize; 32] = [
        (refs[0] as *const T as usize - base) / size,
        (refs[1] as *const T as usize - base) / size,
        (refs[2] as *const T as usize - base) / size,
        (refs[3] as *const T as usize - base) / size,
        (refs[4] as *const T as usize - base) / size,
        (refs[5] as *const T as usize - base) / size,
        (refs[6] as *const T as usize - base) / size,
        (refs[7] as *const T as usize - base) / size,
        (refs[8] as *const T as usize - base) / size,
        (refs[9] as *const T as usize - base) / size,
        (refs[10] as *const T as usize - base) / size,
        (refs[11] as *const T as usize - base) / size,
        (refs[12] as *const T as usize - base) / size,
        (refs[13] as *const T as usize - base) / size,
        (refs[14] as *const T as usize - base) / size,
        (refs[15] as *const T as usize - base) / size,
        (refs[16] as *const T as usize - base) / size,
        (refs[17] as *const T as usize - base) / size,
        (refs[18] as *const T as usize - base) / size,
        (refs[19] as *const T as usize - base) / size,
        (refs[20] as *const T as usize - base) / size,
        (refs[21] as *const T as usize - base) / size,
        (refs[22] as *const T as usize - base) / size,
        (refs[23] as *const T as usize - base) / size,
        (refs[24] as *const T as usize - base) / size,
        (refs[25] as *const T as usize - base) / size,
        (refs[26] as *const T as usize - base) / size,
        (refs[27] as *const T as usize - base) / size,
        (refs[28] as *const T as usize - base) / size,
        (refs[29] as *const T as usize - base) / size,
        (refs[30] as *const T as usize - base) / size,
        (refs[31] as *const T as usize - base) / size,
    ];
    permute::<T, 0>(data, &mut indices);
    permute::<T, 1>(data, &mut indices);
    permute::<T, 2>(data, &mut indices);
    permute::<T, 3>(data, &mut indices);
    permute::<T, 4>(data, &mut indices);
    permute::<T, 5>(data, &mut indices);
    permute::<T, 6>(data, &mut indices);
    permute::<T, 7>(data, &mut indices);
    permute::<T, 8>(data, &mut indices);
    permute::<T, 9>(data, &mut indices);
    permute::<T, 10>(data, &mut indices);
    permute::<T, 11>(data, &mut indices);
    permute::<T, 12>(data, &mut indices);
    permute::<T, 13>(data, &mut indices);
    permute::<T, 14>(data, &mut indices);
    permute::<T, 15>(data, &mut indices);
    permute::<T, 16>(data, &mut indices);
    permute::<T, 17>(data, &mut indices);
    permute::<T, 18>(data, &mut indices);
    permute::<T, 19>(data, &mut indices);
    permute::<T, 20>(data, &mut indices);
    permute::<T, 21>(data, &mut indices);
    permute::<T, 22>(data, &mut indices);
    permute::<T, 23>(data, &mut indices);
    permute::<T, 24>(data, &mut indices);
    permute::<T, 25>(data, &mut indices);
    permute::<T, 26>(data, &mut indices);
    permute::<T, 27>(data, &mut indices);
    permute::<T, 28>(data, &mut indices);
    permute::<T, 29>(data, &mut indices);
    permute::<T, 30>(data, &mut indices);
    // The last position is fixed after the preceding permutation cycles.
}

#[inline(always)]
fn insert_ref<'a, T, F: FnMut(&T, &T) -> Ordering, const I: usize>(
    refs: &mut [&'a T; 32],
    compare: &mut F,
) {
    let x = refs[I];
    let mut j = I;
    while j > 0 && compare(x, refs[j - 1]) == Ordering::Less {
        refs[j] = refs[j - 1];
        j -= 1;
    }
    refs[j] = x;
}
#[inline(always)]
fn permute<T, const I: usize>(data: &mut [T], indices: &mut [usize; 32]) {
    let mut current = I;
    let mut next = indices[current];
    if next == I { return; }
    while next != I {
        data.swap(current, next);
        indices[current] = current;
        current = next;
        next = indices[current];
    }
    indices[current] = current;
}

#[inline(always)]
fn direct_network<T, F: FnMut(&T, &T) -> Ordering>(data: &mut [T], compare: &mut F, prefix: usize) {
    if prefix < 32 {
        if prefix < 16 {
            if prefix < 8 {
                if prefix < 4 {
                    if prefix < 2 {
                        record_pairs!(data,compare;(0,1));
                    }
                    if prefix < 4 {
                        record_pairs!(data,compare;(2,3));
                    }
                    if compare(&data[2], &data[1]) == Ordering::Less {
                        record_pairs!(data,compare;(0,2),(1,3),(1,2));
                    }
                }
                if prefix < 8 {
                    if prefix < 6 {
                        record_pairs!(data,compare;(4,5));
                    }
                    if prefix < 8 {
                        record_pairs!(data,compare;(6,7));
                    }
                    if compare(&data[6], &data[5]) == Ordering::Less {
                        record_pairs!(data,compare;(4,6),(5,7),(5,6));
                    }
                }
                if compare(&data[4], &data[3]) == Ordering::Less {
                    record_pairs!(data,compare;(0,4),(2,6),(2,4),(1,5),(3,7),(3,5),(1,2),(3,4),(5,6));
                }
            }
            if prefix < 16 {
                if prefix < 12 {
                    if prefix < 10 {
                        record_pairs!(data,compare;(8,9));
                    }
                    if prefix < 12 {
                        record_pairs!(data,compare;(10,11));
                    }
                    if compare(&data[10], &data[9]) == Ordering::Less {
                        record_pairs!(data,compare;(8,10),(9,11),(9,10));
                    }
                }
                if prefix < 16 {
                    if prefix < 14 {
                        record_pairs!(data,compare;(12,13));
                    }
                    if prefix < 16 {
                        record_pairs!(data,compare;(14,15));
                    }
                    if compare(&data[14], &data[13]) == Ordering::Less {
                        record_pairs!(data,compare;(12,14),(13,15),(13,14));
                    }
                }
                if compare(&data[12], &data[11]) == Ordering::Less {
                    record_pairs!(data,compare;(8,12),(10,14),(10,12),(9,13),(11,15),(11,13),(9,10),(11,12),(13,14));
                }
            }
            if compare(&data[8], &data[7]) == Ordering::Less {
                record_pairs!(data,compare;(0,8),(4,12),(4,8),(2,10),(6,14),(6,10),(2,4),(6,8),(10,12),(1,9),(5,13),(5,9),(3,11),(7,15),(7,11),(3,5),(7,9),(11,13),(1,2),(3,4),(5,6),(7,8),(9,10),(11,12),(13,14));
            }
        }
        if prefix < 32 {
            if prefix < 24 {
                if prefix < 20 {
                    if prefix < 18 {
                        record_pairs!(data,compare;(16,17));
                    }
                    if prefix < 20 {
                        record_pairs!(data,compare;(18,19));
                    }
                    if compare(&data[18], &data[17]) == Ordering::Less {
                        record_pairs!(data,compare;(16,18),(17,19),(17,18));
                    }
                }
                if prefix < 24 {
                    if prefix < 22 {
                        record_pairs!(data,compare;(20,21));
                    }
                    if prefix < 24 {
                        record_pairs!(data,compare;(22,23));
                    }
                    if compare(&data[22], &data[21]) == Ordering::Less {
                        record_pairs!(data,compare;(20,22),(21,23),(21,22));
                    }
                }
                if compare(&data[20], &data[19]) == Ordering::Less {
                    record_pairs!(data,compare;(16,20),(18,22),(18,20),(17,21),(19,23),(19,21),(17,18),(19,20),(21,22));
                }
            }
            if prefix < 32 {
                if prefix < 28 {
                    if prefix < 26 {
                        record_pairs!(data,compare;(24,25));
                    }
                    if prefix < 28 {
                        record_pairs!(data,compare;(26,27));
                    }
                    if compare(&data[26], &data[25]) == Ordering::Less {
                        record_pairs!(data,compare;(24,26),(25,27),(25,26));
                    }
                }
                if prefix < 32 {
                    if prefix < 30 {
                        record_pairs!(data,compare;(28,29));
                    }
                    if prefix < 32 {
                        record_pairs!(data,compare;(30,31));
                    }
                    if compare(&data[30], &data[29]) == Ordering::Less {
                        record_pairs!(data,compare;(28,30),(29,31),(29,30));
                    }
                }
                if compare(&data[28], &data[27]) == Ordering::Less {
                    record_pairs!(data,compare;(24,28),(26,30),(26,28),(25,29),(27,31),(27,29),(25,26),(27,28),(29,30));
                }
            }
            if compare(&data[24], &data[23]) == Ordering::Less {
                record_pairs!(data,compare;(16,24),(20,28),(20,24),(18,26),(22,30),(22,26),(18,20),(22,24),(26,28),(17,25),(21,29),(21,25),(19,27),(23,31),(23,27),(19,21),(23,25),(27,29),(17,18),(19,20),(21,22),(23,24),(25,26),(27,28),(29,30));
            }
        }
        if compare(&data[16], &data[15]) == Ordering::Less {
            record_pairs!(data,compare;(0,16),(8,24),(8,16),(4,20),(12,28),(12,20),(4,8),(12,16),(20,24),(2,18),(10,26),(10,18),(6,22),(14,30),(14,22),(6,10),(14,18),(22,26),(2,4),(6,8),(10,12),(14,16),(18,20),(22,24),(26,28),(1,17),(9,25),(9,17),(5,21),(13,29),(13,21),(5,9),(13,17),(21,25),(3,19),(11,27),(11,19),(7,23),(15,31),(15,23),(7,11),(15,19),(23,27),(3,5),(7,9),(11,13),(15,17),(19,21),(23,25),(27,29),(1,2),(3,4),(5,6),(7,8),(9,10),(11,12),(13,14),(15,16),(17,18),(19,20),(21,22),(23,24),(25,26),(27,28),(29,30));
        }
    }
}

// A transposition of two distinct ordered elements creates one or two
// descents. The prefix scan already checked every edge before the first.
// Verify the rest and all edges changed by the proposed swap.
#[inline(always)]
fn repair_pair<T, F: FnMut(&T, &T) -> Ordering>(v: &mut [T], prefix: usize, compare: &mut F) -> bool {
    let left = prefix - 1;
    let mut right = prefix;
    for i in prefix + 1..32 {
        if compare(&v[i - 1], &v[i]) == Ordering::Greater {
            if right != prefix { return false; }
            right = i;
        }
    }
    if left > 0 && compare(&v[left - 1], &v[right]) == Ordering::Greater { return false; }
    if right < 31 && compare(&v[left], &v[right + 1]) == Ordering::Greater { return false; }
    if right != prefix && (compare(&v[right], &v[prefix]) == Ordering::Greater
        || compare(&v[right - 1], &v[left]) == Ordering::Greater) { return false; }
    v.swap(left, right);
    true
}

// Precompute the swaps for a candidate merge of 32 records. A shift of
// zero folds a descending tail between entries of the ascending run.
// Other shifts transpose equal runs of length 2^shift.
struct MergePlan {
    source: [u8; 32],
    swaps: [(u8, u8); 31],
    count: usize,
}

const fn merge_plan(shift: usize) -> MergePlan {
    let mut plan = MergePlan { source: [0; 32], swaps: [(0, 0); 31], count: 0 };
    let mut i = 0;
    while i < 32 {
        plan.source[i] = if shift != 0 {
            (((i << shift) & 31) | (i >> (5 - shift))) as u8
        } else if i == 0 {
            0
        } else if i & 1 == 0 {
            (32 - i / 2) as u8
        } else {
            (i / 2 + 1) as u8
        };
        i += 1;
    }
    let mut seen = 0u32;
    let mut start = 0;
    while start < 32 {
        if seen & (1 << start) == 0 {
            let mut at = start;
            loop {
                seen |= 1 << at;
                let src = plan.source[at] as usize;
                if src == start { break; }
                plan.swaps[plan.count] = (at as u8, src as u8);
                plan.count += 1;
                at = src;
            }
        }
        start += 1;
    }
    plan
}

#[inline(always)]
fn try_merge<T, F: FnMut(&T, &T) -> Ordering>(v: &mut [T; 32], compare: &mut F, prefix: usize) -> bool {
    const PLANS: [MergePlan; 4] = [merge_plan(2), merge_plan(3), merge_plan(4), merge_plan(0)];
    let plan = match prefix {
        4 => &PLANS[0],
        8 => &PLANS[1],
        16 => &PLANS[2],
        17 => &PLANS[3],
        _ => return false,
    };
    // A matching prefix only selects the proposed order. Check all its
    // adjacencies before applying the first swap.
    let mut prev = 0;
    for &index in &plan.source[1..] {
        let next = index as usize;
        if compare(&v[prev], &v[next]) == Ordering::Greater { return false; }
        prev = next;
    }
    for &(a, b) in &plan.swaps[..plan.count] {
        v.swap(a as usize, b as usize);
    }
    true
}

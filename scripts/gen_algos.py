#!/usr/bin/env python3
"""Generates the 112 isolated (type, input_size, mem_budget) algorithm files in fast_sort/src/algos/."""
from pathlib import Path

TYPES = ["int", "float", "str", "by"]
# Explicit valid (input_size, mem_budget) pairs (36 cells per type = 144 isolated files total).
SIZE_PAIRS = [
    ("1k", "1k"),
    ("10k", "1k"), ("10k", "10k"),
    ("100k", "1k"), ("100k", "10k"), ("100k", "100k"),
    ("1m", "1k"), ("1m", "10k"), ("1m", "100k"), ("1m", "1m"),
    ("10m", "1k"), ("10m", "10k"), ("10m", "100k"), ("10m", "1m"), ("10m", "10m"),
    ("100m", "1k"), ("100m", "1m"), ("100m", "10m"), ("100m", "100m"),
    ("1g", "1k"), ("1g", "1m"), ("1g", "10m"), ("1g", "100m"), ("1g", "1g"),
    ("10g", "1k"), ("10g", "1m"), ("10g", "10m"), ("10g", "100m"), ("10g", "1g"), ("10g", "10g"),
    ("100g", "1k"), ("100g", "1m"), ("100g", "10m"), ("100g", "100m"), ("100g", "1g"), ("100g", "10g"),
]

ALGO_DIR = Path("fast_sort/src/algos")
ALGO_DIR.mkdir(parents=True, exist_ok=True)


def baseline_body(dtype: str, in_size: str, mem: str) -> str:
    fn_name = f"sort_{dtype}_{in_size}_{mem}"
    is_micro = in_size == "1k"

    if dtype == "int":
        sig = f"pub fn {fn_name}(data: &mut [i64], _scratch: &mut [u8])"
        elem = "i64"
        cmp_expr = "a.cmp(b)"
        generics = ""
        where_clause = ""
        call_cmp = ""
    elif dtype == "float":
        sig = f"pub fn {fn_name}(data: &mut [f64], _scratch: &mut [u8])"
        elem = "f64"
        cmp_expr = "a.total_cmp(b)"
        generics = ""
        where_clause = ""
        call_cmp = ""
    elif dtype == "str":
        sig = f"pub fn {fn_name}<'a>(data: &mut [&'a str], _scratch: &mut [u8])"
        elem = "&'a str"
        cmp_expr = "a.cmp(b)"
        generics = "<'a>"
        where_clause = ""
        call_cmp = ""
    else:  # by
        sig = f"pub fn {fn_name}<T, F>(data: &mut [T], _scratch: &mut [u8], compare: &mut F)"
        elem = "T"
        cmp_expr = "compare(a, b)"
        generics = "<T, F>"
        where_clause = "\nwhere\n    F: FnMut(&T, &T) -> Ordering,"
        call_cmp = ", compare"

    if dtype == "by":
        helper_sig_args = f"data: &mut [{elem}], compare: &mut F"
        helper_call_args = "data, compare"
        sift_args = f"data: &mut [{elem}], mut root: usize, end: usize, compare: &mut F"
        part_args = f"slice: &mut [{elem}], compare: &mut F"
        cmp_fn = "compare"
    else:
        helper_sig_args = f"data: &mut [{elem}]"
        helper_call_args = "data"
        sift_args = f"data: &mut [{elem}], mut root: usize, end: usize"
        part_args = f"slice: &mut [{elem}]"
        cmp_fn = "cmp_elem"

    cmp_helper = ""
    if dtype != "by":
        cmp_helper = f"""
#[inline(always)]
fn cmp_elem{generics}(a: &{elem}, b: &{elem}) -> Ordering {{
    {cmp_expr}
}}
"""

    entry_call = (
        f"    if data.len() <= 32 {{\n"
        f"        insertion_sort({helper_call_args});\n"
        f"    }} else {{\n"
        f"        introsort({helper_call_args});\n"
        f"    }}"
        if is_micro
        else f"    introsort({helper_call_args});"
    )

    return f"""//! Isolated specialist sort for `({dtype}, input={in_size}, mem_budget={mem})`.
//! Rules: strictly self-contained (no `crate::`/`super::` imports), zero heap allocs, bounded stack.

use core::cmp::Ordering;

#[inline(never)]
{sig}{where_clause}
{{
{entry_call}
}}
{cmp_helper}
fn insertion_sort{generics}({helper_sig_args}){where_clause}
{{
    for i in 1..data.len() {{
        let mut j = i;
        while j > 0 && {cmp_fn}(&data[j], &data[j - 1]) == Ordering::Less {{
            data.swap(j, j - 1);
            j -= 1;
        }}
    }}
}}

fn heapsort{generics}({helper_sig_args}){where_clause}
{{
    let len = data.len();
    if len <= 1 {{
        return;
    }}
    for start in (0..len / 2).rev() {{
        sift_down(data, start, len{call_cmp});
    }}
    for end in (1..len).rev() {{
        data.swap(0, end);
        sift_down(data, 0, end{call_cmp});
    }}
}}

fn sift_down{generics}({sift_args}){where_clause}
{{
    loop {{
        let left = 2 * root + 1;
        if left >= end {{
            break;
        }}
        let right = left + 1;
        let mut swap_idx = root;
        if {cmp_fn}(&data[swap_idx], &data[left]) == Ordering::Less {{
            swap_idx = left;
        }}
        if right < end && {cmp_fn}(&data[swap_idx], &data[right]) == Ordering::Less {{
            swap_idx = right;
        }}
        if swap_idx == root {{
            break;
        }}
        data.swap(root, swap_idx);
        root = swap_idx;
    }}
}}

fn introsort{generics}({helper_sig_args}){where_clause}
{{
    let len = data.len();
    if len <= 1 {{
        return;
    }}
    let max_depth = 2 * (usize::BITS - len.leading_zeros()) as usize;
    let mut stack = [(0usize, 0usize, 0usize); 128];
    let mut sp = 0usize;
    stack[sp] = (0, len, max_depth);
    sp += 1;

    while sp > 0 {{
        sp -= 1;
        let (mut lo, mut hi, mut depth) = stack[sp];
        while hi - lo > 24 {{
            if depth == 0 {{
                heapsort(&mut data[lo..hi]{call_cmp});
                lo = hi;
                break;
            }}
            depth -= 1;
            let (lt, gt) = partition_3way(&mut data[lo..hi]{call_cmp});
            let left_len = lt;
            let right_lo = lo + gt;
            let right_len = hi - right_lo;
            if left_len > right_len {{
                if left_len > 1 && sp < stack.len() {{
                    stack[sp] = (lo, lo + lt, depth);
                    sp += 1;
                }}
                lo = right_lo;
            }} else {{
                if right_len > 1 && sp < stack.len() {{
                    stack[sp] = (right_lo, hi, depth);
                    sp += 1;
                }}
                hi = lo + lt;
            }}
        }}
        if hi - lo > 1 {{
            insertion_sort(&mut data[lo..hi]{call_cmp});
        }}
    }}
}}

fn partition_3way{generics}({part_args}) -> (usize, usize){where_clause}
{{
    let len = slice.len();
    let mid = len / 2;
    let last = len - 1;
    if {cmp_fn}(&slice[mid], &slice[0]) == Ordering::Less {{ slice.swap(0, mid); }}
    if {cmp_fn}(&slice[last], &slice[0]) == Ordering::Less {{ slice.swap(0, last); }}
    if {cmp_fn}(&slice[last], &slice[mid]) == Ordering::Less {{ slice.swap(mid, last); }}
    slice.swap(0, mid);

    let mut lt = 0usize;
    let mut i = 1usize;
    let mut gt = len;
    while i < gt {{
        match {cmp_fn}(&slice[i], &slice[lt]) {{
            Ordering::Less => {{
                slice.swap(lt, i);
                lt += 1;
                i += 1;
            }}
            Ordering::Greater => {{
                gt -= 1;
                slice.swap(i, gt);
            }}
            Ordering::Equal => {{
                i += 1;
            }}
        }}
    }}
    (lt, gt)
}}
"""


def main():
    mod_lines = ["//! Auto-generated module index for all 144 isolated `(type, input_size, mem_budget)` sorts.\n"]
    created = 0
    total = 0
    for dtype in TYPES:
        for in_size, mem in SIZE_PAIRS:
            mod_name = f"{dtype}_{in_size}_{mem}"
            fn_name = f"sort_{mod_name}"
            out_file = ALGO_DIR / f"{mod_name}.rs"
            if not out_file.exists():
                out_file.write_text(baseline_body(dtype, in_size, mem))
                created += 1
            mod_lines.append(f"pub mod {mod_name};\npub use {mod_name}::{fn_name};")
            total += 1

    (ALGO_DIR / "mod.rs").write_text("\n".join(mod_lines) + "\n")
    print(f"Indexed {total} isolated algo files in {ALGO_DIR} ({created} newly created, existing preserved).")


if __name__ == "__main__":
    main()

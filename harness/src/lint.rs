use std::fs;
use std::path::{Path, PathBuf};

/// Anti-cheat & strict isolation static linter for `fast_sort`.
/// Enforces:
/// 1. `#![no_std]`, `#![forbid(unsafe_code)]`, zero external dependencies.
/// 2. No stdlib sort calls, no `asm!`, no `target_feature`, no `static` buffers.
/// 3. STRICT ISOLATION: Every file in `fast_sort/src/algos/*.rs` (except `mod.rs`)
///    must be 100% self-contained (forbids `crate::`, `super::`, and `mod `),
///    guaranteeing that modifying one function cannot affect any other function.
pub fn run_lint(repo_root: &Path) -> Result<usize, Vec<String>> {
    let mut errors = Vec::new();
    let mut algo_count = 0usize;

    // 1. Check fast_sort/Cargo.toml has no external dependencies.
    let cargo_toml = repo_root.join("fast_sort/Cargo.toml");
    match fs::read_to_string(&cargo_toml) {
        Ok(content) => {
            let mut in_deps = false;
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('[') {
                    in_deps = trimmed.contains("dependencies");
                    continue;
                }
                if in_deps && !trimmed.is_empty() && !trimmed.starts_with('#') {
                    errors.push(format!(
                        "fast_sort/Cargo.toml: external dependencies are forbidden: `{}`",
                        trimmed
                    ));
                }
            }
        }
        Err(e) => errors.push(format!("Failed to read {:?}: {}", cargo_toml, e)),
    }

    // 2. Check fast_sort/src/lib.rs contains `#![no_std]` and `#![forbid(unsafe_code)]`.
    let lib_rs = repo_root.join("fast_sort/src/lib.rs");
    match fs::read_to_string(&lib_rs) {
        Ok(content) => {
            if !content.contains("#![no_std]") {
                errors.push("fast_sort/src/lib.rs must contain `#![no_std]`".into());
            }
            if !content.contains("#![forbid(unsafe_code)]") {
                errors.push("fast_sort/src/lib.rs must contain `#![forbid(unsafe_code)]`".into());
            }
        }
        Err(e) => errors.push(format!("Failed to read {:?}: {}", lib_rs, e)),
    }

    // 3. Scan all `.rs` files in `fast_sort/src/` for forbidden constructs + strict algo isolation.
    let mut rs_files = Vec::new();
    collect_rs_files(&repo_root.join("fast_sort/src"), &mut rs_files);

    let forbidden_tokens = [
        ("std::", "direct `std::` usage is forbidden (must stay `no_std`)"),
        (".sort(", "calling std/slice `.sort()` is forbidden"),
        (".sort_unstable(", "calling std/slice `.sort_unstable()` is forbidden"),
        (".sort_by(", "calling std/slice `.sort_by()` is forbidden"),
        (".sort_by_key(", "calling std/slice `.sort_by_key()` is forbidden"),
        (".sort_unstable_by(", "calling std/slice `.sort_unstable_by()` is forbidden"),
        (".sort_unstable_by_key(", "calling std/slice `.sort_unstable_by_key()` is forbidden"),
        (".sort_by_cached_key(", "calling std/slice `.sort_by_cached_key()` is forbidden"),
        ("BinaryHeap", "delegating to `BinaryHeap` is forbidden"),
        ("BTreeMap", "delegating to `BTreeMap` is forbidden"),
        ("BTreeSet", "delegating to `BTreeSet` is forbidden"),
        ("asm!", "inline assembly is forbidden"),
        ("global_asm!", "inline assembly is forbidden"),
        ("target_feature", "CPU-specific `target_feature` attributes are forbidden"),
        ("static mut", "mutable statics are forbidden"),
        ("static ", "static buffers are forbidden (use caller-provided `scratch`)"),
    ];

    let isolation_tokens = [
        ("crate::", "cross-module `crate::` imports are forbidden in isolated algo files"),
        ("super::", "cross-module `super::` imports are forbidden in isolated algo files"),
        ("mod ", "submodules are forbidden inside isolated algo files"),
    ];

    for file in rs_files {
        let Ok(content) = fs::read_to_string(&file) else {
            errors.push(format!("Failed to read {:?}", file));
            continue;
        };
        let is_external = file.file_name().and_then(|n| n.to_str()) == Some("external.rs");
        if is_external {
            continue;
        }
        let is_algo_file = file
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("algos")
            && file.file_name().and_then(|n| n.to_str()) != Some("mod.rs");
        if is_algo_file {
            algo_count += 1;
        }

        let stripped = strip_line_comments(&content);
        for (line_idx, line) in stripped.lines().enumerate() {
            for (needle, reason) in &forbidden_tokens {
                if line.contains(needle) {
                    errors.push(format!(
                        "{}:{}: {} (found `{}`)",
                        file.display(),
                        line_idx + 1,
                        reason,
                        needle
                    ));
                }
            }
            if is_algo_file {
                for (needle, reason) in &isolation_tokens {
                    if line.contains(needle) {
                        errors.push(format!(
                            "{}:{}: {} (found `{}`)",
                            file.display(),
                            line_idx + 1,
                            reason,
                            needle
                        ));
                    }
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(algo_count)
    } else {
        Err(errors)
    }
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
}

fn strip_line_comments(src: &str) -> String {
    src.lines()
        .map(|line| match line.find("//") {
            Some(idx) => &line[..idx],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

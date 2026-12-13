use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Single target entry in a scorecard: normalized performance score + content hash of its
/// isolated `fast_sort/src/algos/<target>.rs` file for smart incremental evaluation.
#[derive(Debug, Clone)]
pub struct ScoreEntry {
    pub score: f64,
    pub hash: String,
    pub cand_ms: Option<f64>,
    pub std_ms: Option<f64>,
    /// `candidate / std` cost ratio on `uniform_random` alone (uncapped, lower is better).
    pub rand: Option<f64>,
    /// Raw total Callgrind estimated cycles over all arrays (informational).
    pub cycles: Option<f64>,
    /// Raw JSON object of per-distribution `candidate / std` ratios (informational).
    pub dists: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Scorecard {
    pub mode: String,
    pub seed: u64,
    pub entries: BTreeMap<String, ScoreEntry>,
}

/// Deterministic 128-bit FNV-1a content hash of `fast_sort/src/algos/<target>.rs`.
pub fn hash_algo_file(repo_root: &Path, target: &str) -> Result<String, String> {
    let path = repo_root
        .join("fast_sort/src/algos")
        .join(format!("{}.rs", target));
    let bytes = fs::read(&path).map_err(|e| format!("Failed to read {:?}: {}", path, e))?;
    Ok(fnv1a_128_hex(&bytes))
}

fn fnv1a_128_hex(data: &[u8]) -> String {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut hash = OFFSET_BASIS;
    for &b in data {
        hash ^= b as u128;
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{:032x}", hash)
}

impl Scorecard {
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!("  \"mode\": \"{}\",\n", self.mode));
        out.push_str(&format!("  \"seed\": {},\n", self.seed));
        out.push_str("  \"entries\": {\n");
        let len = self.entries.len();
        for (idx, (k, e)) in self.entries.iter().enumerate() {
            let comma = if idx + 1 < len { "," } else { "" };
            let mut extra = match (e.cand_ms, e.std_ms) {
                (Some(c), Some(s)) => format!(", \"cand_ms\": {:.3}, \"std_ms\": {:.3}", c, s),
                _ => String::new(),
            };
            if let Some(r) = e.rand {
                extra.push_str(&format!(", \"rand\": {:.6}", r));
            }
            if let Some(c) = e.cycles {
                extra.push_str(&format!(", \"cycles\": {:.0}", c));
            }
            if let Some(d) = &e.dists {
                extra.push_str(&format!(", \"dists\": {}", d));
            }
            out.push_str(&format!(
                "    \"{}\": {{ \"score\": {:.6}, \"hash\": \"{}\"{} }}{}\n",
                k, e.score, e.hash, extra, comma
            ));
        }
        out.push_str("  }\n");
        out.push_str("}\n");
        out
    }

    pub fn write_to_file(&self, path: &Path) -> Result<(), String> {
        fs::write(path, self.to_json()).map_err(|e| format!("Failed to write {:?}: {}", path, e))
    }

    pub fn read_from_file(path: &Path) -> Result<Self, String> {
        let content =
            fs::read_to_string(path).map_err(|e| format!("Failed to read {:?}: {}", path, e))?;
        let mut mode = String::from("unknown");
        let mut seed = 0u64;
        let mut entries = BTreeMap::new();
        let mut in_entries = false;

        for line in content.lines() {
            let t = line.trim();
            if t.starts_with("\"mode\"") {
                if let Some((_, val)) = t.split_once(':') {
                    mode = val.trim().trim_end_matches(',').trim_matches('"').to_string();
                }
            } else if t.starts_with("\"seed\"") {
                if let Some((_, val)) = t.split_once(':') {
                    seed = val.trim().trim_end_matches(',').parse::<u64>().unwrap_or(0);
                }
            } else if t.starts_with("\"entries\"") {
                in_entries = true;
            } else if in_entries {
                if t == "}" || t == "}," {
                    in_entries = false;
                    continue;
                }
                if let Some((k_part, rest)) = t.split_once(':') {
                    let key = k_part.trim().trim_matches('"').to_string();
                    let score = extract_json_number(rest, "\"score\"")
                        .ok_or_else(|| format!("Missing score for {}", key))?;
                    let hash = extract_json_string(rest, "\"hash\"")
                        .ok_or_else(|| format!("Missing hash for {}", key))?;
                    let cand_ms = extract_json_number(rest, "\"cand_ms\"");
                    let std_ms = extract_json_number(rest, "\"std_ms\"");
                    let rand = extract_json_number(rest, "\"rand\"");
                    let cycles = extract_json_number(rest, "\"cycles\"");
                    let dists = extract_json_object(rest, "\"dists\"");
                    entries.insert(key, ScoreEntry { score, hash, cand_ms, std_ms, rand, cycles, dists });
                }
            }
        }

        Ok(Self {
            mode,
            seed,
            entries,
        })
    }
}

fn extract_json_number(s: &str, field: &str) -> Option<f64> {
    let idx = s.find(field)?;
    let after = &s[idx + field.len()..];
    let after_colon = after.split_once(':')?.1.trim();
    let num_str: String = after_colon
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == 'e' || *c == 'E' || *c == '+')
        .collect();
    num_str.parse::<f64>().ok()
}

fn extract_json_object(s: &str, field: &str) -> Option<String> {
    let idx = s.find(field)?;
    let after = &s[idx + field.len()..];
    let start = after.find('{')?;
    let mut depth = 0usize;
    for (i, c) in after[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(after[start..start + i + 1].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_json_string(s: &str, field: &str) -> Option<String> {
    let idx = s.find(field)?;
    let after = &s[idx + field.len()..];
    let after_colon = after.split_once(':')?.1.trim();
    let start = after_colon.find('"')? + 1;
    let rest = &after_colon[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Enforces the `fastSort` acceptance rule:
/// - At least ONE `(type, input_size, mem_budget)` triplet must improve by >= `min_improvement`.
/// - ZERO triplets may regress by > `max_regression`.
/// - ZERO modified triplets may regress on `uniform_random` alone by > `max_rand_regression`
///   (a shortcut for structured inputs must not be paid for by unstructured data).
/// - Baseline and candidate must come from the same suite (`mode`) and seed fingerprint.
pub fn compare_scorecards(
    baseline: &Scorecard,
    candidate: &Scorecard,
    min_improvement: f64,
    max_regression: f64,
    max_rand_regression: f64,
) -> Result<(), String> {
    if baseline.mode != candidate.mode || baseline.seed != candidate.seed {
        return Err(format!(
            "REJECTED: baseline was measured with a different suite or seed (baseline mode={} seed id={:08x}, candidate mode={} seed id={:08x}). Maintainers: run the `Rescore Leaderboard` workflow.",
            baseline.mode, baseline.seed, candidate.mode, candidate.seed
        ));
    }
    println!("| Target | Baseline | Candidate | Delta | Status |");
    println!("| :--- | ---: | ---: | ---: | :--- |");

    let mut improved_count = 0usize;
    let mut regressed = Vec::new();
    let mut missing = Vec::new();

    for (key, base_entry) in &baseline.entries {
        match candidate.entries.get(key) {
            None => {
                missing.push(key.clone());
                println!("| `{}` | {:.4} | MISSING | - | FAIL |", key, base_entry.score);
            }
            Some(cand_entry) => {
                if base_entry.hash == cand_entry.hash {
                    println!(
                        "| `{}` | {:.4} | {:.4} | 0.00% | CACHED (untouched) |",
                        key, base_entry.score, cand_entry.score
                    );
                    continue;
                }
                let relative_gain = (base_entry.score - cand_entry.score) / base_entry.score;
                let rand_regress = match (base_entry.rand, cand_entry.rand) {
                    (Some(b), Some(c)) if b > 0.0 => (c - b) / b,
                    _ => 0.0,
                };
                let status = if rand_regress > max_rand_regression {
                    regressed.push(format!(
                        "{} regressed on uniform_random by {:.2}% ({:.4} -> {:.4} cost ratio vs std)",
                        key,
                        rand_regress * 100.0,
                        base_entry.rand.unwrap_or(0.0),
                        cand_entry.rand.unwrap_or(0.0)
                    ));
                    "REGRESSED (uniform_random)"
                } else if relative_gain >= min_improvement {
                    improved_count += 1;
                    "IMPROVED"
                } else if relative_gain < -max_regression {
                    regressed.push(format!(
                        "{} regressed by {:.2}% ({:.4} -> {:.4})",
                        key,
                        -relative_gain * 100.0,
                        base_entry.score,
                        cand_entry.score
                    ));
                    "REGRESSED"
                } else {
                    "UNCHANGED"
                };

                println!(
                    "| `{}` | {:.4} | {:.4} | {:+.2}% | {} |",
                    key,
                    base_entry.score,
                    cand_entry.score,
                    relative_gain * 100.0,
                    status
                );
            }
        }
    }

    // Brand-new targets present in candidate but not yet in baseline establish the initial frontier.
    for (key, cand_entry) in &candidate.entries {
        if !baseline.entries.contains_key(key) {
            improved_count += 1;
            println!(
                "| `{}` | (new) | {:.4} | NEW | ACCEPTED (new target) |",
                key, cand_entry.score
            );
        }
    }

    println!();
    if !missing.is_empty() {
        return Err(format!("REJECTED: missing targets: {:?}", missing));
    }
    if !regressed.is_empty() {
        return Err(format!(
            "REJECTED: performance regression detected:\n  - {}",
            regressed.join("\n  - ")
        ));
    }
    if improved_count == 0 {
        return Err(format!(
            "REJECTED: no modified target improved by >= {:.2}%",
            min_improvement * 100.0
        ));
    }

    println!(
        "ACCEPTED: {} target(s) improved by >= {:.2}% with 0 regressions.",
        improved_count,
        min_improvement * 100.0
    );
    Ok(())
}

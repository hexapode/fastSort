mod allocator;
mod bench;
mod distributions;
mod lint;
mod scorecard;
mod verify;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn print_usage() {
    eprintln!("fastSort benchcoding harness — isolated 144-triplet (type, input_size, mem_budget) matrix");
    eprintln!();
    eprintln!("Usage:");
    eprintln!("  harness lint");
    eprintln!("  harness verify [--seed N] [--baseline PATH] [--filter SUBSTR]");
    eprintln!("  harness bench  [--seed N] [--baseline PATH] [--include-100m] [--include-1g] [--include-10g] [--include-100g] [--filter SUBSTR] [--out PATH]");
    eprintln!("  harness exec   --target <type>_<input>_<mem> [--seed N] [--dist NAME] [--mode std]");
    eprintln!("  harness dists  (prints the distribution suite, weights and speedup cap as JSON)");
    eprintln!("  harness seed-id --seed N  (prints the public fingerprint of a seed)");
    eprintln!("  harness hash   --target <type>_<input>_<mem>");
    eprintln!("  harness compare <baseline.json> <candidate.json> [--min-gain 0.01] [--max-regress 0.005] [--max-rand-regress X]");
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        return ExitCode::FAILURE;
    }

    let root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    match args[1].as_str() {
        "lint" => match lint::run_lint(&root) {
            Ok(n) => {
                println!(
                    "LINT OK: all {} isolated algo files pass anti-cheat, portability, and isolation checks.",
                    n
                );
                ExitCode::SUCCESS
            }
            Err(errs) => {
                eprintln!("LINT FAILED ({} issue(s)):", errs.len());
                for e in errs {
                    eprintln!("  - {}", e);
                }
                ExitCode::FAILURE
            }
        },
        "verify" => {
            let seed = parse_u64_flag(&args, "--seed").unwrap_or(42);
            let filter = parse_str_flag(&args, "--filter");
            let baseline = match parse_str_flag(&args, "--baseline") {
                Some(p) => match scorecard::Scorecard::read_from_file(&PathBuf::from(p)) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        eprintln!("Error: {}", e);
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };

            match verify::run_verify(&root, seed, baseline.as_ref(), filter.as_deref()) {
                Ok((verified, skipped)) => {
                    println!(
                        "VERIFY OK: {} triplet(s) verified, {} skipped (unchanged hash) (seed id={:08x}).",
                        verified, skipped, distributions::seed_fingerprint(seed)
                    );
                    ExitCode::SUCCESS
                }
                Err(errs) => {
                    eprintln!("VERIFY FAILED ({} failure(s)):", errs.len());
                    for e in errs {
                        eprintln!("  - {}", e);
                    }
                    ExitCode::FAILURE
                }
            }
        }
        "bench" => {
            let seed = parse_u64_flag(&args, "--seed").unwrap_or(42);
            let include_100m = args.iter().any(|a| a == "--include-100m");
            let include_1g = args.iter().any(|a| a == "--include-1g");
            let include_10g = args.iter().any(|a| a == "--include-10g");
            let include_100g = args.iter().any(|a| a == "--include-100g");
            let filter = parse_str_flag(&args, "--filter");
            let out_path = parse_str_flag(&args, "--out");
            let baseline = match parse_str_flag(&args, "--baseline") {
                Some(p) => match scorecard::Scorecard::read_from_file(&PathBuf::from(p)) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        eprintln!("Error: {}", e);
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };

            let card = match bench::run_native_bench(bench::BenchOptions {
                repo_root: &root,
                seed,
                include_100m,
                include_1g,
                include_10g,
                include_100g,
                filter: filter.as_deref(),
                baseline: baseline.as_ref(),
                verbose: args.iter().any(|a| a == "--verbose"),
            }) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Error: {}", e);
                    return ExitCode::FAILURE;
                }
            };

            if let Some(path) = out_path {
                if let Err(e) = card.write_to_file(&PathBuf::from(&path)) {
                    eprintln!("Error: {}", e);
                    return ExitCode::FAILURE;
                }
                println!("Wrote scorecard to {}", path);
            }
            ExitCode::SUCCESS
        }
        "exec" => {
            let Some(target) = parse_str_flag(&args, "--target") else {
                eprintln!("Missing --target <type>_<input>_<mem>");
                return ExitCode::FAILURE;
            };
            let seed = parse_u64_flag(&args, "--seed").unwrap_or(42);
            let std_mode = parse_str_flag(&args, "--mode").as_deref() == Some("std");
            let only_dist = match parse_str_flag(&args, "--dist") {
                Some(name) => match distributions::Distribution::from_name(&name) {
                    Some(d) => Some(d),
                    None => {
                        eprintln!("Unknown distribution `{}` (see `harness dists`)", name);
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };
            match bench::run_exec_single(&target, seed, std_mode, only_dist) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Error: {}", e);
                    ExitCode::FAILURE
                }
            }
        }
        "dists" => {
            let items: Vec<String> = distributions::Distribution::ALL
                .iter()
                .map(|d| format!("{{\"name\": \"{}\", \"weight\": {}}}", d.name(), d.weight()))
                .collect();
            println!(
                "{{\"suite\": \"v2\", \"speedup_cap\": {}, \"dists\": [{}]}}",
                distributions::SPEEDUP_CAP,
                items.join(", ")
            );
            ExitCode::SUCCESS
        }
        "seed-id" => {
            let seed = parse_u64_flag(&args, "--seed").unwrap_or(42);
            println!("{}", distributions::seed_fingerprint(seed));
            ExitCode::SUCCESS
        }
        "hash" => {
            let Some(target) = parse_str_flag(&args, "--target") else {
                eprintln!("Missing --target <type>_<input>_<mem>");
                return ExitCode::FAILURE;
            };
            match scorecard::hash_algo_file(&root, &target) {
                Ok(h) => {
                    println!("{}", h);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    return ExitCode::FAILURE;
                }
            }
        }
        "compare" => {
            if args.len() < 4 {
                print_usage();
                return ExitCode::FAILURE;
            }
            let min_gain = parse_f64_flag(&args, "--min-gain").unwrap_or(0.01);
            let max_regress = parse_f64_flag(&args, "--max-regress").unwrap_or(0.005);
            let max_rand_regress = parse_f64_flag(&args, "--max-rand-regress").unwrap_or(max_regress);

            let base = match scorecard::Scorecard::read_from_file(&PathBuf::from(&args[2])) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Error: {}", e);
                    return ExitCode::FAILURE;
                }
            };
            let cand = match scorecard::Scorecard::read_from_file(&PathBuf::from(&args[3])) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Error: {}", e);
                    return ExitCode::FAILURE;
                }
            };

            match scorecard::compare_scorecards(&base, &cand, min_gain, max_regress, max_rand_regress) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{}", e);
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn parse_str_flag(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

fn parse_u64_flag(args: &[String], flag: &str) -> Option<u64> {
    parse_str_flag(args, flag).and_then(|v| v.parse::<u64>().ok())
}

fn parse_f64_flag(args: &[String], flag: &str) -> Option<f64> {
    parse_str_flag(args, flag).and_then(|v| v.parse::<f64>().ok())
}

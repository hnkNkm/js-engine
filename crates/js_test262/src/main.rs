#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::{env, fs, process};

use js_test262::{format_report_json, format_report_text, run_suite, RunConfig};

fn print_usage() {
    println!("Usage: js_test262 [options] <test-file-or-dir>");
    println!("  --filter <pattern>       Only run test paths containing <pattern>");
    println!("  --skip-feature <name>    Skip tests declaring <name> (repeatable)");
    println!("  --limit <n>              Run at most <n> tests");
    println!("  --max-fuel <n>           Per-test VM fuel limit (default: 2000000)");
    println!("  --harness-dir <path>     Explicit path to test262 harness/ directory");
    println!("  --json <path>            Write summary JSON report to <path>");
    println!("  -h, --help               Show this help");
}

fn main() {
    let mut args = env::args().skip(1);
    let mut target: Option<PathBuf> = None;
    let mut config = RunConfig::default();
    let mut json_out: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--filter" => {
                let val = args.next().unwrap_or_else(|| {
                    eprintln!("error: missing value for --filter");
                    process::exit(2);
                });
                config.filter = Some(val);
            }
            "--skip-feature" => {
                let val = args.next().unwrap_or_else(|| {
                    eprintln!("error: missing value for --skip-feature");
                    process::exit(2);
                });
                config.skip_features.push(val);
            }
            "--limit" => {
                let raw = args.next().unwrap_or_else(|| {
                    eprintln!("error: missing value for --limit");
                    process::exit(2);
                });
                let val = raw.parse::<usize>().unwrap_or_else(|_| {
                    eprintln!("error: invalid --limit value: {raw}");
                    process::exit(2);
                });
                config.limit = Some(val);
            }
            "--max-fuel" => {
                let raw = args.next().unwrap_or_else(|| {
                    eprintln!("error: missing value for --max-fuel");
                    process::exit(2);
                });
                let val = raw.parse::<u64>().unwrap_or_else(|_| {
                    eprintln!("error: invalid --max-fuel value: {raw}");
                    process::exit(2);
                });
                config.max_fuel = val;
            }
            "--harness-dir" => {
                let val = args.next().unwrap_or_else(|| {
                    eprintln!("error: missing value for --harness-dir");
                    process::exit(2);
                });
                config.harness_dir = Some(PathBuf::from(val));
            }
            "--json" => {
                let val = args.next().unwrap_or_else(|| {
                    eprintln!("error: missing value for --json");
                    process::exit(2);
                });
                json_out = Some(PathBuf::from(val));
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown option: {other}");
                print_usage();
                process::exit(2);
            }
            path => {
                if target.is_some() {
                    eprintln!("error: unexpected extra path argument: {path}");
                    process::exit(2);
                }
                target = Some(PathBuf::from(path));
            }
        }
    }

    let Some(root) = target else {
        print_usage();
        process::exit(2);
    };
    if !root.exists() {
        eprintln!("error: path does not exist: {}", root.display());
        process::exit(1);
    }

    let report = run_suite(&root, &config);
    print!("{}", format_report_text(&report));

    if let Some(json_path) = json_out {
        if let Err(e) = fs::write(&json_path, format_report_json(&report)) {
            eprintln!("error writing JSON report {}: {e}", json_path.display());
            process::exit(1);
        }
    }

    let code = report.exit_code();
    if code != 0 {
        process::exit(code);
    }
}

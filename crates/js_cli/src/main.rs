#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, process};

use js_vm::{HostHooks, RealmId, Runtime};

struct CliHostHooks;

impl HostHooks for CliHostHooks {
    fn console_log(&mut self, line: &str) {
        println!("{line}");
    }

    fn now_millis(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }

    fn load_module(&mut self, referrer: &str, specifier: &str) -> Result<(String, String), String> {
        let candidate = if referrer.is_empty() {
            PathBuf::from(specifier)
        } else if let Some(parent) = Path::new(referrer).parent() {
            parent.join(specifier)
        } else {
            PathBuf::from(specifier)
        };
        let canonical = fs::canonicalize(&candidate)
            .map_err(|e| format!("cannot resolve module {specifier:?} from {referrer:?}: {e}"))?;
        let source = fs::read_to_string(&canonical)
            .map_err(|e| format!("cannot read module {}: {e}", canonical.display()))?;
        Ok((canonical.to_string_lossy().into_owned(), source))
    }
}

struct CliArgs {
    eval: Option<String>,
    file: Option<String>,
    module: bool,
    dump_bc: bool,
    stress_gc: bool,
    gc_stats: bool,
    max_fuel: Option<u64>,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut args = env::args().skip(1);
    let mut parsed = CliArgs {
        eval: None,
        file: None,
        module: false,
        dump_bc: false,
        stress_gc: false,
        gc_stats: false,
        max_fuel: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-e" | "--eval" => {
                let code = args.next().ok_or("missing argument after -e/--eval")?;
                parsed.eval = Some(code);
            }
            "--module" => parsed.module = true,
            "--dump-bc" => parsed.dump_bc = true,
            "--stress-gc" => parsed.stress_gc = true,
            "--gc-stats" => parsed.gc_stats = true,
            "--max-fuel" => {
                let raw = args.next().ok_or("missing argument after --max-fuel")?;
                let val = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --max-fuel value: {raw}"))?;
                parsed.max_fuel = Some(val);
            }
            "-h" | "--help" => {
                print_usage();
                process::exit(0);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            path => {
                if parsed.file.is_some() {
                    return Err(format!("unexpected extra argument: {path}"));
                }
                parsed.file = Some(path.to_string());
            }
        }
    }
    Ok(parsed)
}

fn print_usage() {
    println!("Usage: js_cli [options] [script.js|module.mjs]");
    println!("  -e, --eval <code>    Evaluate inline JavaScript source");
    println!("  --module             Execute input as an ES module (auto for .mjs)");
    println!("  --dump-bc            Print disassembled 32-bit register bytecode");
    println!("  --stress-gc          Trigger full GC before allocations");
    println!("  --gc-stats           Print heap/GC/IC statistics on exit");
    println!("  --max-fuel <n>       Set execution step limit (infinite loop guard)");
    println!("  -h, --help           Show this help");
}

fn print_gc_stats(rt: &Runtime) {
    eprintln!(
        "[gc-stats] live={} gc_cycles={} ic_hits={} ic_misses={}",
        rt.heap.total_live_allocations(),
        rt.heap.gc_collections,
        rt.heap.ic_hits,
        rt.heap.ic_misses
    );
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("error: {msg}");
            print_usage();
            process::exit(2);
        }
    };

    let mut rt = Runtime::new(Box::new(CliHostHooks));
    rt.set_stress_gc(args.stress_gc);
    if let Some(fuel) = args.max_fuel {
        rt.set_max_fuel(fuel);
    }
    let realm = rt.default_realm();

    if let Some(code) = args.eval {
        if args.module {
            run_module(&mut rt, realm, "<eval>", &code, args.dump_bc);
        } else {
            run_once(&mut rt, realm, &code, args.dump_bc);
        }
        if args.gc_stats {
            print_gc_stats(&rt);
        }
        return;
    }

    if let Some(path) = args.file {
        let is_module = args.module || path.ends_with(".mjs");
        let source = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error reading {path}: {e}");
                process::exit(1);
            }
        };
        if is_module {
            let canonical = fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(path);
            run_module(&mut rt, realm, &canonical, &source, args.dump_bc);
        } else {
            run_once(&mut rt, realm, &source, args.dump_bc);
        }
        if args.gc_stats {
            print_gc_stats(&rt);
        }
        return;
    }

    // Interactive line REPL
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut line = String::new();
    loop {
        let _ = write!(stdout, "js> ");
        let _ = stdout.flush();
        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let chunk = match rt.compile(trimmed, args.dump_bc) {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("{e}");
                        continue;
                    }
                };
                if args.dump_bc {
                    if let Some(bc) = rt.last_disasm.take() {
                        print!("{bc}");
                    }
                }
                match rt.execute_chunk(realm, chunk) {
                    Ok(val) => {
                        if let Err(e) = rt.drain_microtasks(realm) {
                            eprintln!("{}", rt.format_error(&e));
                        } else if !val.is_undefined() {
                            println!("{}", rt.format_value(val));
                        }
                    }
                    Err(e) => {
                        eprintln!("{}", rt.format_error(&e));
                    }
                }
            }
            Err(e) => {
                eprintln!("stdin error: {e}");
                break;
            }
        }
    }
    if args.gc_stats {
        print_gc_stats(&rt);
    }
}

fn run_once(rt: &mut Runtime, realm: RealmId, source: &str, dump_bc: bool) {
    let chunk = match rt.compile(source, dump_bc) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            process::exit(1);
        }
    };
    if dump_bc {
        if let Some(bc) = rt.last_disasm.take() {
            print!("{bc}");
        }
    }
    if let Err(e) = rt.execute_chunk(realm, chunk) {
        eprintln!("{}", rt.format_error(&e));
        process::exit(1);
    }
    if let Err(e) = rt.drain_microtasks(realm) {
        eprintln!("{}", rt.format_error(&e));
        process::exit(1);
    }
}

fn run_module(rt: &mut Runtime, realm: RealmId, entry_id: &str, source: &str, dump_bc: bool) {
    let res = rt.eval_module(realm, "", entry_id, Some(source), dump_bc);
    if dump_bc {
        if let Some(bc) = rt.last_disasm.take() {
            print!("{bc}");
        }
    }
    if let Err(e) = res {
        eprintln!("{}", rt.format_error(&e));
        process::exit(1);
    }
    if let Err(e) = rt.drain_microtasks(realm) {
        eprintln!("{}", rt.format_error(&e));
        process::exit(1);
    }
}

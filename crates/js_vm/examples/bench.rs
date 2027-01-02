#![forbid(unsafe_code)]

use std::env;
use std::process;
use std::time::Instant;

use js_vm::{BufferHostHooks, Runtime};

struct BenchCase {
    name: &'static str,
    iterations: u64,
    source: String,
    expected: f64,
}

fn fib(n: u64) -> f64 {
    let (mut a, mut b) = (0u64, 1u64);
    for _ in 0..n {
        let next = a + b;
        a = b;
        b = next;
    }
    a as f64
}

fn make_cases(quick: bool) -> Vec<BenchCase> {
    let numeric_n: u64 = if quick { 1_000_000 } else { 10_000_000 };
    let fib_n: u64 = if quick { 24 } else { 30 };
    let object_n: u64 = if quick { 500_000 } else { 5_000_000 };
    let array_n: u64 = if quick { 500_000 } else { 5_000_000 };
    let call_n: u64 = if quick { 500_000 } else { 5_000_000 };
    let concat_n: u64 = if quick { 2_000 } else { 20_000 };
    let map_n: u64 = if quick { 10_000 } else { 100_000 };
    let regexp_n: u64 = if quick { 20_000 } else { 200_000 };

    vec![
        BenchCase {
            name: "numeric_loop",
            iterations: numeric_n,
            source: format!(
                "let s = 0; for (let i = 0; i < {numeric_n}; i++) {{ s += i; }} s;"
            ),
            expected: numeric_n as f64 * (numeric_n as f64 - 1.0) / 2.0,
        },
        BenchCase {
            name: "recursive_fib",
            iterations: 1,
            source: format!(
                "function fib(n) {{ return n < 2 ? n : fib(n - 1) + fib(n - 2); }} fib({fib_n});"
            ),
            expected: fib(fib_n),
        },
        BenchCase {
            name: "object_prop",
            iterations: object_n,
            source: format!(
                "const o = {{ x: 1 }}; let s = 0; for (let i = 0; i < {object_n}; i++) {{ o.x = i; s += o.x; }} s;"
            ),
            expected: object_n as f64 * (object_n as f64 - 1.0) / 2.0,
        },
        BenchCase {
            name: "array_index",
            iterations: array_n,
            source: format!(
                "const a = []; for (let i = 0; i < 100; i++) a.push(i); let s = 0; for (let i = 0; i < {array_n}; i++) {{ s += a[i % 100]; }} s;"
            ),
            expected: (array_n / 100) as f64 * 4950.0,
        },
        BenchCase {
            name: "function_call",
            iterations: call_n,
            source: format!(
                "function inc(x) {{ return x + 1; }} let s = 0; for (let i = 0; i < {call_n}; i++) {{ s = inc(s); }} s;"
            ),
            expected: call_n as f64,
        },
        BenchCase {
            name: "string_concat",
            iterations: concat_n,
            source: format!(
                "let s = ''; for (let i = 0; i < {concat_n}; i++) {{ s += 'ab'; }} s.length;"
            ),
            expected: concat_n as f64 * 2.0,
        },
        BenchCase {
            name: "array_map_reduce",
            iterations: map_n,
            source: format!(
                "const n = {map_n}; const a = new Array(n); for (let i = 0; i < n; i++) a[i] = i; a.map(x => x * 2).reduce((acc, v) => acc + v, 0);"
            ),
            expected: map_n as f64 * (map_n as f64 - 1.0),
        },
        BenchCase {
            name: "regexp_exec",
            iterations: regexp_n,
            source: format!(
                "const re = /(\\d+)-(\\d+)/; let n = 0; for (let i = 0; i < {regexp_n}; i++) {{ const m = re.exec('abc 123-456 xyz'); if (m !== null && m[1] === '123' && m[2] === '456') n++; }} n;"
            ),
            expected: regexp_n as f64,
        },
    ]
}

fn main() {
    let quick = env::args()
        .skip(1)
        .any(|arg| arg == "quick" || arg == "--quick");
    let cases = make_cases(quick);

    println!("js_vm benchmark ({})", if quick { "quick" } else { "full" });
    println!(
        "{:<18} {:>12} {:>10} {:>12} {:>14}",
        "benchmark", "iterations", "time_ms", "ns/iter", "iter/s"
    );

    for case in cases {
        let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
        rt.set_max_fuel(0);
        let realm = rt.default_realm();

        let start = Instant::now();
        let result = rt.eval_script(realm, &case.source, false);
        let elapsed = start.elapsed();

        let value = match result {
            Ok(value) => value,
            Err(err) => {
                eprintln!(
                    "benchmark `{}` failed: {}",
                    case.name,
                    rt.format_error(&err)
                );
                process::exit(1);
            }
        };
        let actual = match value.as_number() {
            Some(number) => number,
            None => {
                eprintln!(
                    "benchmark `{}` returned a non-number: {}",
                    case.name,
                    rt.format_value(value)
                );
                process::exit(1);
            }
        };
        if (actual - case.expected).abs() > 1e-6 {
            eprintln!(
                "benchmark `{}` returned {actual}, expected {}",
                case.name, case.expected
            );
            process::exit(1);
        }

        let seconds = elapsed.as_secs_f64();
        let millis = seconds * 1000.0;
        let ns_per_iter = elapsed.as_nanos() as f64 / case.iterations as f64;
        let iters_per_sec = case.iterations as f64 / seconds;
        println!(
            "{:<18} {:>12} {:>10.2} {:>12.1} {:>14.0}",
            case.name, case.iterations, millis, ns_per_iter, iters_per_sec
        );
    }
}

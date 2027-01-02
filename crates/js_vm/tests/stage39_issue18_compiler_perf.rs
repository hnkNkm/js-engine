use std::fmt::Write as _;
use std::time::{Duration, Instant};

use js_bytecode::Constant;
use js_vm::{BufferHostHooks, RealmId, Runtime};

fn make_rt(stress_gc: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    rt
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.format_value(val)
}

#[test]
fn duplicate_constants_dedup_and_preserve_order() {
    let mut rt = make_rt(false);
    let src = r#"
        (function() {
            return [
                0.5, 0.5, 1.5, 1.5, "dup", "dup",
                123456789, 123456789, 42n, 42n,
                1e400, 1e400, 0.0, -0.0, 0
            ];
        })()
    "#;
    let chunk = rt.compile(src, false).expect("compile failed");
    let proto = chunk
        .protos
        .iter()
        .enumerate()
        .find(|(idx, _)| *idx as u32 != chunk.entry_proto)
        .map(|(_, proto)| proto)
        .expect("expected function proto");
    assert_eq!(proto.constants.len(), 7, "{:?}", proto.constants);
    assert!(matches!(
        proto.constants[0],
        Constant::Float(v) if v.to_bits() == 0.5f64.to_bits()
    ));
    assert!(matches!(
        proto.constants[1],
        Constant::Float(v) if v.to_bits() == 1.5f64.to_bits()
    ));
    assert!(matches!(proto.constants[2], Constant::Atom(_)));
    assert!(matches!(proto.constants[3], Constant::Int(123456789)));
    assert!(matches!(proto.constants[4], Constant::BigInt(_)));
    assert!(matches!(
        proto.constants[5],
        Constant::Float(v) if v.is_infinite() && v > 0.0
    ));
    assert!(matches!(
        proto.constants[6],
        Constant::Float(v) if v.to_bits() == 0.0f64.to_bits()
    ));

    let realm = rt.default_realm();
    let val = rt.execute_chunk(realm, chunk).expect("execute failed");
    let out = rt.format_value(val);
    assert_eq!(
        out,
        "0.5,0.5,1.5,1.5,dup,dup,123456789,123456789,42,42,Infinity,Infinity,0,0,0"
    );
}

#[test]
fn local_lookup_semantics_with_shadowing_and_closures() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            function outer(a) {
                var x = 1;
                let y = 2;
                {
                    let x = 10;
                    const y = 20;
                    var z = 30;
                    out.push("inner:" + x + ":" + y + ":" + z);
                }
                out.push("outer:" + x + ":" + y + ":" + z);
                try {
                    throw 3;
                } catch (e) {
                    let x = 40;
                    out.push("catch:" + e + ":" + x);
                }
                out.push("aftercatch:" + x);
                const [p, { q: r }] = [5, { q: 6 }];
                out.push("destr:" + p + ":" + r);
                function inner(b = a, c = b + x) {
                    return b + c + a;
                }
                out.push("innerfn:" + inner());
                const named = function self(n) {
                    return n <= 0 ? x : n + self(n - 1);
                };
                out.push("named:" + named(2));
                var closures = [];
                for (let i = 0; i < 3; i++) {
                    let local = i * 10;
                    closures.push(() => local + x);
                }
                out.push("closures:" + closures.map((f) => f()).join(","));
                let shadow = "top";
                {
                    let shadow = "block";
                    out.push("shadow:" + shadow);
                }
                out.push("shadow2:" + shadow);
                return "ret:" + arguments.length + ":" + a;
            }
            out.push(outer(7, 8));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "inner:10:20:30|outer:1:2:30|catch:3:40|aftercatch:1|destr:5:6|innerfn:22|named:4|closures:1,11,21|shadow:block|shadow2:top|ret:2:7",
            "stress_gc={stress_gc}"
        );
    }
}

fn synthetic_function_source(local_count: usize, passes: usize) -> String {
    let mut src = String::with_capacity(local_count * 64 + passes * local_count * 16);
    src.push_str("(function(){\n");
    for i in 0..local_count {
        writeln!(src, "var v{i}={};", 1_000_000 + i).unwrap();
    }
    src.push_str("var total = 0;\n");
    for _ in 0..passes {
        src.push_str("total += ");
        for i in 0..local_count {
            if i > 0 {
                src.push('+');
            }
            write!(src, "v{i}").unwrap();
        }
        src.push_str(";\n");
    }
    src.push_str("return total;\n})()");
    src
}

#[test]
fn large_synthetic_function_compiles_fast_and_correctly() {
    let local_count = 20_000usize;
    let passes = 16usize;
    let src = synthetic_function_source(local_count, passes);
    assert!(src.len() > 2_000_000, "source size was {}", src.len());

    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let compile_start = Instant::now();
    let chunk = rt
        .compile(&src, false)
        .unwrap_or_else(|e| panic!("compile failed: {e}"));
    let compile_elapsed = compile_start.elapsed();

    let expected: usize = passes * (0..local_count).map(|i| 1_000_000 + i).sum::<usize>();

    let exec_start = Instant::now();
    let val = rt.execute_chunk(realm, chunk).expect("execute failed");
    let exec_elapsed = exec_start.elapsed();
    eprintln!(
        "synthetic function: source={} bytes, compile={:?}, execute={:?}, expected={expected}",
        src.len(),
        compile_elapsed,
        exec_elapsed
    );

    assert!(
        compile_elapsed < Duration::from_secs(5),
        "synthetic compile took {compile_elapsed:?} (expected < 5s)"
    );
    assert_eq!(rt.format_value(val), expected.to_string());
}

use js_vm::{BufferHostHooks, RealmId, Runtime, VmError};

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

fn compile_source(rt: &mut Runtime, src: &str) -> (u16, String) {
    let chunk = rt
        .compile(src, true)
        .unwrap_or_else(|e| panic!("compile failed: {e} for {src}"));
    let disasm = rt.last_disasm.clone().unwrap_or_default();
    let proto = chunk
        .protos
        .iter()
        .find(|p| !p.exception_handlers.is_empty())
        .expect("expected a proto with exception handlers");
    (proto.max_regs, disasm)
}

#[test]
fn sequential_try_catch_260_compiles_and_runs() {
    let mut blocks = String::new();
    for i in 0..260 {
        blocks.push_str(&format!("try {{ throw {i}; }} catch (e) {{ sum += e; }}"));
    }
    let src = format!("function f() {{ let sum = 0; {blocks} return sum; }} f();");
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    assert_eq!(eval_string(&mut rt, realm, &src), "33670");
}

#[test]
fn sequential_try_finally_260_compiles_and_runs() {
    let mut blocks = String::new();
    for i in 0..260 {
        blocks.push_str(&format!("try {{ sum += {i}; }} finally {{ count += 1; }}"));
    }
    let src = format!(
        "function f() {{ let sum = 0; let count = 0; {blocks} return sum + ':' + count; }} f();"
    );
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    assert_eq!(eval_string(&mut rt, realm, &src), "33670:260");
}

#[test]
fn sequential_try_catch_finally_130_compiles_and_runs() {
    let mut blocks = String::new();
    for i in 0..130 {
        if i % 2 == 0 {
            blocks.push_str(&format!(
                "try {{ throw {i}; }} catch (e) {{ caught += e; }} finally {{ count += 1; }}"
            ));
        } else {
            blocks.push_str(&format!(
                "try {{ sum += {i}; }} catch (e) {{ caught += e; }} finally {{ count += 1; }}"
            ));
        }
    }
    let src = format!(
        "function f() {{ let sum = 0; let caught = 0; let count = 0; {blocks} return sum + ':' + caught + ':' + count; }} f();"
    );
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    assert_eq!(eval_string(&mut rt, realm, &src), "4225:4160:130");
}

#[test]
fn try_catch_finally_semantics() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            try { throw 42; } catch (e) { out.push("caught:" + e); }
            let log = [];
            try { log.push("try"); throw "boom"; } catch (e) { log.push("catch:" + e); } finally { log.push("finally"); }
            out.push(log.join(","));
            log = [];
            try {
                try { throw "a"; } catch (e) { log.push("c:" + e); throw "b"; } finally { log.push("f"); }
            } catch (e) { log.push("outer:" + e); }
            out.push(log.join(","));
            function r1() { try { return 1; } finally { return 2; } }
            function r2() { try { return 1; } finally { log.push("fin"); } }
            out.push("r1=" + r1() + ",r2=" + r2());
            function r3() { try { throw 1; } finally { throw 3; } }
            try { r3(); } catch (e) { out.push("r3=" + e); }
            out.push(log.join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out, "caught:42|try,catch:boom,finally|c:a,f,outer:b|r1=2,r2=1|r3=3|c:a,f,outer:b,fin",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn nested_try_catch_finally_closures_and_destructuring() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const fns = [];
            for (let i = 0; i < 4; i++) {
                try {
                    throw { v: i, arr: [i, i + 10] };
                } catch (e) {
                    let { v, arr: [a, b] } = e;
                    fns.push(() => v + ":" + a + ":" + b);
                    let sibling = i * 2;
                    fns.push(() => sibling);
                }
                let after = i + 100;
                fns.push(() => after);
            }
            out.push(fns.map(f => f()).join("|"));
            const tf = [];
            try {
                try {
                    let a = 7;
                    tf.push(() => a);
                    throw 9;
                } catch (e) {
                    tf.push(() => "e" + e);
                }
            } finally {
                let b = 8;
                tf.push(() => b);
            }
            out.push(tf.map(f => f()).join(","));
            let log = [];
            try {
                try { throw 1; } catch (e) { log.push("inner:" + e); throw 2; } finally { log.push("innerfin"); }
            } catch (e) { log.push("outer:" + e); } finally { log.push("outerfin"); }
            out.push(log.join(","));
            log = [];
            try { throw "x"; } catch (e) {
                try { throw "y"; } catch (e2) { log.push(e + e2); } finally { log.push("f2"); }
                log.push("after:" + e);
            } finally { log.push("f1"); }
            out.push(log.join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "0:0:10|0|100|1:1:11|2|101|2:2:12|4|102|3:3:13|6|103|7,e9,8|inner:1,innerfin,outer:2,outerfin|xy,f2,after:x,f1",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn try_in_loops_with_break_continue_and_finally() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            let log = [];
            for (let i = 0; i < 5; i++) {
                try {
                    if (i === 1) continue;
                    if (i === 3) break;
                    log.push("body" + i);
                } finally { log.push("fin" + i); }
            }
            out.push(log.join(","));
            log = [];
            let i = 0;
            while (i < 4) {
                i++;
                try {
                    if (i === 2) continue;
                    if (i === 4) break;
                    log.push("w" + i);
                } catch (e) { log.push("x"); } finally { log.push("wf" + i); }
            }
            out.push(log.join(","));
            log = [];
            outer: for (let a = 0; a < 3; a++) {
                try {
                    try {
                        if (a === 1) break outer;
                        log.push("a" + a);
                    } catch (e) { log.push("e"); } finally { log.push("if" + a); }
                } finally { log.push("of" + a); }
            }
            out.push(log.join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out, "body0,fin0,fin1,body2,fin2,fin3|w1,wf1,wf2,w3,wf3,wf4|a0,if0,of0,if1,of1",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn dump_bc_register_count_does_not_grow_with_try_count() {
    let cases = [
        ("try/catch", "try{}catch(e){}", 1usize, 260usize, 260usize),
        ("try/finally", "try{}finally{}", 1usize, 260usize, 260usize),
        (
            "try/catch/finally",
            "try{}catch(e){}finally{}",
            1usize,
            130usize,
            390usize,
        ),
    ];
    for (name, unit, small, big, big_handlers) in cases {
        let build = |n: usize| format!("(function(){{{}}})();", unit.repeat(n));
        let mut rt = make_rt(false);
        let (small_regs, _) = compile_source(&mut rt, &build(small));
        let mut rt = make_rt(false);
        let (big_regs, disasm) = compile_source(&mut rt, &build(big));
        assert!(small_regs <= 8, "{name}: unexpected base regs {small_regs}");
        assert_eq!(
            big_regs, small_regs,
            "{name}: register count grew with try count; disasm:\n{disasm}"
        );
        assert!(
            disasm.contains(&format!("regs={small_regs},")),
            "{name}: dump-bc header should report constant regs; disasm:\n{disasm}"
        );
        assert!(
            disasm.contains(&format!("eh={big_handlers}")),
            "{name}: expected {big_handlers} handlers; disasm:\n{disasm}"
        );
    }
}

#[test]
fn try_finally_loop_fuel_interrupts_and_recovers() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    rt.set_max_fuel(500);
    let res = rt.eval_script(
        realm,
        "let n = 0; while (true) { try { n++; } finally { n += 0; } }",
        false,
    );
    assert!(
        matches!(res, Err(VmError::Interrupted)),
        "expected fuel interruption, got {res:?}"
    );
    rt.set_max_fuel(0);
    let out = eval_string(
        &mut rt,
        realm,
        "let total = 0; for (let i = 0; i < 50; i++) { try { total += i; } finally { total += 1; } } total;",
    );
    assert_eq!(out, "1275");
}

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

fn function_proto_max_regs(rt: &mut Runtime, src: &str) -> (u16, String) {
    let chunk = rt
        .compile(src, true)
        .unwrap_or_else(|e| panic!("compile failed: {e} for {src}"));
    let disasm = rt.last_disasm.clone().unwrap_or_default();
    let proto = chunk
        .protos
        .iter()
        .enumerate()
        .find(|(idx, _)| *idx as u32 != chunk.entry_proto)
        .map(|(_, proto)| proto)
        .expect("expected a nested function proto");
    (proto.max_regs, disasm)
}

#[test]
fn sequential_forof_forin_switch_260_compile_and_run() {
    let shapes = [
        ("for-of", "for(let x of [1]){}", 260usize),
        ("for-in", "for(let k in {a:1}){}", 260usize),
        ("switch", "switch(1){case 1:break;}", 260usize),
    ];
    for (name, unit, count) in shapes {
        let small_src = format!("(function(){{{unit}return 1;}})();");
        let big_src = format!(
            "(function(){{{unit}return 1;}})();",
            unit = unit.repeat(count)
        );
        let mut rt = make_rt(false);
        let realm = rt.default_realm();
        assert_eq!(eval_string(&mut rt, realm, &big_src), "1", "{name}");
        let (small_regs, _) = function_proto_max_regs(&mut rt, &small_src);
        let (big_regs, disasm) = function_proto_max_regs(&mut rt, &big_src);
        assert!(small_regs <= 16, "{name}: base regs {small_regs}");
        assert_eq!(
            big_regs, small_regs,
            "{name}: register count grew with count; disasm:\n{disasm}"
        );
        assert!(
            disasm.contains(&format!("regs={small_regs},")),
            "{name}: dump-bc header should report constant regs; disasm:\n{disasm}"
        );
    }
}

#[test]
fn nested_loops_switch_try_finally_and_destructuring() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];

            // for-of destructuring with continue/break/finally.
            const log = [];
            for (const [a, b] of [[1, 2], [3, 4], [5, 6]]) {
                try {
                    if (a === 3) continue;
                    if (a === 5) break;
                    log.push(a + ":" + b);
                } finally {
                    log.push("f" + a);
                }
            }
            out.push(log.join(","));

            // for-in with let/var shadowing and break.
            const obj = { a: 1, b: 2, c: 3 };
            const keys = [];
            for (let k in obj) {
                let local = k + obj[k];
                var outer = local;
                keys.push(local);
                if (k === "b") break;
            }
            out.push(keys.join(",") + ":" + outer);

            // Nested switch with fallthrough, default, and lexical closures.
            const sw = [];
            for (const v of [1, 2, 3, 4]) {
                switch (v) {
                    case 1: sw.push("one"); break;
                    case 2: sw.push("two");
                    case 3: sw.push("three"); break;
                    default: sw.push("def");
                }
            }
            out.push(sw.join(","));
            const fns = [];
            switch (2) {
                case 1: { let x = 10; fns.push(() => x); break; }
                case 2: { let x = 20; fns.push(() => x); break; }
                default: fns.push(() => 30);
            }
            out.push(fns.map((f) => f()).join(","));

            // Labeled nested loops with try/finally and continue/break.
            const nested = [];
            outerLoop: for (const x of [1, 2, 3]) {
                for (const y in { p: 1, q: 2 }) {
                    try {
                        if (x === 2 && y === "p") continue outerLoop;
                        if (x === 3) break outerLoop;
                        nested.push(x + y);
                    } finally {
                        nested.push("f" + x + y);
                    }
                }
            }
            out.push(nested.join(","));

            // Iterator close on throw and on break.
            const closeLog = [];
            const iterable = {
                [Symbol.iterator]() {
                    let i = 0;
                    return {
                        next() { return { value: i++, done: i > 3 }; },
                        return() { closeLog.push("return"); return { done: true }; },
                    };
                },
            };
            try {
                for (const x of iterable) {
                    if (x === 1) throw "boom";
                }
            } catch (e) {
                closeLog.push("caught:" + e);
            }
            out.push(closeLog.join(","));
            const closeBreak = [];
            const breakIterable = {
                [Symbol.iterator]() {
                    let i = 0;
                    return {
                        next() { return { value: i++, done: false }; },
                        return() { closeBreak.push("ret"); return { done: true }; },
                    };
                },
            };
            try {
                for (const x of breakIterable) {
                    closeBreak.push("v" + x);
                    break;
                }
            } finally {
                closeBreak.push("fin");
            }
            out.push(closeBreak.join(","));

            // Switch inside try/catch with destructuring assignment in loop.
            const destructured = [];
            for (const item of [{ k: 1, v: "a" }, { k: 2, v: "b" }]) {
                let { k, v } = item;
                switch (k) {
                    case 1:
                        destructured.push(v);
                        continue;
                    case 2:
                        destructured.push(v.toUpperCase());
                        break;
                }
                destructured.push("after" + k);
            }
            out.push(destructured.join(","));

            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "1:2,f1,f3,f5|a1,b2:b2|one,two,three,three,def|20|1p,f1p,1q,f1q,f2p,f3p|return,caught:boom|v0,ret,fin|a,B,after2",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn async_for_await_break_continue_and_finally() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        globalThis.__out = "pending";
        (async () => {
            const out = [];
            const log = [];
            for await (const x of [1, 2, 3]) {
                try {
                    if (x === 2) continue;
                    if (x === 3) break;
                    log.push("v" + x);
                } finally {
                    log.push("f" + x);
                }
            }
            out.push(log.join(","));
            async function* gen() {
                yield 4;
                yield 5;
            }
            const genLog = [];
            for await (const y of gen()) {
                genLog.push("g" + y);
            }
            out.push(genLog.join(","));
            let caught = "";
            try {
                for await (const z of [1, 2]) {
                    if (z === 2) throw "bad";
                }
            } catch (e) {
                caught = e;
            }
            out.push("caught:" + caught);
            globalThis.__out = out.join("|");
        })().catch((e) => {
            globalThis.__out = "ERR:" + e.name + ":" + e.message;
        });
    "#;
    if let Err(e) = rt.eval_script(realm, src, false) {
        panic!("eval failed: {}", rt.format_error(&e));
    }
    rt.drain_microtasks(realm).expect("drain microtasks");
    let out = eval_string(&mut rt, realm, "globalThis.__out");
    assert_eq!(out, "v1,f1,f2,f3|g4,g5|caught:bad");
}

#[test]
fn long_left_associative_chains_evaluate_correctly() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const plus1000 = Array.from({ length: 1000 }, () => "1").join("+");
            out.push(eval(plus1000));
            const or1000 = Array.from({ length: 1000 }, () => "0").join("||") + "||99";
            out.push(eval(or1000));
            const and1000 = Array.from({ length: 1000 }, () => "1").join("&&");
            out.push(eval(and1000));
            const andZero = Array.from({ length: 300 }, () => "1").join("&&") + "&&0";
            out.push(eval(andZero));
            const comma1000 = Array.from({ length: 1000 }, (_, i) => String(i)).join(",");
            out.push(eval(comma1000));
            const plus300 = Array.from({ length: 300 }, () => "1").join("+");
            out.push(eval(plus300));
            const or300 = Array.from({ length: 300 }, () => "0").join("||") + "||99";
            out.push(eval(or300));

            // Mixed operator evaluation order.
            const log = [];
            const t = (v) => { log.push(v); return v; };
            const arith = t(10) - t(3) + t(2) * t(4) / t(2);
            out.push(arith, log.join(","));

            // Logical short-circuit and mixed precedence.
            const log2 = [];
            const r = (v) => { log2.push(v); return v; };
            out.push(r(0) || r(0) || r(5) || r(99), log2.join(","));
            const log3 = [];
            const a = (v) => { log3.push(v); return v; };
            out.push(a(1) && a(2) && a(0) && a(3), log3.join(","));
            const log4 = [];
            const n = (v) => { log4.push(v); return v; };
            out.push(n(null) ?? n(0) ?? n(5), log4.join(","));
            out.push((0 || 1) && (2 || 3) || 4, (1 && 0) || (2 && 3));

            // Comma evaluation order.
            const clog = [];
            const ct = (v) => { clog.push(v); return v; };
            out.push((ct(1), ct(2), ct(3)), clog.join(","));

            // Exception in a right operand stops the chain and is catchable.
            const elog = [];
            function boom(v) {
                elog.push(v);
                if (v === 5) throw "stop";
                return v;
            }
            let caught = "";
            try {
                boom(1) + boom(2) + boom(3) + boom(4) + boom(5) + boom(6);
            } catch (e) {
                caught = e;
            }
            out.push(caught, elog.join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "1000|99|1|0|999|300|99|11|10,3,2,4,2|5|0,0,5|0|1,2,0|0|,0|2|3|3|1,2,3|stop|1,2,3,4,5",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn long_chain_register_stability_and_fuel() {
    let plus = |n: usize| format!("1{}", "+1".repeat(n - 1));
    let or = |n: usize| format!("{}99", "0||".repeat(n));
    let comma = |n: usize| vec!["1"; n].join(",");
    for (name, make) in [
        ("binary", &plus as &dyn Fn(usize) -> String),
        ("logical", &or),
        ("comma", &comma),
    ] {
        let small_src = format!("(function(){{return {};}})();", make(2));
        let big_src = format!("(function(){{return {};}})();", make(1000));
        let mut rt = make_rt(false);
        let (small_regs, _) = function_proto_max_regs(&mut rt, &small_src);
        let (big_regs, disasm) = function_proto_max_regs(&mut rt, &big_src);
        assert!(small_regs <= 8, "{name}: base regs {small_regs}");
        assert_eq!(
            big_regs, small_regs,
            "{name}: register count grew with chain length; disasm:\n{disasm}"
        );
        assert!(
            disasm.contains(&format!("regs={small_regs},")),
            "{name}: dump-bc header should report constant regs; disasm:\n{disasm}"
        );
    }

    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let chain = format!("1{}", "+1".repeat(299));
    let loop_src = format!("while (true) {{ {chain}; }}");
    rt.set_max_fuel(500);
    let res = rt.eval_script(realm, &loop_src, false);
    assert!(
        matches!(res, Err(VmError::Interrupted)),
        "expected fuel interruption, got {res:?}"
    );
    rt.set_max_fuel(0);
    let out = eval_string(
        &mut rt,
        realm,
        &format!("(function(){{ return {chain}; }})();"),
    );
    assert_eq!(out, "300");
}

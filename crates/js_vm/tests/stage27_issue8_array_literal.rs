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

fn compile_with_dump(rt: &mut Runtime, src: &str) -> String {
    rt.compile(src, true)
        .unwrap_or_else(|e| panic!("compile failed: {e} for {src}"));
    rt.last_disasm.clone().unwrap_or_default()
}

fn flat_array(start: usize, len: usize) -> String {
    let elems: Vec<String> = (start..start + len).map(|i| i.to_string()).collect();
    format!("[{}]", elems.join(","))
}

#[test]
fn flat_240_with_19_locals_falls_back_and_runs() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let arr = flat_array(0, 240);
        let src = format!(
            r#"
            function f() {{
                let a=1,b=2,c=3,d=4,e=5,g=6,h=7,i=8,j=9,k=10,l=11,m=12,n=13,o=14,p=15,q=16,r=17,s=18;
                return {arr};
            }}
            const out = f();
            out.length + ":" + out[0] + ":" + out[239];
            "#
        );
        let disasm = compile_with_dump(&mut rt, &src);
        assert!(disasm.contains("NEW_ARRAY"), "missing NEW_ARRAY:\n{disasm}");
        assert!(
            disasm.contains("SPREAD_PUSH"),
            "expected low-register fallback:\n{disasm}"
        );
        assert!(
            !disasm.contains("count=240"),
            "expected fallback instead of 240-register block:\n{disasm}"
        );
        let out = eval_string(&mut rt, realm, &src);
        assert_eq!(out, "240:0:239", "stress_gc={stress_gc}");
    }
}

#[test]
fn nested_180_outer_with_100_inner_compiles_and_runs() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let inner = flat_array(0, 100);
    let mut outer_elems: Vec<String> = (0..179).map(|i| (i + 1).to_string()).collect();
    outer_elems.push(inner);
    let outer = format!("[{}]", outer_elems.join(","));
    let src = format!(
        r#"
        const x = {outer};
        x.length + ":" + x[0] + ":" + x[179].length + ":" + x[179][0] + ":" + x[179][99];
        "#
    );
    let disasm = compile_with_dump(&mut rt, &src);
    assert!(
        disasm.contains("count=180"),
        "outer fast path should remain when safe:\n{disasm}"
    );
    assert!(
        disasm.contains("SPREAD_PUSH"),
        "inner 100-element array should fall back inside the outer fast path:\n{disasm}"
    );
    let out = eval_string(&mut rt, realm, &src);
    assert_eq!(out, "180:1:100:0:99");
}

#[test]
fn nested_240_outer_with_240_inner_compiles() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let inner = flat_array(0, 240);
    let mut outer_elems = vec![inner];
    outer_elems.extend((0..239).map(|i| (i + 1).to_string()));
    let outer = format!("[{}]", outer_elems.join(","));
    let src = format!(
        r#"
        const x = {outer};
        x.length + ":" + x[0].length + ":" + x[0][239] + ":" + x[239];
        "#
    );
    let _ = compile_with_dump(&mut rt, &src);
    let out = eval_string(&mut rt, realm, &src);
    assert_eq!(out, "240:240:239:239");
}

#[test]
fn spread_holes_and_nested_expressions_compile_and_run() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let mut elems = Vec::new();
    for i in 0..150 {
        if i % 5 == 0 {
            elems.push(String::new());
        } else {
            elems.push("1".to_string());
        }
    }
    elems.push(format!("...{}", flat_array(0, 60)));
    elems.push("[1,2,3].map((v) => v * 2)".to_string());
    elems.push(flat_array(0, 80));
    let src = format!(
        r#"
        const y = [{elems}];
        [
            y.length,
            Object.keys(y).length,
            y[0] === undefined,
            y[1],
            y[150],
            y[y.length - 2].join("-"),
            y[y.length - 1].length,
        ].join(":");
        "#,
        elems = elems.join(",")
    );
    let disasm = compile_with_dump(&mut rt, &src);
    assert!(disasm.contains("SPREAD_PUSH"), "missing spread:\n{disasm}");
    let out = eval_string(&mut rt, realm, &src);
    // 150 explicit slots + 60 spread + 1 nested map array + 1 nested 80 array = 212.
    // Present keys: 120 non-hole slots + 60 spread + 2 nested arrays = 182.
    assert_eq!(out, "212:182:true:1:0:2-4-6:80");
}

#[test]
fn flat_240_fast_path_is_preserved_when_safe() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = format!("const a = {}; a.length;", flat_array(0, 240));
    let disasm = compile_with_dump(&mut rt, &src);
    assert!(
        disasm.contains("count=240"),
        "expected fast path with contiguous block:\n{disasm}"
    );
    assert!(
        !disasm.contains("SPREAD_PUSH"),
        "fast path should not emit SpreadPush:\n{disasm}"
    );
    let out = eval_string(&mut rt, realm, &src);
    assert_eq!(out, "240");
}

#[test]
fn large_flat_300_and_rollback_with_nested_expression() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let flat300 = flat_array(0, 300);
    let src300 = format!("const q = {flat300}; q.length + \":\" + q[299];");
    let disasm300 = compile_with_dump(&mut rt, &src300);
    assert!(disasm300.contains("SPREAD_PUSH"));
    assert_eq!(eval_string(&mut rt, realm, &src300), "300:299");

    // The fast path begins within the register budget, compiles a closure
    // (adding a nested proto), then hits the limit on a wide call and must
    // roll back before retrying with the low-register path.
    let args = (1..=90)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let rest = (0..178)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let rollback_src = format!(
        r#"
        function id(...xs) {{ return xs.length; }}
        function h() {{
            let a = 7;
            const arr = [() => a, id({args}), {rest}];
            return arr[0]() + ":" + arr[1] + ":" + arr.length;
        }}
        h();
        "#
    );
    let disasm = compile_with_dump(&mut rt, &rollback_src);
    assert!(
        disasm.contains("SPREAD_PUSH"),
        "expected rollback to slow path:\n{disasm}"
    );
    assert_eq!(eval_string(&mut rt, realm, &rollback_src), "7:90:180");
}

use js_vm::{BufferHostHooks, RealmId, Runtime};

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.format_value(val)
}

#[test]
fn global_and_sticky_exec_advance_and_coerce_last_index() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const r = /(a)b/g;
        const e1 = r.exec("abab");
        out.push(e1.index, e1[0], e1[1], r.lastIndex);
        const e2 = r.exec("abab");
        out.push(e2.index, e2[0], e2[1], r.lastIndex);
        const e3 = r.exec("abab");
        out.push(String(e3), r.lastIndex);

        out.push(..."abab".match(/a(b)/g));
        out.push(..."abac".match(/a(b)?/g));
        out.push(..."abac".match(/a(b)/g));

        const s = /(a)b/y;
        s.lastIndex = 2;
        const s1 = s.exec("abab");
        out.push(s1.index, s1[1], s.lastIndex);
        s.lastIndex = 1;
        out.push(String(s.exec("abab")), s.lastIndex);

        const str = /(a)b/g;
        str.lastIndex = "2";
        const se = str.exec("abab");
        out.push(se.index, se[1], str.lastIndex);

        const frac = /(a)b/g;
        frac.lastIndex = 1.7;
        const fe = frac.exec("abab");
        out.push(fe.index, frac.lastIndex);

        const inf = /(a)b/g;
        inf.lastIndex = Infinity;
        out.push(String(inf.exec("abab")), inf.lastIndex);

        out.push(...[...("abab".matchAll(/a(b)/g))].map((x) =>
            x[0] + ":" + x[1] + ":" + x.index));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "0|ab|a|2|2|ab|a|4|null|0|ab|ab|ab|a|ab|2|a|4|null|0|2|a|4|2|4|null|0|ab:b:0|ab:b:2"
    );
}

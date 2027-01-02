use js_vm::{BufferHostHooks, RealmId, Runtime};

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.format_value(val)
}

#[test]
fn arithmetic_bitwise_and_unary_ops_apply_string_to_number() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        [
            "2" * 3,
            "6" - "1",
            "8" / "2",
            "7" % "4",
            "2" ** "3",
            "5" & "3",
            "5" | "2",
            "5" ^ "1",
            "1" << "3",
            "8" >> "2",
            "-1" >>> "1",
            +"4",
            -"3",
            ~"0",
            " 2 " * 3,
            "0x10" * 1,
            "0b10" * 1,
            "0o10" * 1,
            Number("Infinity"),
            Number("+Infinity"),
            Number("-Infinity"),
            Number("inf"),
            Number("nan"),
            Number("2n"),
            "2" + 3,
            "2" + "3",
            ({ valueOf() { return "4"; } }) * 2,
            "2" * "bad",
        ].map((x) => String(x)).join("|")
        "#,
    );
    assert_eq!(
        out,
        "6|5|4|3|8|1|7|4|8|2|2147483647|4|-3|-1|6|16|2|8|Infinity|Infinity|-Infinity|NaN|NaN|NaN|23|23|8|NaN"
    );
}

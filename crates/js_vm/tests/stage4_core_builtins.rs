use js_vm::{BufferHostHooks, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

#[test]
fn function_prototype_call_apply_bind_and_eval() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        function greet(prefix, suffix) {
            return prefix + this.name + suffix;
        }
        const user = { name: "Rust" };
        const rCall = greet.call(user, "[", "]");
        const rApply = greet.apply(user, ["<", ">"]);
        const bound = greet.bind(user, "(");
        const rBind = bound(")");

        function Point(x, y) {
            this.x = x;
            this.y = y;
        }
        const BoundPoint = Point.bind({ x: 999 }, 10);
        const p = new BoundPoint(32);

        const dyn = new Function("a", "b", "return a * b;");
        const evalRes = eval("20 + 22");
        const evalNonStr = eval(123);

        [
            rCall,
            rApply,
            rBind,
            p.x + p.y,
            greet.name,
            greet.length,
            bound.name,
            greet instanceof Function,
            greet instanceof Object,
            dyn(6, 7),
            evalRes,
            evalNonStr,
        ].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "[Rust]|<Rust>|(Rust)|42|greet|2|bound greet|true|true|42|42|123"
    );
}

#[test]
fn date_builtin_gregorian_iso_and_errors() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const epoch = new Date(0);
        const leap = new Date(Date.UTC(2024, 1, 29, 12, 34, 56, 789));
        const parsed = new Date("2026-07-04T09:15:30.250Z");
        const shortYr = new Date(Date.UTC(99, 0, 1));
        const inv = new Date("not-a-date");
        let threwRange = false;
        try {
            inv.toISOString();
        } catch (e) {
            threwRange = (e instanceof RangeError);
        }
        [
            epoch.toISOString(),
            leap.toISOString(),
            leap.getUTCFullYear(),
            leap.getUTCMonth(),
            leap.getUTCDate(),
            leap.getUTCDay(),
            leap.getUTCHours(),
            leap.getUTCMinutes(),
            leap.getUTCSeconds(),
            leap.getUTCMilliseconds(),
            parsed.toISOString(),
            shortYr.getUTCFullYear(),
            Number.isNaN(inv.getTime()),
            inv.toJSON() === null,
            threwRange,
            typeof Date.now(),
        ].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "1970-01-01T00:00:00.000Z|2024-02-29T12:34:56.789Z|2024|1|29|4|12|34|56|789|2026-07-04T09:15:30.250Z|1999|true|true|true|number"
    );
}

#[test]
fn uri_encoding_decoding_and_uri_error() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const encComp = encodeURIComponent("a=1&b=軽量🚀");
        const decComp = decodeURIComponent(encComp);
        const encUri = encodeURI("https://example.com/path?q=hello world#top");
        const decUri = decodeURI(encUri);
        let badUri = false;
        try {
            decodeURIComponent("%E0%A4%A");
        } catch (e) {
            badUri = (e instanceof URIError);
        }
        let badHex = false;
        try {
            decodeURIComponent("%ZZ");
        } catch (e) {
            badHex = (e instanceof URIError);
        }
        [decComp, encUri, decUri, badUri, badHex, new EvalError("x") instanceof EvalError].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "a=1&b=軽量🚀|https://example.com/path?q=hello%20world#top|https://example.com/path?q=hello world#top|true|true|true"
    );
    assert!(matches!(
        rt.eval_script(realm, "new Function('const = ;')", false),
        Err(VmError::Throw(_))
    ));
}

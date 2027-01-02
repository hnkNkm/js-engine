use js_vm::{BufferHostHooks, Runtime};

fn eval(src: &str, stress_gc: bool) -> String {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    let realm = rt.default_realm();
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    rt.format_value(val)
}

#[test]
fn labeled_loops_blocks_and_finally_on_jump() {
    let src = r#"
        const log = [];

        outer: for (let i = 0; i < 3; i++) {
            for (let j = 0; j < 3; j++) {
                if (i === 1 && j === 1) continue outer;
                if (i === 2 && j === 1) break outer;
                log.push(i + "" + j);
            }
        }

        let blockResult = "init";
        blk: {
            blockResult = "before";
            if (true) break blk;
            blockResult = "after";
        }

        let finLog = [];
        out2: for (let k = 0; k < 3; k++) {
            try {
                finLog.push("try" + k);
                if (k === 1) break out2;
            } finally {
                finLog.push("fin" + k);
            }
        }

        let contLog = [];
        out3: for (let a = 0; a < 2; a++) {
            for (let b = 0; b < 2; b++) {
                try {
                    contLog.push(a + ":" + b);
                    if (b === 0) continue out3;
                } finally {
                    contLog.push("f" + a + ":" + b);
                }
            }
        }

        [log.join(","), blockResult, finLog.join(","), contLog.join(",")].join("|");
    "#;
    let expected = "00,01,02,10,20|before|try0,fin0,try1,fin1|0:0,f0:0,1:0,f1:0";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn destructuring_assignment_targets_holes_defaults_and_rest() {
    let src = r#"
        let a = 1, b = 2;
        [a, b] = [b, a];

        function* nums() {
            yield 10;
            yield 20;
            yield 30;
            yield 40;
        }
        let second, rest;
        [, second, ...rest] = nums();

        const box = { prop: 0 };
        let x, others;
        const retVal = ({ x = 99, y: box.prop, ...others } = { y: 42, z: 7, w: 8 });

        let nested;
        const arr = [0, 0];
        [arr[0], { k: nested = 55 }] = [11, {}];

        let sparse = [1, , 3];

        [
            a, b,
            second, rest.join(","),
            x, box.prop,
            others.z, others.w, ("y" in others),
            retVal.y,
            arr[0], nested,
            sparse.length, sparse[1] === undefined,
        ].join("|");
    "#;
    let expected = "2|1|20|30,40|99|42|7|8|false|42|11|55|3|true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn tagged_templates_raw_and_string_raw() {
    let src = r#"
        function tag(strings, a, b) {
            return [
                strings.length,
                strings[0],
                strings.raw[0],
                Object.isFrozen(strings),
                Object.isFrozen(strings.raw),
                a, b,
            ].join(":");
        }
        const t1 = tag`line1\nline2 ${10} ${20}!`;

        const tagger = {
            prefix: "TAG=",
            format(strings, v) {
                return this.prefix + strings[0] + v + strings[1];
            }
        };
        const t2 = tagger.format`val(${7})`;

        const r1 = String.raw`a\nb\tc${1 + 2}d`;
        const r2 = String.raw({ raw: ["x", "y", "z"] }, 1, 2);

        const cookedHex = `\x41\u0042\u{43}`;

        [t1, t2, r1, r2, cookedHex].join("|");
    "#;
    let expected =
        "3:line1\nline2 :line1\\nline2 :true:true:10:20|TAG=val(7)|a\\nb\\tc3d|x1y2z|ABC";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn class_static_blocks_and_private_accessors() {
    let src = r##"
        const order = [];
        class Config {
            static a = (order.push("a"), 10);
            static {
                order.push("b1");
                this.b = this.a + 5;
            }
            static #secret = 100;
            static {
                order.push("b2");
                this.c = this.b + this.#secret;
            }
            #val = 0;
            get #inner() { return this.#val * 2; }
            set #inner(v) { this.#val = v + 1; }
            testPrivateAccessor(x) {
                this.#inner = x;
                return this.#inner;
            }
        }
        const cfg = new Config();
        const privRes = cfg.testPrivateAccessor(9);
        [order.join(","), Config.a, Config.b, Config.c, privRes, Object.keys(cfg).length].join("|");
    "##;
    let expected = "a,b1,b2|10|15|115|20|0";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn array_named_props_length_truncate_freeze_and_regexp_exec_meta() {
    let src = r#"
        const arr = [1, 2, 3, 4];
        arr.tag = "meta";
        arr.length = 2;
        const afterTrunc = arr.join(",") + ":" + arr.length + ":" + arr.tag;
        const hasTag = "tag" in arr;
        const keys = Object.keys(arr).join(",");

        const frozen = Object.freeze([10, 20]);
        let threwAssign = false;
        try { (function() { "use strict"; frozen[0] = 99; })(); } catch (e) { threwAssign = e.name === "TypeError"; }
        let threwPush = false;
        try { frozen.push(30); } catch (e) { threwPush = e.name === "TypeError"; }

        const m = /foo(\d+)/.exec("xxfoo42yy");
        const m2 = "ab12cd".match(/(\d+)/);

        [
            afterTrunc,
            hasTag,
            keys,
            Object.isFrozen(frozen),
            threwAssign,
            threwPush,
            m[0], m[1], m.index, m.input,
            m2[0], m2[1], m2.index, m2.input,
        ].join("|");
    "#;
    let expected = "1,2:2:meta|true|0,1,tag|true|true|true|foo42|42|2|xxfoo42yy|12|12|2|ab12cd";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

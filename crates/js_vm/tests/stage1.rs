use js_vm::{BufferHostHooks, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

#[test]
fn try_catch_finally_and_error_types() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            let log = [];
            try {
                log.push("try");
                null.foo;
            } catch (e) {
                log.push(e instanceof TypeError ? "TypeError" : "other");
                log.push(e instanceof Error ? "Error" : "not-error");
            } finally {
                log.push("finally");
            }
            try {
                throw new RangeError("bad range");
            } catch (err) {
                log.push(err.toString());
            }
            function returnWithFinally() {
                try {
                    return 10;
                } finally {
                    log.push("ret-finally");
                }
            }
            log.push(returnWithFinally());
            log.join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(res),
        "try|TypeError|Error|finally|RangeError: bad range|ret-finally|10"
    );
}

#[test]
fn constructors_bitwise_switch_dowhile_forin_accessors() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            function Box(v) { this.v = v; }
            Box.prototype.double = function() { return this.v * 2; };
            const b = new Box(21);
            const bit = ((0b1010 & 0b1100) | 0b0001) ^ 0b0011; // 10
            const pow = 2 ** 3 ** 2; // 512 (right-assoc)
            const shift = (1 << 4) + (-1 >>> 28) + (-8 >> 2); // 16 + 15 - 2 = 29

            let sw = 0;
            switch (bit) {
                case 9: sw = 1; break;
                case 10: sw = 2;
                default: sw += 10;
            }

            let dw = 0;
            do { dw++; } while (dw < 3);

            const acc = {
                _n: 5,
                get n() { return this._n * 10; },
                set n(v) { this._n = v + 1; }
            };
            acc.n = 7;
            const got = acc.n; // 80

            const o = { a: 1, b: 2, c: 3 };
            delete o.b;
            const keys = [];
            for (const k in o) {
                keys.push(k);
            }

            [b.double(), b instanceof Box, "a" in o, "b" in o, pow, shift, sw, dw, got, keys.join(",")].join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(res),
        "42|true|true|false|512|29|12|3|80|a,c"
    );
}

#[test]
fn object_array_string_number_math_builtins() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            const frozen = Object.freeze({ x: 1 });
            frozen.x = 99;
            frozen.y = 2;

            const merged = Object.assign({ a: 1 }, { b: 2, c: 3 });
            const arr = [1, 2, 3, 4, 5];
            const mapped = arr.filter(x => x % 2 === 1).map(x => x * x).reduce((a, b) => a + b, 0);
            const sorted = [10, 2, 30, 1].sort((a, b) => a - b).join(",");
            const flat = [1, [2, [3]]].flat(2).join(",");

            const s = "  Hello, World!  ".trim().toLowerCase().replace("world", "js");
            const padded = "7".padStart(3, "0");

            const hex = (255).toString(16);
            const fx = (3.14159).toFixed(2);
            const p = parseInt("0xff") + parseFloat("1.5px");

            [
                frozen.x,
                Object.isFrozen(frozen),
                Object.keys(merged).join(","),
                mapped,
                sorted,
                flat,
                s,
                padded,
                hex,
                fx,
                p,
                Math.hypot(3, 4),
                Math.ceil(1.2),
                Math.imul(3, 7),
            ].join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(res),
        "1|true|a,b,c|35|1,2,10,30|1,2,3|hello, js!|007|ff|3.14|256.5|5|2|21"
    );
}

#[test]
fn out_of_memory_guard_and_auto_gc_threshold() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_max_heap_objects(Some(rt.heap.total_live_allocations() + 40));
    let res = rt.eval_script(
        realm,
        r#"
        const hold = [];
        for (let i = 0; i < 200; i++) {
            hold.push({ idx: i });
        }
        "#,
        false,
    );
    assert_eq!(res, Err(VmError::OutOfMemory));
}

#[test]
fn polymorphic_inline_cache_handles_multiple_shapes() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            const a = { x: 1, y: 2 };
            const b = { y: 10, x: 20 };
            const c = { z: 5, x: 30 };
            function readX(o) { return o.x; }
            let sum = 0;
            for (let i = 0; i < 200; i++) {
                sum += readX(a) + readX(b) + readX(c);
            }
            sum;
            "#,
            false,
        )
        .unwrap();
    assert_eq!(res.as_int32(), Some(200 * 51));
    assert!(
        rt.heap.ic_hits > 500,
        "expected PIC hits across 3 shapes, got hits={} misses={}",
        rt.heap.ic_hits,
        rt.heap.ic_misses
    );
}

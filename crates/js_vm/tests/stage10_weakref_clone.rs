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
fn weak_ref_deref_and_reclamation() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let setup = r#"
        let strong = { secret: 42 };
        const wr = new WeakRef(strong);
        const aliveBefore = wr.deref() === strong;
        const tag = Object.prototype.toString.call(wr);
        let nonObjErr = false;
        try { new WeakRef(123); } catch (e) { nonObjErr = e.name === "TypeError"; }
        strong = null;
        aliveBefore + "|" + tag + "|" + nonObjErr;
    "#;
    let before_val = rt.eval_script(realm, setup, false).expect("setup failed");
    let before = rt.format_value(before_val);
    assert_eq!(before, "true|[object WeakRef]|true");

    rt.collect_garbage();

    let after_val = rt
        .eval_script(realm, "wr.deref() === undefined", false)
        .expect("after failed");
    let after = rt.format_value(after_val);
    assert_eq!(after, "true");
}

#[test]
fn queue_microtask_ordering_and_validation() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let src = r#"
        const order = [];
        let badErr = false;
        try { queueMicrotask(42); } catch (e) { badErr = e.name === "TypeError"; }
        Promise.resolve().then(() => order.push("p1"));
        queueMicrotask(() => {
            order.push("m1");
            queueMicrotask(() => order.push("m2"));
        });
        Promise.resolve().then(() => order.push("p2"));
        order.push("sync");
    "#;
    rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    let res = rt
        .eval_script(realm, "badErr + '|' + order.join(',')", false)
        .expect("res failed");
    assert_eq!(rt.format_value(res), "true|sync,p1,m1,p2,m2");
}

#[test]
fn structured_clone_cycles_builtins_and_errors() {
    let src = r#"
        const orig = {
            n: 42,
            b: 9007199254740993n,
            d: new Date(1700000000000),
            re: /abc/gi,
            m: new Map([["k", { v: 1 }]]),
            s: new Set([1, 2, 3]),
        };
        orig.self = orig;

        const cloned = structuredClone(orig);
        cloned.m.get("k").v = 999;

        const arr = [1, 2];
        arr.push(arr);
        const clonedArr = structuredClone(arr);
        clonedArr[0] = 10;

        // Two views sharing one ArrayBuffer keep sharing in the clone
        const buf = new ArrayBuffer(8);
        const i32 = new Int32Array(buf);
        const u8 = new Uint8Array(buf);
        i32[0] = 0x01020304;
        const dv = new DataView(buf);
        const pair = structuredClone({ i32, u8, dv });
        pair.i32[0] = 0x05060708;

        let fnErr = false;
        try { structuredClone(() => {}); } catch (e) { fnErr = e.name === "TypeError"; }
        let symErr = false;
        try { structuredClone(Symbol("s")); } catch (e) { symErr = e.name === "TypeError"; }

        [
            cloned !== orig,
            cloned.self === cloned,
            cloned.b === 9007199254740993n,
            cloned.d.getTime() === 1700000000000 && cloned.d !== orig.d,
            cloned.re.source === "abc" && cloned.re.flags === "gi" && cloned.re !== orig.re,
            orig.m.get("k").v,
            cloned.m.get("k").v,
            cloned.s.size,
            clonedArr !== arr && clonedArr[2] === clonedArr && arr[0] === 1,
            i32[0] === 0x01020304,
            pair.u8[0] === 8 && pair.dv.getUint8(0) === 8,
            fnErr,
            symErr,
        ].join("|");
    "#;
    let expected = "true|true|true|true|true|1|999|3|true|true|true|true|true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

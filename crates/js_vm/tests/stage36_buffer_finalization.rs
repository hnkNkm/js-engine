use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime};

fn make_rt(stress_gc: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    rt
}

fn eval_value(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    rt.eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for source:\n{src}", rt.format_error(&e)))
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let value = eval_value(rt, realm, src);
    rt.format_value(value)
}

#[test]
fn array_buffer_resizable_resize_and_views() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const ab = new ArrayBuffer(8, { maxByteLength: 16 });
            out.push([ab.byteLength, ab.maxByteLength, ab.resizable, ab.detached].join(","));
            const tracking = new Uint8Array(ab);
            const fixed = new Uint8Array(ab, 0, 4);
            const dvAuto = new DataView(ab);
            const dvFixed = new DataView(ab, 2, 4);
            tracking[0] = 42;
            out.push([tracking.length, tracking.byteLength, fixed.length, dvAuto.byteLength, dvFixed.byteLength].join(","));
            ab.resize(16);
            tracking[15] = 99;
            out.push([ab.byteLength, tracking.length, tracking.byteLength, fixed.length, dvAuto.byteLength, dvFixed.byteLength, tracking[0], tracking[15]].join(","));
            ab.resize(2);
            out.push([ab.byteLength, tracking.length, tracking.byteLength, tracking[0], tracking[10], fixed.length, fixed.byteLength, fixed.byteOffset, dvAuto.byteLength].join(","));
            let fixedErr = "";
            try { fixed.slice(); } catch (e) { fixedErr = e.name; }
            let dvErr = "";
            try { dvFixed.byteLength; } catch (e) { dvErr = e.name; }
            out.push(fixedErr + ":" + dvErr);

            const nonResizable = new ArrayBuffer(4);
            out.push([nonResizable.resizable, nonResizable.maxByteLength, nonResizable.detached].join(","));
            let nonResizeErr = "";
            try { nonResizable.resize(2); } catch (e) { nonResizeErr = e.name; }
            let maxErr = "";
            try { ab.resize(20); } catch (e) { maxErr = e.name; }
            out.push(nonResizeErr + ":" + maxErr);

            // Grow zero-fills.
            const grow = new ArrayBuffer(2, { maxByteLength: 6 });
            new Uint8Array(grow).set([1, 2]);
            grow.resize(5);
            out.push(Array.from(new Uint8Array(grow)).join(","));

            // Options validation and non-object options.
            const nonObjOpts = new ArrayBuffer(4, 5);
            out.push(nonObjOpts.resizable);
            let maxBelowErr = "";
            try { new ArrayBuffer(4, { maxByteLength: 2 }); } catch (e) { maxBelowErr = e.name; }
            out.push(maxBelowErr);

            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "8,16,true,false|8,8,4,8,4|16,16,16,4,16,4,42,99|2,2,2,42,,0,0,0,2|TypeError:TypeError|false,4,false|TypeError:RangeError|1,2,0,0,0|false|RangeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn array_buffer_transfer_and_detach() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const ab = new ArrayBuffer(8, { maxByteLength: 16 });
            const u8 = new Uint8Array(ab);
            u8.set([1, 2, 3, 4, 5, 6, 7, 8]);
            const t = ab.transfer(4);
            out.push([ab.byteLength, ab.detached, ab.maxByteLength, ab.resizable, t.byteLength, t.detached, t.resizable, t.maxByteLength].join(","));
            out.push(Array.from(new Uint8Array(t)).join(","));

            let viewErr = "";
            try { new Uint8Array(ab); } catch (e) { viewErr = e.name; }
            let dvErr = "";
            try { new DataView(ab); } catch (e) { dvErr = e.name; }
            let sliceErr = "";
            try { ab.slice(0); } catch (e) { sliceErr = e.name; }
            let resizeErr = "";
            try { ab.resize(2); } catch (e) { resizeErr = e.name; }
            out.push([viewErr, dvErr, sliceErr, resizeErr].join(","));

            const fixedGrow = new ArrayBuffer(2);
            new Uint8Array(fixedGrow).set([9, 8]);
            const tf = fixedGrow.transferToFixedLength(5);
            out.push([fixedGrow.detached, tf.byteLength, tf.resizable, tf.maxByteLength, Array.from(new Uint8Array(tf)).join(",")].join(","));

            const fixedTransfer = new ArrayBuffer(2);
            new Uint8Array(fixedTransfer).set([7, 6]);
            const ft = fixedTransfer.transfer(4);
            out.push([ft.byteLength, ft.resizable, ft.maxByteLength, Array.from(new Uint8Array(ft)).join(",")].join(","));

            const ab2 = new ArrayBuffer(4, { maxByteLength: 8 });
            new Uint8Array(ab2).set([10, 11, 12, 13]);
            const t2 = ab2.transfer();
            out.push([ab2.detached, t2.byteLength, t2.resizable, t2.maxByteLength, Array.from(new Uint8Array(t2)).join(",")].join(","));

            let growErr = "";
            try { new ArrayBuffer(4, { maxByteLength: 8 }).transfer(10); } catch (e) { growErr = e.name; }
            out.push(growErr);

            // Views over detached buffers report zero length and throw for methods.
            const b3 = new ArrayBuffer(4);
            const ta3 = new Uint8Array(b3);
            const dv3 = new DataView(b3);
            b3.transfer();
            let taSliceErr = "";
            try { ta3.slice(); } catch (e) { taSliceErr = e.name; }
            let dvGetErr = "";
            try { dv3.getUint8(0); } catch (e) { dvGetErr = e.name; }
            out.push([ta3.length, ta3.byteLength, ta3.byteOffset, ta3[0] === undefined, dv3.byteLength, dv3.byteOffset, taSliceErr, dvGetErr].join(","));

            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "0,true,0,true,4,false,true,16|1,2,3,4|TypeError,TypeError,TypeError,TypeError|true,5,false,5,9,8,0,0,0|4,false,4,7,6,0,0|true,4,true,8,10,11,12,13|RangeError|0,0,0,true,0,0,TypeError,TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn structured_clone_resizable_and_shared_buffers() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const ab = new ArrayBuffer(4, { maxByteLength: 12 });
            new Uint8Array(ab).set([1, 2, 3, 4]);
            const copy = structuredClone(ab);
            out.push([copy.byteLength, copy.maxByteLength, copy.resizable, Array.from(new Uint8Array(copy)).join(",")].join(","));

            const view = new Uint8Array(ab);
            const cloned = structuredClone({ ab, view }, { transfer: [ab] });
            out.push([ab.detached, ab.byteLength, view.length, cloned.ab.byteLength, cloned.ab.maxByteLength, cloned.ab.resizable, cloned.view.length, cloned.view[0]].join(","));

            const sab = new SharedArrayBuffer(4, { maxByteLength: 8 });
            new Uint8Array(sab).set([5, 6, 7, 8]);
            const sabCopy = structuredClone(sab);
            out.push([sabCopy.byteLength, sabCopy.maxByteLength, sabCopy.growable, Array.from(new Uint8Array(sabCopy)).join(",")].join(","));

            let transferSabErr = "";
            try { structuredClone({}, { transfer: [new SharedArrayBuffer(4)] }); } catch (e) { transferSabErr = e.name; }
            let detachedTransferErr = "";
            const det = new ArrayBuffer(4);
            det.transfer();
            try { structuredClone({}, { transfer: [det] }); } catch (e) { detachedTransferErr = e.name; }
            out.push(transferSabErr + ":" + detachedTransferErr);
            out.join("|");
            "#,
        );
        assert_eq!(
            out, "4,12,true,1,2,3,4|true,0,0,4,12,true,4,1|4,8,true,5,6,7,8|TypeError:TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn shared_array_buffer_basics_and_views() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const sab = new SharedArrayBuffer(8);
            out.push([sab.byteLength, sab.growable, sab.maxByteLength, Object.prototype.toString.call(sab)].join(","));
            const ta = new Uint8Array(sab);
            const dv = new DataView(sab);
            ta[2] = 33;
            dv.setUint8(5, 44);
            out.push([ta.length, ta.buffer === sab, ArrayBuffer.isView(ta), ArrayBuffer.isView(dv), ta[2], dv.getUint8(5)].join(","));
            const slice = sab.slice(2, 5);
            out.push([slice.byteLength, slice.growable, slice.maxByteLength, new Uint8Array(slice)[0], Object.prototype.toString.call(slice)].join(","));

            const grow = new SharedArrayBuffer(4, { maxByteLength: 8 });
            out.push([grow.growable, grow.byteLength, grow.maxByteLength].join(","));
            const growView = new Uint8Array(grow);
            growView[0] = 7;
            grow.grow(8);
            out.push([grow.byteLength, growView.length, growView.byteLength, growView[0]].join(","));
            let shrinkErr = "";
            try { grow.grow(2); } catch (e) { shrinkErr = e.name; }
            let growErr = "";
            try { grow.grow(9); } catch (e) { growErr = e.name; }
            let fixedGrowErr = "";
            try { new SharedArrayBuffer(4).grow(4); } catch (e) { fixedGrowErr = e.name; }
            let noNewErr = "";
            try { SharedArrayBuffer(4); } catch (e) { noNewErr = e.name; }
            out.push([shrinkErr, growErr, fixedGrowErr, noNewErr].join(","));

            // Separate prototypes and internal-slot checks.
            let abGetterErr = "";
            try { Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get.call(sab); } catch (e) { abGetterErr = e.name; }
            let sabGetterErr = "";
            try { Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "byteLength").get.call(new ArrayBuffer(4)); } catch (e) { sabGetterErr = e.name; }
            out.push([abGetterErr, sabGetterErr, SharedArrayBuffer.prototype !== ArrayBuffer.prototype].join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "8,false,8,[object SharedArrayBuffer]|8,true,true,true,33,44|3,false,3,33,[object SharedArrayBuffer]|true,4,8|8,8,8,7|RangeError,RangeError,TypeError,TypeError|TypeError,TypeError,true",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn finalization_registry_validation_unregister_and_cleanup() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.__out = [];
            globalThis.__fr = new FinalizationRegistry(function (held) {
                const label = held && held.tag ? held.tag : held;
                __out.push("cleanup:" + label + ":" + arguments.length);
            });
            const fr = __fr;
            __out.push(Object.prototype.toString.call(fr));
            __out.push(typeof fr.register + ":" + typeof fr.unregister);

            const badCtor = [];
            try { FinalizationRegistry(function () {}); badCtor.push("no"); } catch (e) { badCtor.push(e.name); }
            try { new FinalizationRegistry(1); badCtor.push("no"); } catch (e) { badCtor.push(e.name); }
            __out.push(badCtor.join(","));

            const badRegister = [];
            const target = {};
            try { fr.register(1, "x"); badRegister.push("no"); } catch (e) { badRegister.push(e.name); }
            try { fr.register(Symbol.for("reg"), "x"); badRegister.push("no"); } catch (e) { badRegister.push(e.name); }
            try { fr.register(target, target); badRegister.push("no"); } catch (e) { badRegister.push(e.name); }
            try { fr.register(target, "x", 1); badRegister.push("no"); } catch (e) { badRegister.push(e.name); }
            __out.push(badRegister.join(","));

            const token = {};
            const unregTarget = {};
            fr.register(unregTarget, "unregistered", token);
            __out.push(fr.unregister(token));
            __out.push(fr.unregister(token));
            __out.push(fr.unregister(1));

            globalThis.__liveTarget = {};
            let liveHeld = { tag: "live" };
            globalThis.__wrHeld = new WeakRef(liveHeld);
            fr.register(__liveTarget, liveHeld);
            liveHeld = null;

            (function () {
                let t1 = {};
                let t2 = {};
                fr.register(t1, "one");
                fr.register(t2, "two");
            })();

            (function () {
                let symTarget = Symbol("fr-symbol-target");
                fr.register(symTarget, "sym");
            })();
            "#,
        );
        rt.collect_garbage();
        rt.drain_microtasks(realm)
            .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            __out.push("heldBeforeCleanup:" + (__wrHeld.deref() !== undefined));
            __out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "[object FinalizationRegistry]|function:function|TypeError,TypeError|TypeError,TypeError,TypeError,TypeError|true|false|false|cleanup:one:1|cleanup:two:1|cleanup:sym:1|heldBeforeCleanup:true",
            "stress_gc={stress_gc}"
        );

        eval_value(&mut rt, realm, "globalThis.__liveTarget = null;");
        rt.collect_garbage();
        rt.drain_microtasks(realm)
            .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
        let out2 = eval_string(&mut rt, realm, "__out.join('|')");
        assert_eq!(
            out2,
            "[object FinalizationRegistry]|function:function|TypeError,TypeError|TypeError,TypeError,TypeError,TypeError|true|false|false|cleanup:one:1|cleanup:two:1|cleanup:sym:1|heldBeforeCleanup:true|cleanup:live:1",
            "stress_gc={stress_gc}"
        );

        // After cleanup drains, the held value should no longer be retained.
        rt.collect_garbage();
        let after = eval_string(&mut rt, realm, "__wrHeld.deref() === undefined");
        assert_eq!(after, "true", "stress_gc={stress_gc}");
    }
}

#[test]
fn buffer_and_finalization_surface_and_to_string_tags() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        [
            typeof ArrayBuffer.prototype.resize,
            typeof ArrayBuffer.prototype.transfer,
            typeof ArrayBuffer.prototype.transferToFixedLength,
            typeof SharedArrayBuffer,
            typeof FinalizationRegistry,
            ArrayBuffer.prototype[Symbol.toStringTag],
            SharedArrayBuffer.prototype[Symbol.toStringTag],
            DataView.prototype[Symbol.toStringTag],
            FinalizationRegistry.prototype[Symbol.toStringTag],
            Object.prototype.toString.call(new ArrayBuffer(1)),
            Object.prototype.toString.call(new SharedArrayBuffer(1)),
            Object.prototype.toString.call(new DataView(new ArrayBuffer(1))),
            Object.prototype.toString.call(new FinalizationRegistry(function () {})),
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "function|function|function|function|function|ArrayBuffer|SharedArrayBuffer|DataView|FinalizationRegistry|[object ArrayBuffer]|[object SharedArrayBuffer]|[object DataView]|[object FinalizationRegistry]"
    );
}

#[test]
fn finalization_registry_stress_gc() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    eval_value(
        &mut rt,
        realm,
        r#"
        globalThis.__count = 0;
        globalThis.__sum = 0;
        const fr = new FinalizationRegistry((held) => {
            __count++;
            __sum += held;
        });
        for (let i = 0; i < 60; i++) {
            let target = i % 2 === 0 ? {} : Symbol("t" + i);
            fr.register(target, i + 1);
            target = null;
            if (i % 5 === 0) {
                const junk = new Array(50).fill({ i });
                if (junk[49].i !== i) __sum = -999;
            }
        }
        "#,
    );
    rt.collect_garbage();
    rt.drain_microtasks(realm)
        .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
    let out = eval_string(&mut rt, realm, "[__count, __sum].join('|')");
    assert_eq!(out, "60|1830");
}

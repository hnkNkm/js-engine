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

#[test]
fn issue_repro_exact_descriptors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const fmt = (d) => d === undefined
            ? "undefined"
            : [d.value, d.writable, d.enumerable, d.configurable].join(":");
        [
            fmt(Object.getOwnPropertyDescriptor([], "length")),
            fmt(Object.getOwnPropertyDescriptor(["a"], "0")),
            fmt(Object.getOwnPropertyDescriptor("ab", "length")),
            fmt(Object.getOwnPropertyDescriptor("ab", "0")),
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "0:true:false:false|a:true:true:true|2:false:false:false|a:false:true:false"
    );
}

#[test]
fn get_own_property_descriptors_and_reflect_cover_arrays_strings_and_wrappers() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const fmt = (d) => d === undefined
            ? "undefined"
            : [d.value, d.writable, d.enumerable, d.configurable].join(":");

        const a = [10, , 30];
        a.extra = 7;
        out.push("akeys=" + Object.keys(a).join(","));
        out.push("anames=" + Object.getOwnPropertyNames(a).join(","));
        const ad = Object.getOwnPropertyDescriptors(a);
        out.push("adescs=" + Object.keys(ad).join(","));
        out.push("ad0=" + fmt(ad["0"]) + ":" + fmt(ad["1"]) + ":" + fmt(ad["2"]) + ":" + fmt(ad["length"]) + ":" + fmt(ad.extra));
        out.push("areflect=" + fmt(Reflect.getOwnPropertyDescriptor(a, "length")) + "|" + fmt(Reflect.getOwnPropertyDescriptor(a, "0")));

        const s = "ab";
        const sd = Object.getOwnPropertyDescriptors(s);
        out.push("sdescs=" + Object.keys(sd).join(",") + ":" + fmt(sd["0"]) + ":" + fmt(sd.length));
        out.push("skeys=" + Object.keys(s).join(",") + ":" + Object.getOwnPropertyNames(s).join(","));
        out.push("shas=" + s.hasOwnProperty("0") + ":" + s.hasOwnProperty("length") + ":" + Object.hasOwn(s, "2"));

        const w = new String("ab");
        w.extra = 5;
        out.push("w=" + typeof w + ":" + (w instanceof String) + ":" + Object.prototype.toString.call(w) + ":" + w.length + ":" + w[0] + ":" + w[1]);
        out.push("wkeys=" + Object.keys(w).join(",") + ":" + Object.getOwnPropertyNames(w).join(","));
        const wd = Object.getOwnPropertyDescriptors(w);
        out.push("wdescs=" + Object.keys(wd).join(",") + ":" + fmt(wd["0"]) + ":" + fmt(wd.length) + ":" + fmt(wd.extra));
        out.push("wreflect=" + fmt(Reflect.getOwnPropertyDescriptor(w, "0")) + "|" + fmt(Reflect.getOwnPropertyDescriptor(w, "length")));
        out.push("wproto=" + String.prototype.toString.call(w) + ":" + w.hasOwnProperty("0") + ":" + w.hasOwnProperty("length") + ":" + w.hasOwnProperty("extra"));

        let primReflectThrew = false;
        try { Reflect.getOwnPropertyDescriptor("ab", "0"); } catch (e) { primReflectThrew = e instanceof TypeError; }
        out.push("primReflect=" + primReflectThrew);
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "akeys=0,2,extra",
            "anames=0,2,length,extra",
            "adescs=0,2,length,extra",
            "ad0=10:true:true:true:undefined:30:true:true:true:3:true:false:false:7:true:true:true",
            "areflect=3:true:false:false|10:true:true:true",
            "sdescs=0,1,length:a:false:true:false:2:false:false:false",
            "skeys=0,1:0,1,length",
            "shas=true:true:false",
            "w=object:true:[object String]:2:a:b",
            "wkeys=0,1,extra:0,1,length,extra",
            "wdescs=0,1,length,extra:a:false:true:false:2:false:false:false:5:true:true:true",
            "wreflect=a:false:true:false|2:false:false:false",
            "wproto=ab:true:true:true",
            "primReflect=true",
        ]
        .join("|")
    );
}

#[test]
fn sparse_arrays_canonical_indices_and_length_writable() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const sparse = [1, , 3];
        out.push("sparse=" + Object.keys(sparse).join(",") + ":" + Object.getOwnPropertyNames(sparse).join(","));
        out.push("sparseDesc=" + (Object.getOwnPropertyDescriptor(sparse, "1") === undefined) + ":" + (Object.getOwnPropertyDescriptor(sparse, "0").value) + ":" + (Object.getOwnPropertyDescriptor(sparse, "2").value));
        out.push("sparseOwn=" + sparse.hasOwnProperty("1") + ":" + Object.hasOwn(sparse, "1") + ":" + sparse.hasOwnProperty("0") + ":" + Object.hasOwn(sparse, "length"));

        const made = new Array(3);
        out.push("made=" + Object.keys(made).join(",") + ":" + Object.getOwnPropertyNames(made).join(",") + ":" + (Object.getOwnPropertyDescriptor(made, "0") === undefined) + ":" + Object.getOwnPropertyDescriptor(made, "length").value + ":" + made.length);
        made[2] = "z";
        out.push("madeSet=" + Object.keys(made).join(",") + ":" + (Object.getOwnPropertyDescriptor(made, "1") === undefined) + ":" + Object.getOwnPropertyDescriptor(made, "2").value);

        const filled = new Array(3).fill(0);
        out.push("filled=" + Object.keys(filled).join(",") + ":" + Object.getOwnPropertyDescriptor(filled, "0").value + ":" + filled[0]);

        const del = [1, 2];
        delete del[0];
        out.push("del=" + Object.keys(del).join(",") + ":" + (Object.getOwnPropertyDescriptor(del, "0") === undefined) + ":" + del.hasOwnProperty("0"));

        const plain = [1, 2];
        out.push("plainLen=" + Object.getOwnPropertyDescriptor(plain, "length").writable + ":" + Object.getOwnPropertyDescriptor(plain, "length").configurable + ":" + Object.getOwnPropertyDescriptor(plain, "length").enumerable);
        const frozen = Object.freeze([1, 2]);
        const fd = Object.getOwnPropertyDescriptor(frozen, "length");
        out.push("frozenLen=" + [fd.value, fd.writable, fd.enumerable, fd.configurable].join(":"));
        const fi = Object.getOwnPropertyDescriptor(frozen, "0");
        out.push("frozenIdx=" + [fi.value, fi.writable, fi.enumerable, fi.configurable].join(":"));

        const keys = ["00", "01", "+1", "-1", "-0", "1.0", "1e0", " 1", "4294967295", "4294967294", "2", "lengthx", ""];
        const badArray = keys.map((k) => Object.getOwnPropertyDescriptor(plain, k) === undefined).every(Boolean);
        const badString = keys.map((k) => Object.getOwnPropertyDescriptor("ab", k) === undefined).every(Boolean);
        out.push("canonical=" + badArray + ":" + badString + ":" + (Object.getOwnPropertyDescriptor(plain, "0").value) + ":" + (Object.getOwnPropertyDescriptor("ab", "1").value));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "sparse=0,2:0,2,length",
            "sparseDesc=true:1:3",
            "sparseOwn=false:false:true:true",
            "made=:length:true:3:3",
            "madeSet=2:true:z",
            "filled=0,1,2:0:0",
            "del=1:true:false",
            "plainLen=true:false:false",
            "frozenLen=2:false:false:false",
            "frozenIdx=1:false:true:false",
            "canonical=true:true:1:b",
        ]
        .join("|")
    );
}

#[test]
fn define_property_and_reflect_define_property_stay_consistent() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const fmt = (d) => d === undefined
            ? "undefined"
            : [d.value, d.writable, d.enumerable, d.configurable].join(":");

        const a = [1, 2];
        out.push("defIdx=" + Reflect.defineProperty(a, "0", { value: 9 }) + ":" + fmt(Object.getOwnPropertyDescriptor(a, "0")));
        out.push("defExtend=" + Reflect.defineProperty(a, "3", { value: 4, writable: true, enumerable: true, configurable: true }) + ":" + Object.keys(a).join(",") + ":" + (Object.getOwnPropertyDescriptor(a, "2") === undefined) + ":" + fmt(Object.getOwnPropertyDescriptor(a, "3")));

        const b = [1, 2];
        out.push("defLen=" + Reflect.defineProperty(b, "length", { value: 4 }) + ":" + fmt(Object.getOwnPropertyDescriptor(b, "length")) + ":" + Object.keys(b).join(","));
        out.push("defLenRO=" + Reflect.defineProperty(b, "length", { writable: false }) + ":" + fmt(Object.getOwnPropertyDescriptor(b, "length")) + ":" + Reflect.defineProperty(b, "length", { value: 5 }));

        const w = new String("ab");
        out.push("wrapDef=" + Reflect.defineProperty(w, "0", { value: "a" }) + ":" + Reflect.defineProperty(w, "0", { value: "b" }) + ":" + Reflect.defineProperty(w, "length", { value: 1 }));
        let threw = false;
        try { Object.defineProperty(w, "0", { value: "b" }); } catch (e) { threw = e instanceof TypeError; }
        out.push("wrapThrow=" + threw);
        w.extra = 7;
        out.push("wrapExtra=" + Reflect.defineProperty(w, "extra", { value: 8, writable: true, enumerable: true, configurable: true }) + ":" + w.extra + ":" + fmt(Object.getOwnPropertyDescriptor(w, "extra")));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "defIdx=true:9:true:true:true",
            "defExtend=true:0,1,3:true:4:true:true:true",
            "defLen=true:4:true:false:false:0,1",
            "defLenRO=true:4:false:false:false:false",
            "wrapDef=true:false:false",
            "wrapThrow=true",
            "wrapExtra=true:8:8:true:true:true",
        ]
        .join("|")
    );
}

#[test]
fn proxy_descriptor_invariants_and_own_keys() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const fmt = (d) => d === undefined
            ? "undefined"
            : [d.value, d.writable, d.enumerable, d.configurable].join(":");
        const throwsType = (fn) => { try { fn(); return false; } catch (e) { return e instanceof TypeError; } };

        const a = [1, , 3];
        const pa = new Proxy(a, {});
        out.push("pa=" + fmt(Reflect.getOwnPropertyDescriptor(pa, "length")) + "|" + (Reflect.getOwnPropertyDescriptor(pa, "1") === undefined) + "|" + Object.keys(pa).join(",") + "|" + Object.getOwnPropertyNames(pa).join(","));

        const w = new String("ab");
        const pw = new Proxy(w, {});
        out.push("pw=" + fmt(Reflect.getOwnPropertyDescriptor(pw, "0")) + "|" + fmt(Reflect.getOwnPropertyDescriptor(pw, "length")) + "|" + Object.keys(pw).join(",") + "|" + Object.getOwnPropertyNames(pw).join(","));

        out.push("trapGet=" + throwsType(() => Reflect.getOwnPropertyDescriptor(new Proxy(a, { getOwnPropertyDescriptor() { return undefined; } }), "length")));
        out.push("trapGetW=" + throwsType(() => Reflect.getOwnPropertyDescriptor(new Proxy(w, { getOwnPropertyDescriptor() { return undefined; } }), "0")));
        out.push("trapOwn=" + throwsType(() => Reflect.ownKeys(new Proxy(w, { ownKeys() { return ["0"]; } }))));
        out.push("trapHas=" + throwsType(() => Reflect.has(new Proxy(w, { has() { return false; } }), "length")));

        const px = new Proxy(a, {
            getOwnPropertyDescriptor(t, k) {
                if (k === "0") return { value: "z", writable: true, enumerable: true, configurable: true };
                return Reflect.getOwnPropertyDescriptor(t, k);
            },
        });
        out.push("trapOk=" + fmt(Reflect.getOwnPropertyDescriptor(px, "0")) + "|" + fmt(Reflect.getOwnPropertyDescriptor(px, "length")) + "|" + Object.keys(px).join(","));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "pa=3:true:false:false|true|0,2|0,2,length",
            "pw=a:false:true:false|2:false:false:false|0,1|0,1,length",
            "trapGet=true",
            "trapGetW=true",
            "trapOwn=true",
            "trapHas=true",
            "trapOk=z:true:true:true|3:true:false:false|0,2",
        ]
        .join("|")
    );
}

#[test]
fn descriptors_survive_stress_gc() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            for (let i = 0; i < 120; i++) {
                const a = [i, , i + 2];
                a.tag = "t" + i;
                const d = Object.getOwnPropertyDescriptor(a, "length");
                const d0 = Object.getOwnPropertyDescriptor(a, "0");
                const d1 = Object.getOwnPropertyDescriptor(a, "1");
                const d2 = Object.getOwnPropertyDescriptor(a, "2");
                const w = new String("ab" + (i % 10));
                w.extra = i;
                const wd0 = Object.getOwnPropertyDescriptor(w, "0");
                const wdLen = Object.getOwnPropertyDescriptor(w, "length");
                const all = Object.getOwnPropertyDescriptors(w);
                const pa = new Proxy(a, {});
                const pd = Reflect.getOwnPropertyDescriptor(pa, "length");
                const pw = new Proxy(w, {});
                const pwd = Reflect.getOwnPropertyDescriptor(pw, "1");
                if (d.value !== 3 || d0.value !== i || d1 !== undefined || d2.value !== i + 2
                    || wd0.value !== "a" || wdLen.value !== 3 || all["2"].value !== ("" + (i % 10))
                    || pd.value !== 3 || pwd.value !== "b"
                    || Object.keys(a).join(",") !== "0,2,tag"
                    || Object.keys(w).join(",") !== "0,1,2,extra") {
                    throw new Error("BAD:" + i);
                }
                out.push(d.value + ":" + wdLen.value);
            }
            "OK:" + out.length + ":" + out[out.length - 1];
            "#,
        );
        assert_eq!(out, "OK:120:3:3", "stress_gc={stress_gc}");
    }
}

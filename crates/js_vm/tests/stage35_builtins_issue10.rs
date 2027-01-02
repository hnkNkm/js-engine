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

fn run_async_out(rt: &mut Runtime, realm: RealmId, body: &str) -> String {
    let wrapped = format!(
        "globalThis.__out = 'pending';\n(async () => {{\n{body}\n}})().catch((e) => {{\n  globalThis.__out = 'REJECTED:' + (e && e.message ? e.message : String(e));\n}});"
    );
    if let Err(e) = rt.eval_script(realm, &wrapped, false) {
        panic!("eval failed: {} for body:\n{body}", rt.format_error(&e));
    }
    rt.drain_microtasks(realm)
        .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
    eval_string(rt, realm, "globalThis.__out")
}

#[test]
fn issue10_typeof_repro_and_date_methods() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];
            out.push(typeof Date.prototype.getTimezoneOffset);
            out.push(typeof Date.prototype.setFullYear);
            out.push(typeof Date.prototype.setMonth);
            out.push(typeof Date.prototype.setDate);
            out.push(typeof Date.prototype.setHours);
            out.push(typeof Date.prototype.setMinutes);
            out.push(typeof Date.prototype.setSeconds);
            out.push(typeof Date.prototype.setMilliseconds);
            out.push(typeof Date.prototype.setYear);
            out.push(typeof Date.prototype.toGMTString);
            out.push(typeof Date.prototype.toLocaleDateString);
            out.push(typeof Date.prototype.toLocaleTimeString);

            const d = new Date(0);
            out.push(d.getTimezoneOffset());
            out.push(Number.isNaN(new Date(NaN).getTimezoneOffset()));
            out.push(err(() => Date.prototype.getTimezoneOffset.call({})));
            out.push(d.toGMTString() === d.toUTCString());
            out.push(d.toLocaleDateString() === d.toDateString());
            out.push(d.toLocaleTimeString() === d.toTimeString());
            out.push(new Date(NaN).toLocaleDateString());
            out.push(new Date(NaN).toLocaleTimeString());

            d.setFullYear(2000, 1, 29);
            out.push(d.toISOString());
            d.setMonth(11, 31);
            out.push(d.toISOString());
            d.setDate(1);
            out.push(d.toISOString());
            d.setHours(12, 30, 15, 250);
            out.push(d.toISOString());
            d.setMinutes(1, 2, 3);
            out.push(d.toISOString());
            d.setSeconds(4, 5);
            out.push(d.toISOString());
            d.setMilliseconds(6);
            out.push(d.toISOString());

            const overflow = new Date(Date.UTC(2020, 0, 31));
            overflow.setMonth(1);
            out.push(overflow.toISOString());
            const zeroDate = new Date(Date.UTC(2020, 0, 1));
            zeroDate.setDate(0);
            out.push(zeroDate.toISOString());
            const hourOverflow = new Date(Date.UTC(2020, 0, 1, 23, 0, 0));
            hourOverflow.setHours(25);
            out.push(hourOverflow.toISOString());

            const base = () => new Date(Date.UTC(2020, 5, 15, 10, 20, 30, 400));
            let t = base(); t.setFullYear(2021); out.push(t.toISOString());
            t = base(); t.setMonth(1); out.push(t.toISOString());
            t = base(); t.setDate(20); out.push(t.toISOString());
            t = base(); t.setHours(5); out.push(t.toISOString());
            t = base(); t.setMinutes(5); out.push(t.toISOString());
            t = base(); t.setSeconds(5); out.push(t.toISOString());
            t = base(); t.setMilliseconds(5); out.push(t.toISOString());

            const inv = new Date(NaN);
            out.push(Number.isNaN(inv.setDate(5)));
            const inv2 = new Date(NaN);
            inv2.setFullYear(2000);
            out.push(inv2.toISOString());

            const sy = base();
            sy.setYear(99);
            out.push(sy.toISOString());
            const sy2 = new Date(0);
            sy2.setYear(2001);
            out.push(sy2.toISOString());
            const sy3 = new Date(0);
            out.push(Number.isNaN(sy3.setYear(NaN)));
            const sy4 = new Date(NaN);
            sy4.setYear(2000);
            out.push(sy4.toISOString());
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "function|function|function|function|function|function|function|function|function|function|function|function|0|true|TypeError|true|true|true|Invalid Date|Invalid Date|2000-02-29T00:00:00.000Z|2000-12-31T00:00:00.000Z|2000-12-01T00:00:00.000Z|2000-12-01T12:30:15.250Z|2000-12-01T12:01:02.003Z|2000-12-01T12:01:04.005Z|2000-12-01T12:01:04.006Z|2020-03-02T00:00:00.000Z|2019-12-31T00:00:00.000Z|2020-01-02T01:00:00.000Z|2021-06-15T10:20:30.400Z|2020-02-15T10:20:30.400Z|2020-06-20T10:20:30.400Z|2020-06-15T05:20:30.400Z|2020-06-15T10:05:30.400Z|2020-06-15T10:20:05.400Z|2020-06-15T10:20:30.005Z|true|2000-01-01T00:00:00.000Z|1999-06-15T10:20:30.400Z|2001-01-01T00:00:00.000Z|true|2000-01-01T00:00:00.000Z",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn escape_unescape_and_string_annex_methods() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];
            out.push(typeof escape, typeof unescape);
            out.push(typeof String.prototype.localeCompare);
            out.push(typeof String.prototype.normalize);
            out.push(typeof String.prototype.toLocaleLowerCase, typeof String.prototype.toLocaleUpperCase);
            out.push(typeof String.prototype.isWellFormed, typeof String.prototype.toWellFormed);

            out.push(escape("ABC abc 123 @*_+-./"));
            out.push(escape("\u00e4"));
            out.push(escape("\u20ac"));
            out.push(escape("\ud83d\ude00"));
            out.push(escape("\ud800"));
            out.push(escape("\udc00"));
            out.push(escape("~!()'"));
            out.push(escape(undefined), escape(null), escape(123));
            out.push(err(() => escape(Symbol("x"))));
            out.push(unescape("%41%u0042%uD83D%uDE00"));
            out.push(unescape("%"), unescape("%4"), unescape("%zz"));
            out.push(unescape("%u12"), unescape("%uZZZZ"), unescape("%u00e9"));
            out.push(unescape("%25"));
            out.push(unescape("%uD800").length, unescape("%uD800").charCodeAt(0));
            out.push(unescape(undefined));

            out.push("a".localeCompare("b"), "b".localeCompare("a"), "abc".localeCompare("abc"));
            out.push("A".localeCompare("a"), "\ud800".localeCompare("\ue000"));
            out.push("\ud800".localeCompare("\ud800"));
            out.push(String.fromCharCode(0xD800, 0xDE00).localeCompare(String.fromCharCode(0xD800)));
            out.push("a".localeCompare(undefined));
            out.push("a".localeCompare("b", "ja", { sensitivity: "base" }));
            out.push(err(() => String.prototype.localeCompare.call(null, "a")));

            out.push("\u00e9".normalize(), "\u00e9".normalize("NFC"));
            out.push("\u00e9".normalize("NFD"), "\u00e9".normalize("NFKC"), "\u00e9".normalize("NFKD"));
            out.push("a\u0301".normalize("NFC") === "a\u0301");
            out.push("\ud83d".normalize().charCodeAt(0));
            out.push(err(() => "x".normalize("nfc")));
            out.push(err(() => "x".normalize(Symbol())));
            out.push(err(() => String.prototype.normalize.call(null)));
            out.push("x".normalize(undefined));

            out.push("AbC".toLocaleLowerCase(), "AbC".toLocaleUpperCase());
            out.push("\u0130\u00df\u00e9".toLocaleLowerCase() === "\u0130\u00df\u00e9".toLowerCase());
            out.push("\u0130\u00df\u00e9".toLocaleUpperCase() === "\u0130\u00df\u00e9".toUpperCase());
            out.push("a".toLocaleLowerCase("tr"), "a".toLocaleUpperCase("tr"));

            out.push("abc".isWellFormed(), "\ud83d\ude00".isWellFormed());
            out.push("a\ud800b".isWellFormed(), "a\udc00b".isWellFormed());
            out.push("\ude00\ud83d".isWellFormed());
            const wf = "a\ud800b\udc00c\ud83d\ude00".toWellFormed();
            out.push(wf.length, wf.charCodeAt(1), wf.charCodeAt(3), wf.charCodeAt(5), wf.charCodeAt(6));
            out.push("abc".toWellFormed() === "abc");
            out.push(err(() => String.prototype.isWellFormed.call(null)));
            out.push(err(() => String.prototype.toWellFormed.call(undefined)));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            r#"function|function|function|function|function|function|function|function|ABC%20abc%20123%20@*_+-./|%E4|%u20AC|%uD83D%uDE00|%uD800|%uDC00|%7E%21%28%29%27|undefined|null|123|TypeError|AB😀|%|%4|%zz|%u12|%uZZZZ|é|%|1|55296|undefined|-1|1|0|-1|-1|0|1|-1|-1|TypeError|é|é|é|é|é|true|55357|RangeError|TypeError|TypeError|x|abc|ABC|true|true|a|A|true|true|false|false|false|7|65533|65533|55357|56832|true|TypeError|TypeError"#,
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn typed_array_from_of_all_kinds_and_conversions() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];
            out.push(typeof Uint8Array.from, typeof Uint8Array.of);
            out.push(Uint8Array.from.length, Uint8Array.of.length);
            out.push(typeof Object.getPrototypeOf(Uint8Array).from);
            const kinds = [
              [Int8Array, [-2, 1, 3]],
              [Uint8Array, [2, 1, 3]],
              [Uint8ClampedArray, [2, 1, 3]],
              [Int16Array, [-2, 1, 3]],
              [Uint16Array, [2, 1, 3]],
              [Int32Array, [-2, 1, 3]],
              [Uint32Array, [2, 1, 3]],
              [Float32Array, [2, 1, 3]],
              [Float64Array, [2, 1, 3]],
              [BigInt64Array, [2n, 1n, 3n]],
              [BigUint64Array, [2n, 1n, 3n]],
            ];
            for (const [C, vals] of kinds) {
              const a = C.from(vals);
              const b = C.of(...vals);
              out.push(a instanceof C, b instanceof C, a.join(","), b.join(","));
              const m = C.from(vals, (v, i) => vals[vals.length - 1 - i]);
              out.push(m.join(","));
            }
            out.push(Uint8Array.from("12").join(","));
            out.push(Int32Array.from("123").join(","));
            out.push(Uint8Array.from([1, 2], function (v, i) { return v + i + this.base; }, { base: 10 }).join(","));
            out.push(Uint8Array.from(new Set([4, 5])).join(","));
            out.push(Uint8Array.from((function* () { yield 6; yield 7; })()).join(","));
            out.push(Uint8Array.from({ length: "2", 0: 1, 1: 2 }).join(","));
            out.push(Uint8Array.from(5).join(","));
            out.push(Uint8ClampedArray.from([300, -1, 1.5, 2.5]).join(","));
            out.push(Float64Array.from({ length: 2, 0: "3.5", 1: null }).join(","));
            out.push(Uint8Array.of("2", { valueOf() { return 3; } }).join(","));
            out.push(Uint8Array.of().length);
            out.push(BigInt64Array.from(["3", true]).join(","));
            out.push(BigUint64Array.of(-1n).join(","));
            out.push(err(() => BigInt64Array.from([1])));
            out.push(err(() => BigInt64Array.of(1)));
            out.push(err(() => Uint8Array.of(1n)));
            out.push(err(() => Uint8Array.of(Symbol())));
            out.push(err(() => Uint8Array.from(null)));
            out.push(err(() => Uint8Array.from(undefined)));
            out.push(err(() => Uint8Array.from([1], 2)));
            out.push(err(() => Uint8Array.from.call({}, [1, 2])));
            out.push(err(() => Uint8Array.from.call(function () { return {}; }, [1, 2])));
            out.push(err(() => Uint8Array.from.call(function () { return new Uint8Array(1); }, [1, 2])));
            function C(n) { seen = n; return new Uint8Array(n); }
            let seen = -1;
            out.push(Uint8Array.from.call(C, [7, 8]).join(","), seen);
            out.push(Uint8Array.of.call(C, 7, 8).join(","), seen);
            class X extends Uint8Array {}
            const sub = X.from([1, 2]);
            out.push(sub instanceof X, sub instanceof Uint8Array, sub.join(","));
            const subOf = X.of(3, 4);
            out.push(subOf instanceof X, subOf.join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "function|function|1|0|function|true|true|-2,1,3|-2,1,3|3,1,-2|true|true|2,1,3|2,1,3|3,1,2|true|true|2,1,3|2,1,3|3,1,2|true|true|-2,1,3|-2,1,3|3,1,-2|true|true|2,1,3|2,1,3|3,1,2|true|true|-2,1,3|-2,1,3|3,1,-2|true|true|2,1,3|2,1,3|3,1,2|true|true|2,1,3|2,1,3|3,1,2|true|true|2,1,3|2,1,3|3,1,2|true|true|2,1,3|2,1,3|3,1,2|true|true|2,1,3|2,1,3|3,1,2|1,2|1,2,3|11,13|4,5|6,7|1,2||255,0,2,2|3.5,0|2,3|0|3,1|18446744073709551615|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|7,8|2|7,8|2|true|true|1,2|true|3,4",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn typed_array_prototype_last_index_of_to_reversed_to_sorted_with() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];
            out.push(typeof Uint8Array.prototype.lastIndexOf);
            out.push(typeof Uint8Array.prototype.toReversed);
            out.push(typeof Uint8Array.prototype.toSorted);
            out.push(typeof Uint8Array.prototype.with);
            const kinds = [
              [Int8Array, [3, 1, 2]],
              [Uint8Array, [3, 1, 2]],
              [Uint8ClampedArray, [3, 1, 2]],
              [Int16Array, [3, 1, 2]],
              [Uint16Array, [3, 1, 2]],
              [Int32Array, [3, 1, 2]],
              [Uint32Array, [3, 1, 2]],
              [Float32Array, [3, 1, 2]],
              [Float64Array, [3, 1, 2]],
              [BigInt64Array, [3n, 1n, 2n]],
              [BigUint64Array, [3n, 1n, 2n]],
            ];
            for (const [C, vals] of kinds) {
              const a = C.from(vals);
              const rev = a.toReversed();
              const sorted = a.toSorted();
              const w = a.with(-1, vals[0]);
              out.push(a instanceof C, rev instanceof C, sorted instanceof C, w instanceof C);
              out.push(a.join(","), rev.join(","), sorted.join(","), w.join(","));
            }
            const li = new Int32Array([1, 2, 1, 3]);
            out.push(li.lastIndexOf(1), li.lastIndexOf(1, 1), li.lastIndexOf(1, 0));
            out.push(li.lastIndexOf(1, -2), li.lastIndexOf(1, -100), li.lastIndexOf(1, Infinity));
            out.push(li.lastIndexOf(1, -Infinity), li.lastIndexOf(1, NaN), li.lastIndexOf(9));
            out.push(new Float64Array([NaN, 1]).lastIndexOf(NaN));
            out.push(new BigInt64Array([1n, 2n, 1n]).lastIndexOf(1n));
            out.push(new Int32Array(0).lastIndexOf(1));
            out.push(err(() => Uint8Array.prototype.lastIndexOf.call({}, 1)));

            const fs = new Float64Array([NaN, 1, -0, 0]).toSorted();
            out.push(fs.join(","), 1 / fs[0], 1 / fs[1]);
            out.push(new Int32Array([3, 1, 2]).toSorted((a, b) => b - a).join(","));
            out.push(new Int32Array([3, 1, 2]).toSorted((a, b) => 0).join(","));
            out.push(new BigInt64Array([3n, 1n, 2n]).toSorted((a, b) => (a < b ? 1 : a > b ? -1 : 0)).join(","));
            out.push(err(() => new Int32Array([1]).toSorted(1)));

            const orig = new Int32Array([1, 2, 3]);
            const wneg = orig.with(-2, 9);
            out.push(orig.join(","), wneg.join(","), orig.with(0, 7).join(","));
            out.push(err(() => orig.with(3, 1)));
            out.push(err(() => orig.with(-4, 1)));
            out.push(err(() => new BigInt64Array([1n]).with(0, 1)));
            out.push(err(() => Uint8Array.prototype.with.call([], 0, 1)));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "function|function|function|function|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|true|true|true|true|3,1,2|2,1,3|1,2,3|3,1,3|2|0|0|2|-1|2|-1|0|-1|-1|2|-1|TypeError|0,0,1,NaN|-Infinity|Infinity|3,2,1|3,1,2|3,2,1|TypeError|1,2,3|1,9,3|7,2,3|RangeError|RangeError|TypeError|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn object_prototype_annex_b_accessors() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];
            out.push(typeof Object.prototype.__defineGetter__);
            out.push(typeof Object.prototype.__defineSetter__);
            out.push(typeof Object.prototype.__lookupGetter__);
            out.push(typeof Object.prototype.__lookupSetter__);
            const o = {};
            function g() { return 42; }
            let setv = 0;
            function s(v) { setv = v; }
            out.push(Object.prototype.__defineGetter__.call(o, "x", g) === undefined);
            const d = Object.getOwnPropertyDescriptor(o, "x");
            out.push(d.get === g, d.set === undefined, d.enumerable, d.configurable, o.x);
            out.push(Object.prototype.__defineSetter__.call(o, "y", s) === undefined);
            o.y = 7;
            out.push(setv);
            const dy = Object.getOwnPropertyDescriptor(o, "y");
            out.push(dy.get === undefined, dy.set === s, dy.enumerable, dy.configurable);

            const o2 = {};
            Object.prototype.__defineGetter__.call(o2, "z", g);
            Object.prototype.__defineSetter__.call(o2, "z", s);
            out.push(Object.prototype.__lookupGetter__.call(o2, "z") === g);
            out.push(Object.prototype.__lookupSetter__.call(o2, "z") === s);
            out.push(o2.z);
            o2.z = 5;
            out.push(setv);
            const p = Object.create(o2);
            out.push(Object.prototype.__lookupGetter__.call(p, "z") === g);
            out.push(Object.prototype.__lookupSetter__.call(p, "z") === s);
            const q = Object.create(p);
            Object.defineProperty(q, "z", { value: 1 });
            out.push(Object.prototype.__lookupGetter__.call(q, "z") === undefined);
            out.push(Object.prototype.__lookupSetter__.call(q, "z") === undefined);
            const r = {};
            Object.defineProperty(r, "d", { value: 1 });
            const pr = Object.create(r);
            out.push(Object.prototype.__lookupGetter__.call(pr, "d") === undefined);
            out.push(Object.prototype.__lookupGetter__.call({}, "missing") === undefined);
            out.push(Object.prototype.__lookupSetter__.call({}, "missing") === undefined);

            const n = {};
            Object.prototype.__defineGetter__.call(n, 3, g);
            out.push(Object.prototype.__lookupGetter__.call(n, "3") === g, n[3]);
            const sym = Symbol("k");
            const so = {};
            Object.prototype.__defineGetter__.call(so, sym, g);
            out.push(Object.prototype.__lookupGetter__.call(so, sym) === g, so[sym]);

            out.push(err(() => Object.prototype.__defineGetter__.call({}, "a", 1)));
            out.push(err(() => Object.prototype.__defineSetter__.call({}, "a", 1)));
            out.push(err(() => Object.prototype.__defineGetter__.call(null, "a", g)));
            out.push(err(() => Object.prototype.__defineSetter__.call(undefined, "a", g)));
            out.push(err(() => Object.prototype.__lookupGetter__.call(null, "a")));
            out.push(err(() => Object.prototype.__lookupSetter__.call(undefined, "a")));
            out.push(Object.prototype.__defineGetter__.call(1, "a", g) === undefined);
            out.push(Object.prototype.__lookupGetter__.call("abc", "length") === undefined);
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "function|function|function|function|true|true|true|true|true|42|true|7|true|true|true|true|true|true|42|5|true|true|true|true|true|true|true|true|42|true|42|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|true|true",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn array_from_async_async_iterables_mapfn_errors_and_constructors() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = run_async_out(
            &mut rt,
            realm,
            r#"
            const out = [];
            const p = Array.fromAsync([Promise.resolve(1), 2]);
            out.push("p=" + (p instanceof Promise));
            out.push("arr=" + (await p).join(","));
            out.push("map=" + (await Array.fromAsync([Promise.resolve(1), 2], async (x, i) => { await null; return x * 10 + i; })).join(","));
            out.push("thisarg=" + (await Array.fromAsync([1, 2], function (x) { return x + this.base; }, { base: 5 })).join(","));
            out.push("arrlike=" + (await Array.fromAsync({ length: 2, 0: Promise.resolve(3), 1: 4 })).join(","));
            out.push("str=" + (await Array.fromAsync("ab")).join(","));
            out.push("set=" + (await Array.fromAsync(new Set([7, 8]))).join(","));
            async function* ag() { yield 1; yield Promise.resolve(2); }
            out.push("ag=" + (await Array.fromAsync(ag())).join(","));
            function C() { this.x = 1; }
            const c = await Array.fromAsync.call(C, [1, 2]);
            out.push("custom=" + (c instanceof C) + ":" + c.length + ":" + c[0] + ":" + c[1] + ":" + c.x);
            out.push("nonctor=" + (await Array.fromAsync.call({}, [1, 2])).join(","));
            let e1;
            try { await Array.fromAsync([1], 2); } catch (e) { e1 = e; }
            out.push("badmap=" + (e1 instanceof TypeError));
            let e2;
            try { await Array.fromAsync(null); } catch (e) { e2 = e; }
            out.push("null=" + (e2 instanceof TypeError));
            const log = [];
            const src = {
              [Symbol.iterator]() {
                let i = 0;
                return {
                  next() { log.push("n" + i); return i < 2 ? { value: i++, done: false } : { done: true }; },
                  return() { log.push("r"); return { done: true }; },
                };
              },
            };
            let e3;
            try {
              await Array.fromAsync(src, (x) => { log.push("m" + x); if (x === 1) throw new Error("boom"); return x; });
            } catch (e) { e3 = e; }
            out.push("close=" + log.join(",") + ":" + (e3 && e3.message));
            const alog = [];
            const asrc = {
              [Symbol.asyncIterator]() {
                let i = 0;
                return {
                  next() { alog.push("n" + i); return Promise.resolve(i < 2 ? { value: i++, done: false } : { done: true }); },
                  return() { alog.push("r"); return Promise.resolve({ done: true }); },
                };
              },
            };
            let e4;
            try {
              await Array.fromAsync(asrc, (x) => { alog.push("m" + x); if (x === 1) throw new Error("aboom"); return x; });
            } catch (e) { e4 = e; }
            out.push("aclose=" + alog.join(",") + ":" + (e4 && e4.message));
            const glog = [];
            const gsrc = { length: 2, get 0() { glog.push("g0"); return 1; }, get 1() { glog.push("g1"); throw new Error("gboom"); } };
            let e5;
            try { await Array.fromAsync(gsrc); } catch (e) { e5 = e; }
            out.push("getter=" + glog.join(",") + ":" + (e5 && e5.message));
            let e6;
            try { await Array.fromAsync({ length: 1, 0: Promise.reject(new Error("pboom")) }); } catch (e) { e6 = e; }
            out.push("rejval=" + (e6 && e6.message));
            out.push("len=" + Array.fromAsync.length);
            globalThis.__out = out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "p=true|arr=1,2|map=10,21|thisarg=6,7|arrlike=3,4|str=a,b|set=7,8|ag=1,2|custom=true:2:1:2:1|nonctor=1,2|badmap=true|null=true|close=n0,m0,n1,m1,r:boom|aclose=n0,m0,n1,m1,r:aboom|getter=g0,g1:gboom|rejval=pboom|len=1",
            "stress_gc={stress_gc}"
        );
    }
}

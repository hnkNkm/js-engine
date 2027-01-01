use js_vm::{BufferHostHooks, Runtime};

fn eval(src: &str, stress_gc: bool) -> String {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    let realm = rt.default_realm();
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    rt.format_value(val)
}

fn eval_global(src: &str, global: &str, stress_gc: bool) -> String {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    let realm = rt.default_realm();
    rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    let v = rt.get_global_str(realm, global);
    rt.format_value(v)
}

#[test]
fn promise_combinators_and_aggregate_error() {
    let src = r#"
        let out = "";
        async function run() {
            function* gen() {
                yield Promise.resolve(1);
                yield 2;
                yield Promise.resolve(3);
            }
            const allRes = await Promise.all(gen());

            const settled = await Promise.allSettled([Promise.resolve(10), Promise.reject("bad")]);
            const settledStr = settled.map((r) =>
                r.status + ":" + (r.status === "fulfilled" ? r.value : r.reason)
            ).join(",");

            const anyOk = await Promise.any([Promise.reject("e1"), Promise.resolve("WIN"), Promise.reject("e2")]);

            let anyErr = "";
            try {
                await Promise.any([Promise.reject("x"), Promise.reject("y")]);
            } catch (e) {
                anyErr = e.name + ":" + e.errors.join(",") + ":" + (e instanceof AggregateError);
            }

            const manual = Promise.withResolvers();
            manual.resolve(99);
            const manualVal = await manual.promise;

            const tryOk = await Promise.try((a, b) => a + b, 20, 22);
            let tryErr = "";
            try {
                await Promise.try(() => { throw new TypeError("boom"); });
            } catch (e) {
                tryErr = e.name;
            }

            const badAll = await Promise.all(123).catch((e) => e.name);

            out = [allRes.join(","), settledStr, anyOk, anyErr, manualVal, tryOk, tryErr, badAll].join("|");
        }
        run();
    "#;
    let expected =
        "1,2,3|fulfilled:10,rejected:bad|WIN|AggregateError:x,y:true|99|42|TypeError|TypeError";
    assert_eq!(eval_global(src, "out", false), expected);
    assert_eq!(eval_global(src, "out", true), expected);
}

#[test]
fn es2023_array_methods_and_iterable_constructors() {
    let src = r#"
        const nums = [1, 2, 3, 4];
        const fm = nums.flatMap((x) => [x, x * 10]).join(",");
        const fl = nums.findLast((x) => x < 4);
        const fli = nums.findLastIndex((x) => x < 4);
        const rev = nums.toReversed().join(",");
        const sorted = [3, 1, 2].toSorted().join(",");
        const spliced = nums.toSpliced(1, 2, 99).join(",");
        const replaced = nums.with(-1, 42).join(",");

        let withErr = false;
        try { nums.with(10, 0); } catch (e) { withErr = e.name === "RangeError"; }

        function* pairs() { yield ["a", 1]; yield ["b", 2]; }
        function* vals() { yield 10; yield 10; yield 20; yield 30; }
        const fromGenMap = new Map(pairs());
        const fromGenSet = new Set(vals());
        const fromObjEntries = Object.fromEntries(fromGenMap);
        const fromArrayLike = Array.from({ 0: "p", 1: "q", length: 2 }, function(v) {
            return this.prefix + v;
        }, { prefix: "!" }).join(",");

        [
            nums.join(","), // original untouched
            fm, fl, fli, rev, sorted, spliced, replaced, withErr,
            fromGenMap.get("b"),
            fromGenSet.size,
            fromObjEntries.a,
            fromArrayLike,
        ].join("|");
    "#;
    let expected = "1,2,3,4|1,10,2,20,3,30,4,40|3|2|4,3,2,1|1,2,3|1,99,4|1,2,3,42|true|2|3|1|!p,!q";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn group_by_and_es2025_set_methods() {
    let src = r#"
        const items = [1, 2, 3, 4, 5, 6];
        const og = Object.groupBy(items, (x) => x % 2 === 0 ? "even" : "odd");
        const mg = Map.groupBy(items, (x) => x % 2);

        const a = new Set([1, 2, 3]);
        const b = new Set([2, 3, 4]);
        const u = [...a.union(b)].join(",");
        const inter = [...a.intersection(b)].join(",");
        const diff = [...a.difference(b)].join(",");
        const sym = [...a.symmetricDifference(b)].join(",");
        const sub = new Set([1, 2]).isSubsetOf(a);
        const sup = a.isSupersetOf(new Set([2, 3]));
        const disj = a.isDisjointFrom(new Set([9, 10]));

        [
            Object.getPrototypeOf(og) === null,
            og.even.join(","),
            og.odd.join(","),
            mg.get(0).join(","),
            u, inter, diff, sym, sub, sup, disj,
        ].join("|");
    "#;
    let expected = "true|2,4,6|1,3,5|2,4,6|1,2,3,4|2,3|1|1,4|true|true|true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn string_and_number_modern_methods() {
    let src = r#"
        const cp = String.fromCodePoint(65, 0x1F600);
        const r1 = "a1b2".replace(/(\d+)/, (m, g, off) => g + "@" + off);
        const r2 = "a1b2".replaceAll(/(\d+)/g, (m, g) => "[" + g + "]");
        const r3 = "foo-bar-foo".replaceAll("foo", (m, off) => m.toUpperCase() + off);
        const ma = [..."x1y22".matchAll(/(\d+)/g)].map((m) => m[1] + "@" + m.index).join(",");

        let maErr = false;
        try { "abc".matchAll(/a/); } catch (e) { maErr = e.name === "TypeError"; }

        const safe = Number.isSafeInteger(42) + ":" + Number.isSafeInteger(Number.MAX_SAFE_INTEGER + 1);
        const exp = (1234.5).toExponential(2);
        const prec = (123.456).toPrecision(4);
        const precZero = (0).toPrecision(3);
        const consts = Number.isFinite(Number.MAX_VALUE) + ":" + (Number.POSITIVE_INFINITY === Infinity);

        [cp.length, r1, r2, r3, ma, maErr, safe, exp, prec, precZero, consts].join("|");
    "#;
    let expected =
        "3|a1@1b2|a[1]b[2]|FOO0-bar-FOO8|1@1,22@3|true|true:false|1.23e+3|123.5|0.00|true:true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

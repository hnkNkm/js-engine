use js_vm::{AtomId, BufferHostHooks, HostObject, JsValue, RealmId, Runtime, TraceSink, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

fn eval_value(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    match rt.eval_script(realm, src, false) {
        Ok(v) => v,
        Err(e) => panic!("eval failed: {} for source:\n{src}", rt.format_error(&e)),
    }
}

fn eval_string(src: &str) -> String {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let val = eval_value(&mut rt, realm, src);
    rt.format_value(val)
}

fn eval_string_stress(src: &str) -> String {
    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let val = eval_value(&mut rt, realm, src);
    rt.format_value(val)
}

#[test]
fn math_extended_functions_and_constants() {
    let out = eval_string(
        r#"
        const close = (a, b) => Math.abs(a - b) < 1e-12;
        const results = [
            close(Math.SQRT1_2, 0.7071067811865476),
            close(Math.LN10, 2.302585092994046),
            close(Math.LOG2E, 1.4426950408889634),
            close(Math.LOG10E, 0.4342944819032518),
            close(Math.acos(0.5), 1.0471975511965979),
            close(Math.asin(0.5), 0.5235987755982989),
            close(Math.atan(1), Math.PI / 4),
            close(Math.atan2(1, 1), Math.PI / 4),
            Math.acosh(1) === 0,
            Math.asinh(0) === 0,
            Math.atanh(0) === 0,
            Math.cosh(0) === 1,
            Math.sinh(0) === 0,
            Math.tanh(0) === 0,
            Math.expm1(0) === 0,
            Math.log1p(0) === 0,
            Math.fround(1.1) === 1.100000023841858,
            Number.isNaN(Math.acos(2)),
            Number.isNaN(Math.asin(2)),
            Number.isNaN(Math.acosh(0)),
            Number.isNaN(Math.atanh(2)),
            Number.isNaN(Math.log1p(-2)),
            typeof Math.log10 === "function",
            typeof Math.log2 === "function",
            typeof Math.trunc === "function",
            typeof Math.sign === "function",
            typeof Math.imul === "function",
            Math.imul(0xffffffff, 5) === -5,
            Math.trunc(-3.7) === -3,
            Math.sign(-4) === -1,
            Math.log10(1000) === 3,
            Math.log2(8) === 3,
        ];
        results.every(Boolean);
        "#,
    );
    assert_eq!(out, "true");
}

#[test]
fn array_methods_work_on_generic_array_like_objects() {
    let out = eval_string(
        r#"
        const o = { 0: "a", 1: "b", 2: "c", length: 3 };
        const seen = [];
        Array.prototype.forEach.call(o, (v, i) => seen.push(i + ":" + v));
        const mapped = Array.prototype.map.call(o, (v, i) => v.toUpperCase() + i);
        const filtered = Array.prototype.filter.call(o, (v) => v !== "b");
        const reduced = Array.prototype.reduce.call(o, (acc, v) => acc + v, "");
        const reducedR = Array.prototype.reduceRight.call(o, (acc, v) => acc + v, "");
        const joined = Array.prototype.join.call(o, "-");
        const sliced = Array.prototype.slice.call(o, 1);
        const idx = Array.prototype.indexOf.call(o, "b");
        const inc = Array.prototype.includes.call(o, "c");
        const ev = Array.prototype.every.call(o, (v) => typeof v === "string");
        const sm = Array.prototype.some.call(o, (v) => v === "b");
        const found = Array.prototype.find.call(o, (v) => v === "c");
        const foundIdx = Array.prototype.findIndex.call(o, (v) => v === "b");
        const atv = Array.prototype.at.call(o, -1);
        const lastIdx = Array.prototype.lastIndexOf.call(o, "a");
        const findLast = Array.prototype.findLast.call(o, (v) => v !== "c");
        const findLastIdx = Array.prototype.findLastIndex.call(o, (v) => v === "b");

        const src = { 0: 1, 1: 2, length: 2 };
        const pushed = Array.prototype.push.call(src, 3);
        const popped = Array.prototype.pop.call(src);
        const shifted = Array.prototype.shift.call(src);
        const unshifted = Array.prototype.unshift.call(src, 0);
        const concatRes = Array.prototype.concat.call({ 0: "x", length: 1 }, ["y"]);

        const plain = [1, 2, 3];
        const fast = [
            plain.map((x) => x * 2).join(","),
            plain.filter((x) => x > 1).join(","),
            plain.reduce((a, b) => a + b, 0),
            plain.slice(-2).join(","),
        ].join(":");
        [
            seen.join(","),
            mapped.join(","),
            filtered.join(","),
            reduced,
            reducedR,
            joined,
            sliced.join(","),
            idx,
            inc,
            ev,
            sm,
            found,
            foundIdx,
            atv,
            lastIdx,
            findLast,
            findLastIdx,
            pushed,
            popped,
            shifted,
            unshifted,
            src.length,
            src[0],
            src[1],
            concatRes.join(","),
            fast,
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "0:a,1:b,2:c|A0,B1,C2|a,c|abc|cba|a-b-c|b,c|1|true|true|true|c|1|c|0|b|1|3|3|1|2|2|0|2|x,y|2,4,6:2,3:6:2,3"
    );

    let stress_out = eval_string_stress(
        r#"
        const o = { 0: "a", 1: "b", length: 2 };
        const mapped = Array.prototype.map.call(o, (v) => v + v);
        const reduced = Array.prototype.reduce.call(mapped, (a, b) => a + b, "");
        const slice = Array.prototype.slice.call({ 0: mapped[0], length: 1 });
        [mapped.join("-"), reduced, slice.join("")].join("|");
        "#,
    );
    assert_eq!(stress_out, "aa-bb|aabb|aa");
}

struct HostArrayLike {
    items: Vec<String>,
}

impl HostObject for HostArrayLike {
    fn type_name(&self) -> &str {
        "NodeList"
    }

    fn get_prop(
        &self,
        rt: &mut Runtime,
        _realm: RealmId,
        key: AtomId,
    ) -> Result<Option<JsValue>, VmError> {
        let k = rt.atoms.get(key).to_string();
        if k == "length" {
            return Ok(Some(JsValue::from_int32(self.items.len() as i32)));
        }
        if let Ok(idx) = k.parse::<usize>() {
            if let Some(item) = self.items.get(idx) {
                let v = rt.alloc_string_value(item);
                return Ok(Some(v));
            }
        }
        Ok(None)
    }

    fn trace(&self, _tracer: &mut dyn TraceSink) {}
}

#[test]
fn array_generic_methods_accept_host_object_array_like() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let list = rt.alloc_host_object(HostArrayLike {
        items: vec!["x".into(), "y".into(), "z".into()],
    });
    rt.set_global_str(realm, "list", list);
    let val = eval_value(
        &mut rt,
        realm,
        r#"
        const mapped = Array.prototype.map.call(list, (v, i) => v + i);
        const joined = Array.prototype.join.call(list, "-");
        const entries = [...Array.prototype.entries.call(list)]
            .map((e) => e.join(":"))
            .join(",");
        const found = Array.prototype.find.call(list, (v) => v === "y");
        const at = Array.prototype.at.call(list, -1);
        [
            mapped.join(","),
            joined,
            entries,
            found,
            at,
            Array.prototype.includes.call(list, "z"),
        ].join("|");
        "#,
    );
    assert_eq!(rt.format_value(val), "x0,y1,z2|x-y-z|0:x,1:y,2:z|y|z|true");
}

#[test]
fn array_copy_within_iterators_and_locale_string() {
    let out = eval_string(
        r#"
        const a = [1, 2, 3, 4, 5];
        const returned = a.copyWithin(0, 3);
        const same = returned === a;
        const overlap = [1, 2, 3, 4, 5].copyWithin(1, 0, 3).join(",");
        const obj = { 0: "a", 1: "b", 2: "c", 3: "d", length: 4 };
        Array.prototype.copyWithin.call(obj, 0, 2);
        const objAfter = [obj[0], obj[1], obj[2], obj[3]].join(",");

        const arr = [10, 20, 30];
        const keys = [...arr.keys()].join(",");
        const values = [...arr.values()].join(",");
        const entries = [...arr.entries()].map((e) => e.join(":")).join(",");
        const viaFrom = Array.from(arr.entries()).map((e) => e[0] + "+" + e[1]).join(",");
        const iter = arr.keys();
        const selfIter = iter[Symbol.iterator]() === iter;
        let first = iter.next();
        const firstPair = first.value + ":" + first.done;
        const iterObj = { 0: "p", 1: "q", length: 2 };
        const objKeys = [...Array.prototype.keys.call(iterObj)].join(",");
        const objValues = [...Array.prototype.values.call(iterObj)].join(",");
        const objEntries = [...Array.prototype.entries.call(iterObj)]
            .map((e) => e.join(":"))
            .join(",");
        const forOf = [];
        for (const v of arr) forOf.push(v);

        [
            a.join(","),
            same,
            overlap,
            objAfter,
            keys,
            values,
            entries,
            viaFrom,
            selfIter,
            firstPair,
            objKeys,
            objValues,
            objEntries,
            forOf.join(","),
            [1, 2, 3].toLocaleString(),
            [1, [2, 3]].toLocaleString(),
            Array.prototype.toLocaleString.call({ 0: "x", 1: "y", length: 2 }),
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "4,5,3,4,5|true|1,1,2,3,5|c,d,c,d|0,1,2|10,20,30|0:10,1:20,2:30|0+10,1+20,2+30|true|0:false|0,1|p,q|0:p,1:q|10,20,30|1,2,3|1,2,3|x,y"
    );
}

#[test]
fn typed_array_iterator_reduce_filter_sort_and_bigint() {
    let out = eval_string(
        r#"
        const sum = new Int32Array([1, 2, 3, 4]).reduce((a, b) => a + b, 0);
        const sumNoInit = new Int32Array([1, 2, 3, 4]).reduce((a, b) => a + b);
        const right = new Int32Array([1, 2, 3, 4]).reduceRight((a, b) => a - b);
        const rightInit = new Int32Array([1, 2, 3, 4]).reduceRight((a, b) => a - b, 10);
        let emptyReduceThrew = false;
        try {
            new Int32Array(0).reduce((a, b) => a + b);
        } catch (e) {
            emptyReduceThrew = e instanceof TypeError;
        }

        const filtered = new Uint8Array([1, 2, 3, 4, 5]).filter((x) => x % 2 === 1);
        const filteredIsU8 = filtered instanceof Uint8Array;
        const sorted = new Int32Array([10, 2, 1, 20]).sort();
        const sortedDesc = new Int32Array([1, 3, 2]).sort((a, b) => b - a);
        const sortedFloat = new Float64Array([NaN, 1, -Infinity, Infinity, 0]).sort();

        const ev = new Int32Array([2, 4, 6]).every((x) => x % 2 === 0);
        const sm = new Int32Array([1, 3, 4]).some((x) => x % 2 === 0);
        const found = new Int32Array([5, 6, 7, 8]).find((x) => x > 6);
        const foundIdx = new Int32Array([5, 6, 7, 8]).findIndex((x) => x > 6);
        const findLast = new Int32Array([5, 6, 7, 8]).findLast((x) => x < 8);
        const findLastIdx = new Int32Array([5, 6, 7, 8]).findLastIndex((x) => x < 8);
        const notFound = new Int32Array([1]).find((x) => x > 10) === undefined;

        const copy = new Int32Array([1, 2, 3, 4, 5]).copyWithin(0, 2, 4).join(",");
        const atEnd = new Int32Array([10, 20, 30]).at(-1);
        const atOut = new Int32Array([10]).at(5);

        const ta = new Int32Array([7, 8, 9]);
        const keys = [...ta.keys()].join(",");
        const values = [...ta.values()].join(",");
        const entries = [...ta.entries()].map((e) => e.join(":")).join(",");
        const selfIter = ta.values()[Symbol.iterator]().next().value;
        const negSlice = new Int32Array([1, 2, 3, 4]).slice(-2).join(",");
        const fillNeg = new Int32Array([1, 2, 3, 4]).fill(9, -2).join(",");

        const bi = new BigInt64Array([3n, 1n, 2n]);
        const biSorted = bi.sort();
        const biSum = new BigInt64Array([1n, 2n, 3n, 4n]).reduce((a, b) => a + b, 0n);
        const biRight = new BigInt64Array([1n, 2n, 3n]).reduceRight((a, b) => a - b);
        const biFilter = new BigUint64Array([1n, 2n, 3n, 4n]).filter((x) => x % 2n === 0n);
        const biEvery = new BigInt64Array([2n, 4n]).every((x) => x % 2n === 0n);
        const biFind = new BigInt64Array([1n, 5n, 9n]).find((x) => x > 5n);
        const biKeys = [...new BigInt64Array([1n, 2n]).keys()].join(",");
        const biEntries = [...new BigInt64Array([7n]).entries()]
            .map((e) => e[0] + ":" + e[1].toString())
            .join(",");

        [
            sum,
            sumNoInit,
            right,
            rightInit,
            emptyReduceThrew,
            filtered.join(","),
            filteredIsU8,
            sorted.join(","),
            sortedDesc.join(","),
            sortedFloat.join(","),
            ev,
            sm,
            found,
            foundIdx,
            findLast,
            findLastIdx,
            notFound,
            copy,
            atEnd,
            atOut === undefined,
            keys,
            values,
            entries,
            selfIter,
            negSlice,
            fillNeg,
            biSorted.join(","),
            biSum,
            biRight,
            biFilter.join(","),
            biEvery,
            biFind,
            biKeys,
            biEntries,
            new Uint8Array([1, 2, 3]).toString(),
            new Int32Array([4, 5]).toString(),
            ArrayBuffer.isView(new Int32Array(1)),
            ArrayBuffer.isView(new DataView(new ArrayBuffer(4))),
            ArrayBuffer.isView([]),
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "10|10|-2|0|true|1,3,5|true|1,2,10,20|3,2,1|-Infinity,0,1,Infinity,NaN|true|true|7|2|7|2|true|3,4,3,4,5|30|true|0,1,2|7,8,9|0:7,1:8,2:9|7|3,4|1,2,9,9|1,2,3|10|0|2,4|true|9|0,1|0:7|1,2,3|4,5|true|true|false"
    );

    let stress_out = eval_string_stress(
        r#"
        const ta = new BigInt64Array([5n, 1n, 3n]);
        const filtered = new BigUint64Array([1n, 2n, 3n, 4n]).filter((x) => x % 2n === 0n);
        const entries = [...ta.entries()].map((e) => e[0] + ":" + e[1].toString()).join(",");
        [ta.slice().sort().join(","), filtered.join(","), entries].join("|");
        "#,
    );
    assert_eq!(stress_out, "1,3,5|2,4|0:5,1:1,2:3");
}

#[test]
fn error_cause_and_string_number_boolean_value_of() {
    let out = eval_string(
        r#"
        const e = new Error("boom", { cause: { code: 7 } });
        const hasCause = Object.prototype.hasOwnProperty.call(e, "cause");
        const desc = Object.getOwnPropertyDescriptor(e, "cause");
        const te = new TypeError("bad", { cause: undefined });
        const plain = new Error("x");
        const inheritedOpts = Object.create({ cause: "inherited" });
        const viaProto = new Error("p", inheritedOpts);
        const agg = new AggregateError([1, 2], "agg", { cause: "root" });
        let stackOk = typeof e.stack === "string" && e.stack.indexOf("Error: boom") === 0;
        const indirect = TypeError("indirect", { cause: "c" });

        const values = [
            e.message,
            e.cause.code,
            hasCause,
            desc.enumerable,
            desc.writable,
            desc.configurable,
            stackOk,
            "cause" in te,
            te.cause === undefined,
            "cause" in plain,
            viaProto.cause,
            agg.cause,
            agg.message,
            agg.errors.join(","),
            indirect.name,
            indirect.cause,
            "abc".valueOf(),
            (42).valueOf(),
            false.valueOf(),
            Object.prototype.toLocaleString.call({ toString() { return "custom"; } }),
            [1, 2].toLocaleString(),
            String.prototype.toString.call("abc"),
        ];
        values.join("|");
        "#,
    );
    assert_eq!(
        out,
        "boom|7|true|false|true|true|true|true|true|false|inherited|root|agg|1,2|TypeError|c|abc|42|false|custom|1,2|abc"
    );
}

#[test]
fn date_string_formats_and_utc_setters() {
    let out = eval_string(
        r#"
        const d = new Date(0);
        const utc = d.toUTCString();
        const dateStr = d.toDateString();
        const timeStr = d.toTimeString();
        d.setUTCFullYear(2000, 1, 29);
        const iso1 = d.toISOString();
        d.setUTCHours(12, 30, 15, 250);
        const iso2 = d.toISOString();
        d.setUTCMonth(11, 31);
        const iso3 = d.toISOString();
        d.setUTCDate(1);
        const iso4 = d.toISOString();
        d.setUTCMinutes(1, 2, 3);
        const iso5 = d.toISOString();
        d.setUTCSeconds(4, 5);
        const iso6 = d.toISOString();
        d.setUTCMilliseconds(6);
        const iso7 = d.toISOString();

        const invalid = new Date(NaN);
        const invalidUtc = invalid.toUTCString();
        const invalidSetter = invalid.setUTCDate(5);
        const bad2 = new Date(NaN);
        bad2.setUTCFullYear(2000);
        const badIso = bad2.toISOString();

        [
            utc,
            dateStr,
            timeStr,
            Number.isNaN(invalidSetter),
            invalidUtc,
            iso1,
            iso2,
            iso3,
            iso4,
            iso5,
            iso6,
            iso7,
            badIso,
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "Thu, 01 Jan 1970 00:00:00 GMT|Thu Jan 01 1970|00:00:00 GMT+0000 (Coordinated Universal Time)|true|Invalid Date|2000-02-29T00:00:00.000Z|2000-02-29T12:30:15.250Z|2000-12-31T12:30:15.250Z|2000-12-01T12:30:15.250Z|2000-12-01T12:01:02.003Z|2000-12-01T12:01:04.005Z|2000-12-01T12:01:04.006Z|2000-01-01T00:00:00.000Z"
    );
}

/*---
description: structuredClone preserves Error metadata and builtin types while rejecting uncloneables
features: [structuredClone, Map, Set, Date, RegExp, Error, ArrayBuffer, TypedArray]
---*/
const inner = { n: 1 };
const err = new TypeError("boom", { cause: inner });
err.stack = "custom-stack";
err.code = 42;
err.self = err;
const ec = structuredClone(err);
assert.sameValue(ec !== err, true);
assert.sameValue(ec instanceof TypeError, true);
assert.sameValue(ec.name, "TypeError");
assert.sameValue(ec.message, "boom");
assert.sameValue(ec.stack, "custom-stack");
assert.sameValue(ec.cause !== inner && ec.cause.n === 1, true);
assert.sameValue(ec.code, 42);
assert.sameValue(ec.self === ec, true);

const shared = new ArrayBuffer(8);
new Uint8Array(shared)[0] = 9;
const ta = new Int32Array(shared);
const dv = new DataView(shared);
const obj = {
    d: new Date(1700000000000),
    re: /abc/gi,
    m: new Map([["k", { v: 1 }]]),
    s: new Set([1, 2, 3]),
    buf: shared,
    ta: ta,
    dv: dv,
    arr: [1, 2],
};
obj.self = obj;
obj.ta2 = obj.ta;
const c = structuredClone(obj);
assert.sameValue(c !== obj && c.self === c, true);
assert.sameValue(c.d !== obj.d && c.d.getTime() === 1700000000000, true);
assert.sameValue(c.re !== obj.re && c.re.source === "abc" && c.re.flags === "gi", true);
assert.sameValue(c.m.get("k").v, 1);
assert.sameValue(c.s.size, 3);
assert.sameValue(c.buf !== shared && c.buf.byteLength === 8, true);
assert.sameValue(c.ta.buffer === c.buf && c.dv.buffer === c.buf && c.ta2 === c.ta, true);
assert.sameValue(c.ta[0], 9);
c.arr[0] = 10;
assert.sameValue(obj.arr[0], 1);

assert.throws(TypeError, function () { structuredClone(function () {}); });
assert.throws(TypeError, function () { structuredClone(Symbol("s")); });
assert.throws(TypeError, function () { structuredClone({ x: Symbol("s") }); });
assert.throws(TypeError, function () { structuredClone(new WeakMap()); });
assert.throws(TypeError, function () { structuredClone(new WeakSet()); });
assert.throws(TypeError, function () { structuredClone(new WeakRef({})); });
assert.throws(TypeError, function () { structuredClone(Promise.resolve(1)); });
assert.throws(TypeError, function () { structuredClone(new Proxy({}, {})); });

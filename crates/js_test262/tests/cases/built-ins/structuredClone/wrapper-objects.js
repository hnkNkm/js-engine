/*---
description: JSON and structuredClone handle Number, Boolean, and Symbol wrapper objects
---*/
const n = new Number(2);
const b = new Boolean(false);
const s = Object(Symbol("x"));

assert.sameValue(JSON.stringify(n), "2");
assert.sameValue(JSON.stringify(b), "false");
assert.sameValue(JSON.stringify(s), "{}");
assert.sameValue(JSON.stringify({ n, b }), "{\"n\":2,\"b\":false}");

const cn = structuredClone(n);
assert.sameValue(typeof cn, "object");
assert.sameValue(cn instanceof Number, true);
assert.sameValue(cn !== n, true);
assert.sameValue(cn.valueOf(), 2);

const cb = structuredClone(b);
assert.sameValue(typeof cb, "object");
assert.sameValue(cb instanceof Boolean, true);
assert.sameValue(cb !== b, true);
assert.sameValue(cb.valueOf(), false);

const cloned = structuredClone([new Number(3), new Boolean(true)]);
assert.sameValue(cloned[0] instanceof Number, true);
assert.sameValue(cloned[0].valueOf(), 3);
assert.sameValue(cloned[1] instanceof Boolean, true);
assert.sameValue(cloned[1].valueOf(), true);

/*---
description: Error constructors support options.cause and preserve stack
---*/
const e = new Error("boom", { cause: { code: 7 } });
assert.sameValue(e.message, "boom");
assert.sameValue(e.cause.code, 7);
assert.sameValue(Object.prototype.hasOwnProperty.call(e, "cause"), true);
const desc = Object.getOwnPropertyDescriptor(e, "cause");
assert.sameValue(desc.enumerable, false);
assert.sameValue(desc.writable, true);
assert.sameValue(desc.configurable, true);
assert.sameValue(typeof e.stack, "string");
assert.sameValue(e.stack.indexOf("Error: boom"), 0);

const te = new TypeError("bad", { cause: undefined });
assert.sameValue("cause" in te, true);
assert.sameValue(te.cause, undefined);

const plain = new Error("plain");
assert.sameValue("cause" in plain, false);

const inheritedOptions = Object.create({ cause: "inherited" });
const viaProto = new Error("proto", inheritedOptions);
assert.sameValue(viaProto.cause, "inherited");

const agg = new AggregateError([1, 2], "agg", { cause: "root" });
assert.sameValue(agg.cause, "root");
assert.sameValue(agg.errors.length, 2);

const indirect = TypeError("indirect", { cause: "c" });
assert.sameValue(indirect.name, "TypeError");
assert.sameValue(indirect.cause, "c");

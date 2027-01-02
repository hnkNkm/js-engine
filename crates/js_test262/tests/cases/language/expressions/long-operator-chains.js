/*---
description: Long left-associative binary, logical, and comma chains preserve result, short-circuiting, and evaluation order
---*/
assert.sameValue(eval(Array.from({ length: 300 }, () => "1").join("+")), 300);
assert.sameValue(eval(Array.from({ length: 300 }, () => "0").join("||") + "||99"), 99);
assert.sameValue(eval(Array.from({ length: 300 }, () => "1").join("&&") + "&&0"), 0);
assert.sameValue(eval(Array.from({ length: 300 }, (_, i) => String(i)).join(",")), 299);

let calls = 0;
const r = (v) => {
    calls++;
    return v;
};
assert.sameValue(r(0) || r(0) || r(5) || r(99), 5);
assert.sameValue(calls, 3);

let andCalls = 0;
const a = (v) => {
    andCalls++;
    return v;
};
assert.sameValue(a(1) && a(2) && a(0) && a(3), 0);
assert.sameValue(andCalls, 3);

const order = [];
const t = (v) => {
    order.push(v);
    return v;
};
assert.sameValue(t(10) - t(3) + t(2) * t(4) / t(2), 11);
assert.sameValue(order.join(","), "10,3,2,4,2");
assert.sameValue((0 || 1) && (2 || 3) || 4, 2);
assert.sameValue((1 && 0) || (2 && 3), 3);

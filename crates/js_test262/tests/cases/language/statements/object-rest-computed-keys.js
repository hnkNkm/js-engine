/*---
description: Object rest destructuring excludes computed, static, numeric, and symbol keys in declaration and assignment patterns
features: [Symbol]
---*/
const k = "a";
const { [k]: val = 5, ...rest } = { a: 10, b: 20, c: 30 };
assert.sameValue(val, 10);
assert.sameValue(JSON.stringify(rest), '{"b":20,"c":30}');

let v, r;
({ [k]: v = 7, ...r } = { a: 11, b: 22, d: 44 });
assert.sameValue(v, 11);
assert.sameValue(JSON.stringify(r), '{"b":22,"d":44}');
({ [k]: v = 7, ...r } = { b: 22 });
assert.sameValue(v, 7);
assert.sameValue(JSON.stringify(r), '{"b":22}');

let calls = 0;
const keyObj = {
    toString() {
        calls++;
        return "b";
    },
};
const { [keyObj]: bv, ...rr } = { a: 1, b: 2, c: 3 };
assert.sameValue(bv, 2);
assert.sameValue(calls, 1);
assert.sameValue(JSON.stringify(rr), '{"a":1,"c":3}');

const sym = Symbol("s");
const { [sym]: sv, [2]: two, ...sr } = { 1: "one", 2: "two", [sym]: "s", x: "x" };
assert.sameValue(sv, "s");
assert.sameValue(two, "two");
assert.sameValue(JSON.stringify(sr), '{"1":"one","x":"x"}');
assert.sameValue(Object.getOwnPropertySymbols(sr).length, 0);

const log = [];
const src = {};
Object.defineProperty(src, "a", { enumerable: true, get() { log.push("a"); return 1; } });
Object.defineProperty(src, "b", { enumerable: true, get() { log.push("b"); return 2; } });
const { ["a"]: av, ...ar } = src;
assert.sameValue(av, 1);
assert.sameValue(JSON.stringify(ar), '{"b":2}');
assert.sameValue(log.join(","), "a,b");

function take({ [k]: x, ...y }) {
    return x + ":" + JSON.stringify(y);
}
assert.sameValue(take({ a: 1, b: 2 }), '1:{"b":2}');

const nested = { a: { x: 1, y: 2 }, b: 3 };
const { a: { ["x"]: nx, ...innerRest }, ...outerRest } = nested;
assert.sameValue(nx, 1);
assert.sameValue(JSON.stringify(innerRest), '{"y":2}');
assert.sameValue(JSON.stringify(outerRest), '{"b":3}');

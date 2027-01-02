/*---
description: JSON.stringify replacer/toJSON and JSON.parse preserve lone-surrogate strings exactly
---*/
const HI = "\uD801";

assert.sameValue(
    JSON.stringify({ a: 1, b: 2 }, (k, v) => (k === "a" ? HI : v)),
    "{\"a\":\"\\ud801\",\"b\":2}"
);
assert.sameValue(
    JSON.stringify({ a: 1 }, function (k, v) {
        return k === "" ? (this[""] && this[""].a === 1 ? "root:" + HI : "bad") : v;
    }),
    "\"root:\\ud801\""
);
const keys = [];
const obj = { a: { toJSON(k) { keys.push(k); return HI; } } };
assert.sameValue(JSON.stringify(obj), "{\"a\":\"\\ud801\"}");
assert.sameValue(keys.join(","), "a");
assert.sameValue(JSON.stringify({ toJSON(k) { return k + ":" + HI; } }), "\":\\ud801\"");
assert.sameValue(
    JSON.stringify({ a: HI, b: 2, c: 3 }, ["a", "b", "a", new String("c"), 2]),
    "{\"a\":\"\\ud801\",\"b\":2,\"c\":3}"
);
assert.sameValue(
    JSON.stringify([1, 2], (k, v) => (k === "1" ? HI : v)),
    "[1,\"\\ud801\"]"
);
assert.sameValue(
    JSON.stringify({ a: 1, b: 2 }, (k, v) => (k === "a" ? undefined : v)),
    "{\"b\":2}"
);

assert.sameValue(JSON.parse({ toString() { return "\"" + HI + "\""; } }), HI);
assert.sameValue(JSON.parse("\"" + HI + "\""), HI);
assert.sameValue(JSON.parse("\"\\uD801\""), HI);
const parsed = JSON.parse("{\"" + HI + "\":9}");
assert.sameValue(Object.keys(parsed)[0], HI);
assert.sameValue(parsed[HI], 9);

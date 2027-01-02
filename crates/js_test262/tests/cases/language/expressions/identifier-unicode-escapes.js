/*---
description: Unicode escapes in identifiers, property names, labels, and private names
---*/
const o = { \u0275prov: 1 };
assert.sameValue(o.\u0275prov, 1);
assert.sameValue(o["ɵprov"], 1);
const \u0061bc = 5;
assert.sameValue(abc, 5);
const \u{1D49C} = 7;
assert.sameValue(\u{1D49C}, 7);
let hit = false;
\u006cbl: while (true) {
    hit = true;
    break \u006cbl;
}
assert.sameValue(hit, true);
class Box {
    #\u0078 = 42;
    get() {
        return this.#\u0078;
    }
}
assert.sameValue(new Box().get(), 42);
const target = {};
target.\u0069f = 9;
assert.sameValue(target.if, 9);
assert.sameValue(({ \u0275prov: 3 }).\u0275prov, 3);

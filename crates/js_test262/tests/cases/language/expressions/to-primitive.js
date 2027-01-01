/*---
description: Symbol.toPrimitive customizes object coercion
features: [Symbol.toPrimitive]
---*/
const obj = {
    [Symbol.toPrimitive](hint) {
        if (hint === "number") return 10;
        if (hint === "string") return "ten";
        return 5;
    },
};
assert.sameValue(+obj, 10);
assert.sameValue(String(obj), "ten");
assert.sameValue(obj + 1, 6);

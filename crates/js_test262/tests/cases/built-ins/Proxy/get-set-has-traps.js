/*---
description: Proxy get, set, and has traps
features: [Proxy]
---*/
const target = { a: 1 };
const p = new Proxy(target, {
    get(t, k) {
        return k in t ? t[k] * 10 : -1;
    },
    set(t, k, v) {
        t[k] = v + 1;
        return true;
    },
    has(t, k) {
        return k === "virtual" || k in t;
    },
});
assert.sameValue(p.a, 10);
assert.sameValue(p.missing, -1);
p.b = 4;
assert.sameValue(target.b, 5);
assert.sameValue("virtual" in p, true);

/*---
description: for-in and object spread route through ownKeys, descriptor, and get proxy traps
---*/
const log = [];
const target = { a: 1, b: 2 };
const proxy = new Proxy(target, {
    ownKeys(t) {
        log.push("ownKeys");
        return Reflect.ownKeys(t);
    },
    getOwnPropertyDescriptor(t, k) {
        log.push("gopd:" + k);
        return Reflect.getOwnPropertyDescriptor(t, k);
    },
    get(t, k, r) {
        log.push("get:" + k);
        return Reflect.get(t, k, r);
    }
});

const keys = [];
for (const k in proxy) keys.push(k);
assert.sameValue(keys.join(","), "a,b");
assert.sameValue(log.join("|"), "ownKeys|gopd:a|gopd:b");

log.length = 0;
const spread = { ...proxy };
assert.sameValue(spread.a, 1);
assert.sameValue(spread.b, 2);
assert.sameValue(log.join("|"), "ownKeys|gopd:a|get:a|gopd:b|get:b");

const hiddenTarget = { visible: 1 };
Object.defineProperty(hiddenTarget, "hidden", { value: 2, enumerable: false });
const hiddenProxy = new Proxy(hiddenTarget, {
    ownKeys() { return ["visible", "hidden", "missing"]; },
    getOwnPropertyDescriptor(t, k) {
        if (k === "missing") return undefined;
        return Reflect.getOwnPropertyDescriptor(t, k);
    }
});
const visibleKeys = [];
for (const k in hiddenProxy) visibleKeys.push(k);
assert.sameValue(visibleKeys.join(","), "visible");

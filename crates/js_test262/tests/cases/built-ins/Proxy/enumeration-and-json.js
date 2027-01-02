/*---
description: Object enumeration, assign, defineProperty, and JSON.stringify respect Proxy traps
features: [Proxy, Reflect]
---*/
const sym = Symbol("s");
const base = { a: 1, hidden: 2 };
Object.defineProperty(base, "hidden", { value: 2, enumerable: false });
const handler = {
    ownKeys() { return ["a", "virtual", sym, "hidden"]; },
    getOwnPropertyDescriptor(t, k) {
        if (k === "virtual") {
            return { value: 9, writable: true, enumerable: true, configurable: true };
        }
        if (k === sym) {
            return { value: "S", writable: true, enumerable: true, configurable: true };
        }
        return Reflect.getOwnPropertyDescriptor(t, k);
    },
    get(t, k, r) {
        if (k === "virtual") return 99;
        if (k === sym) return "S";
        return Reflect.get(t, k, r);
    },
    defineProperty(t, k, d) { return Reflect.defineProperty(t, k, d); },
};
const p = new Proxy(base, handler);
assert.sameValue(Object.keys(p).join(","), "a,virtual");
assert.sameValue(Object.values(p).join(","), "1,99");
assert.sameValue(Object.entries(p).map(function (e) { return e[0] + ":" + e[1]; }).join(","), "a:1,virtual:99");
assert.sameValue(Object.getOwnPropertyNames(p).join(","), "a,virtual,hidden");
assert.sameValue(Object.getOwnPropertySymbols(p).length, 1);
assert.sameValue(Object.getOwnPropertyDescriptor(p, "a").value, 1);
const descs = Object.getOwnPropertyDescriptors(p);
assert.sameValue(descs.virtual.value, 9);
assert.sameValue(descs[sym].value, "S");
assert.sameValue(JSON.stringify(p), "{\"a\":1,\"virtual\":99}");
const copy = Object.assign({}, p);
assert.sameValue(copy.a, 1);
assert.sameValue(copy.virtual, 99);
assert.sameValue(copy[sym], "S");
Object.defineProperty(p, "fresh", { value: 5, writable: true, enumerable: true, configurable: true });
assert.sameValue(base.fresh, 5);

const extTarget = {};
const extProxy = new Proxy(extTarget, {
    isExtensible(t) { return Reflect.isExtensible(t); },
    preventExtensions(t) { Reflect.preventExtensions(t); return true; },
});
extProxy.x = 1;
assert.sameValue(Object.isExtensible(extProxy), true);
Object.preventExtensions(extProxy);
assert.sameValue(Object.isExtensible(extProxy), false);
assert.throws(TypeError, function () { Object.defineProperty(extProxy, "y", { value: 2 }); });

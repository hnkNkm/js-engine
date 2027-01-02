/*---
description: Proxy traps, Reflect forwarding, core invariants, and revocation
features: [Proxy, Reflect]
---*/
const target = { a: 1 };
Object.defineProperty(target, "fixed", {
    value: 7,
    writable: false,
    configurable: false,
    enumerable: true,
});
const calls = [];
const handler = {
    get(t, k, r) { calls.push("get"); return Reflect.get(t, k, r); },
    set(t, k, v, r) { calls.push("set"); return Reflect.set(t, k, v, r); },
    has(t, k) { calls.push("has"); return Reflect.has(t, k); },
    deleteProperty(t, k) { calls.push("del"); return Reflect.deleteProperty(t, k); },
    ownKeys(t) { calls.push("ownKeys"); return Reflect.ownKeys(t); },
    getOwnPropertyDescriptor(t, k) {
        calls.push("gopd");
        return Reflect.getOwnPropertyDescriptor(t, k);
    },
    defineProperty(t, k, d) {
        calls.push("def");
        return Reflect.defineProperty(t, k, d);
    },
    getPrototypeOf(t) { calls.push("gpo"); return Reflect.getPrototypeOf(t); },
    get isExtensible() { return function (t) { calls.push("ext"); return Reflect.isExtensible(t); }; },
};
const p = new Proxy(target, handler);
assert.sameValue(Reflect.get(p, "a", p), 1);
assert.sameValue(Reflect.set(p, "b", 2, p), true);
assert.sameValue(Reflect.has(p, "b"), true);
assert.sameValue(Reflect.deleteProperty(p, "b"), true);
assert.sameValue(Reflect.getOwnPropertyDescriptor(p, "a").value, 1);
assert.sameValue(Reflect.defineProperty(p, "c", { value: 3, writable: true, enumerable: true, configurable: true }), true);
assert.sameValue(Reflect.getPrototypeOf(p), Object.prototype);
assert.sameValue(Reflect.isExtensible(p), true);
assert.sameValue(Reflect.ownKeys(p).indexOf("a") >= 0, true);
["get", "set", "has", "del", "ownKeys", "gopd", "def", "gpo", "ext"].forEach(function (name) {
    assert.sameValue(calls.indexOf(name) >= 0, true, "trap " + name);
});

const accTarget = { get x() { return this.v; } };
assert.sameValue(Reflect.get(new Proxy(accTarget, {}), "x", { v: 41 }), 41);

assert.throws(TypeError, function () {
    return new Proxy(target, { get() { return 999; } }).fixed;
});
assert.throws(TypeError, function () {
    return Reflect.set(new Proxy(target, { set() { return true; } }), "fixed", 8);
});
assert.throws(TypeError, function () {
    return Reflect.has(new Proxy(target, { has() { return false; } }), "fixed");
});
assert.throws(TypeError, function () {
    return Reflect.deleteProperty(new Proxy(target, { deleteProperty() { return true; } }), "fixed");
});
assert.throws(TypeError, function () {
    return Reflect.ownKeys(new Proxy(target, { ownKeys() { return ["a"]; } }));
});
assert.throws(TypeError, function () {
    return Reflect.getOwnPropertyDescriptor(new Proxy(target, {
        getOwnPropertyDescriptor() { return undefined; },
    }), "fixed");
});
assert.throws(TypeError, function () {
    return Reflect.getOwnPropertyDescriptor(new Proxy(target, {
        getOwnPropertyDescriptor() {
            return { value: 8, writable: false, enumerable: true, configurable: false };
        },
    }), "fixed");
});
const nonext = {};
Object.preventExtensions(nonext);
assert.throws(TypeError, function () {
    return Reflect.defineProperty(new Proxy(nonext, { defineProperty() { return true; } }), "x", { value: 1 });
});
assert.throws(TypeError, function () {
    return Reflect.isExtensible(new Proxy({}, { isExtensible() { return false; } }));
});
assert.throws(TypeError, function () {
    return Reflect.preventExtensions(new Proxy({}, { preventExtensions() { return true; } }));
});

const fnProxy = new Proxy(function (a) { return a + 1; }, {
    apply(t, thisArg, args) { return Reflect.apply(t, thisArg, args) * 2; },
    construct(t, args, newTarget) { return { n: args[0], nt: newTarget === fnProxy }; },
});
assert.sameValue(fnProxy(2), 6);
const made = new fnProxy(5);
assert.sameValue(made.n, 5);
assert.sameValue(made.nt, true);
assert.throws(TypeError, function () {
    return Reflect.apply(new Proxy({}, { apply() { return 1; } }), undefined, []);
});
assert.throws(TypeError, function () {
    return Reflect.construct(new Proxy(Math.max, { construct() { return {}; } }), []);
});

const rev = Proxy.revocable(function () {}, {});
rev.revoke();
assert.throws(TypeError, function () { return Reflect.get(rev.proxy, "x"); });
assert.throws(TypeError, function () { return Reflect.ownKeys(rev.proxy); });
assert.throws(TypeError, function () { return Reflect.apply(rev.proxy, null, []); });
assert.throws(TypeError, function () { return Object.keys(rev.proxy); });

/*---
description: Weak collections and WeakRef do not retain unreachable keys/values after GC
features: [WeakMap, WeakSet, WeakRef]
---*/
let deadKeyRef;
let deadValRef;
let wsKeyRef;
let wrRef;
globalThis.__wmDead = new WeakMap();
globalThis.__wsDead = new WeakSet();
(function() {
    let k = {};
    let v = {};
    deadKeyRef = new WeakRef(k);
    deadValRef = new WeakRef(v);
    __wmDead.set(k, v);
    let wk = [];
    wsKeyRef = new WeakRef(wk);
    __wsDead.add(wk);
    let target = { tag: 1 };
    wrRef = new WeakRef(target);
    k = null;
    v = null;
    wk = null;
    target = null;
})();
$262.gc();
assert.sameValue(deadKeyRef.deref(), undefined);
assert.sameValue(deadValRef.deref(), undefined);
assert.sameValue(wsKeyRef.deref(), undefined);
assert.sameValue(wrRef.deref(), undefined);

globalThis.__liveKey = {};
globalThis.__wm = new WeakMap();
(function() {
    let liveVal = {};
    globalThis.__liveValRef = new WeakRef(liveVal);
    __wm.set(__liveKey, liveVal);
    liveVal = null;
})();
$262.gc();
(function() {
    assert.sameValue(__liveValRef.deref() !== undefined, true);
    assert.sameValue(__wm.get(__liveKey) === __liveValRef.deref(), true);
})();

globalThis.__liveKey = null;
$262.gc();
assert.sameValue(__liveValRef.deref(), undefined);

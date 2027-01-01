/*---
description: WeakRef deref returns target while alive and undefined after GC
---*/
let wr;
(function() {
    let obj = { k: 1 };
    wr = new WeakRef(obj);
    assert.sameValue(wr.deref(), obj);
    obj = null;
})();
$262.gc();
assert.sameValue(wr.deref(), undefined);

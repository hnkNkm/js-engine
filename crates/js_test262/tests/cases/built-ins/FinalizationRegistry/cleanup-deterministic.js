/*---
description: FinalizationRegistry cleanup runs for collected targets and skips live or unregistered ones
features: [FinalizationRegistry]
flags: [async]
---*/
const log = [];
const fr = new FinalizationRegistry(function(held) {
    log.push(held);
});

globalThis.__liveTarget = {};
(function() {
    let held = "live";
    fr.register(__liveTarget, held);
})();

(function() {
    let t1 = {};
    let t2 = {};
    fr.register(t1, "one");
    fr.register(t2, "two");
    let unregTarget = {};
    let token = {};
    fr.register(unregTarget, "unregistered", token);
    fr.unregister(token);
})();

$262.gc();
Promise.resolve().then(function() {
    assert.sameValue(log.slice().sort().join(","), "one,two");
    assert.sameValue(log.indexOf("live"), -1);
    assert.sameValue(log.indexOf("unregistered"), -1);
    globalThis.__liveTarget = null;
    $262.gc();
    return Promise.resolve().then(function() {
        assert.sameValue(log.slice().sort().join(","), "live,one,two");
        $DONE();
    });
}).catch($DONE);

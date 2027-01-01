/*---
description: queueMicrotask schedules microtask callbacks in FIFO order
flags: [async]
---*/
const log = [];
Promise.resolve().then(() => log.push("p"));
queueMicrotask(() => {
    log.push("m");
    assert.sameValue(log.join(","), "sync,p,m");
    $DONE();
});
log.push("sync");

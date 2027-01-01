/*---
description: async/await execution order with microtasks
flags: [async]
features: [async-functions]
---*/
const order = [];
async function run() {
    order.push("start");
    const v = await Promise.resolve(42);
    order.push("after:" + v);
    assert.sameValue(order.join(","), "start,sync,after:42");
    $DONE();
}
run();
order.push("sync");

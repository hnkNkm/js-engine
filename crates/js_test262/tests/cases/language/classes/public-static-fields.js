/*---
description: Class public instance fields and static fields
features: [class-fields-public, class-static-fields-public]
---*/
class Counter {
    value = 1;
    empty;
    static defaultStep = 5;
    inc() {
        this.value += Counter.defaultStep;
    }
}
const c = new Counter();
assert.sameValue(c.value, 1);
assert.sameValue(c.empty, undefined);
c.inc();
assert.sameValue(c.value, 6);
assert.sameValue(Counter.defaultStep, 5);

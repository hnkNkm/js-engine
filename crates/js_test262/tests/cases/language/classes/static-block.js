/*---
description: Class static initialization blocks interleave with static fields
features: [class-static-block]
---*/
const order = [];
class C {
    static a = (order.push("a"), 1);
    static {
        order.push("b");
        this.b = this.a + 2;
    }
    static c = (order.push("c"), this.b * 10);
}
assert.sameValue(order.join(","), "a,b,c");
assert.sameValue(C.c, 30);

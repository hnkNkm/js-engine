/*---
description: Derived class initializes fields after super()
features: [class-fields-public]
---*/
class Base {
    a = 10;
}
class Derived extends Base {
    b = 20;
    constructor() {
        super();
        this.sum = this.a + this.b;
    }
}
const d = new Derived();
assert.sameValue(d.a, 10);
assert.sameValue(d.b, 20);
assert.sameValue(d.sum, 30);

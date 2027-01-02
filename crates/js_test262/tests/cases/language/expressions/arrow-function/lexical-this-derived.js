/*---
description: Arrows in derived constructors observe this binding before and after super()
features: [arrow-function, class-fields-public]
---*/
class Base {
    constructor() {
        this.b = "B";
    }
}
class Derived extends Base {
    constructor() {
        const before = () => this;
        super();
        this.before = before;
        this.after = () => this;
    }
    field = 5;
    fieldArrow = () => this.field;
}
const d = new Derived();
assert.sameValue(d.before() === d, true);
assert.sameValue(d.after() === d, true);
assert.sameValue(d.fieldArrow(), 5);

class A2 {
    constructor() {
        this.tag = "A2";
    }
}
class B2 extends A2 {
    constructor() {
        const pre = () => this.tag;
        super();
        this.pre = pre;
        this.post = () => this.tag;
    }
}
const b2 = new B2();
assert.sameValue(b2.pre(), "A2");
assert.sameValue(b2.post(), "A2");

class Mid extends Base {
    constructor() {
        const pre = () => this.b;
        super();
        this.pre = pre;
    }
}
class Leaf extends Mid {
    constructor() {
        const pre = () => this.b;
        super();
        this.preLeaf = pre;
    }
}
const leaf = new Leaf();
assert.sameValue(leaf.pre(), "B");
assert.sameValue(leaf.preLeaf(), "B");

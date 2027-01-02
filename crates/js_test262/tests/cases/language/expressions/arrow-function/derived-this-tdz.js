/*---
description: Derived-constructor this and super properties are in TDZ before super(), including from arrows
features: [arrow-function, super]
---*/
class Base {}
class Derived extends Base {
    constructor() {
        const arrowThis = () => this;
        const nestedThis = () => () => this;
        assert.throws(ReferenceError, function() {
            arrowThis();
        });
        assert.throws(ReferenceError, function() {
            nestedThis()();
        });
        let directErr = "";
        try {
            this;
        } catch (e) {
            directErr = e.name;
        }
        assert.sameValue(directErr, "ReferenceError");
        let propErr = "";
        try {
            this.x;
        } catch (e) {
            propErr = e.name;
        }
        assert.sameValue(propErr, "ReferenceError");
        super();
        this.x = 7;
        assert.sameValue(arrowThis() === this, true);
        assert.sameValue(nestedThis()() === this, true);
        assert.sameValue(this.x, 7);
    }
}
const d = new Derived();
assert.sameValue(d instanceof Derived, true);
assert.sameValue(d.x, 7);

class Parent {
    foo() {
        return 1;
    }
    get prop() {
        return 2;
    }
}
class Child extends Parent {
    constructor() {
        const arrowThis = () => this;
        const nestedThis = () => () => this;
        assert.throws(ReferenceError, function() {
            arrowThis();
        });
        assert.throws(ReferenceError, function() {
            nestedThis()();
        });
        let directErr = "";
        try {
            this;
        } catch (e) {
            directErr = e.name;
        }
        assert.sameValue(directErr, "ReferenceError");
        let propErr = "";
        try {
            this.y;
        } catch (e) {
            propErr = e.name;
        }
        assert.sameValue(propErr, "ReferenceError");
        assert.throws(ReferenceError, () => super.foo);
        assert.throws(ReferenceError, () => super.prop);
        super();
        this.y = 9;
        assert.sameValue(this instanceof Child, true);
        assert.sameValue(this.y, 9);
        assert.sameValue(arrowThis() === this, true);
        assert.sameValue(super.foo === Parent.prototype.foo, true);
        assert.sameValue(super.prop, 2);
    }
}
const c = new Child();
assert.sameValue(c instanceof Child, true);

class ArrowSuper extends Parent {
    constructor() {
        const callSuper = () => super();
        let err = "";
        try {
            this;
        } catch (e) {
            err = e.name;
        }
        assert.sameValue(err, "ReferenceError");
        callSuper();
        this.after = () => super.foo();
        assert.sameValue(this instanceof ArrowSuper, true);
        assert.sameValue(this.after(), 1);
    }
}
const as = new ArrowSuper();
assert.sameValue(as instanceof ArrowSuper, true);

class LevelBase {
    constructor() {
        this.base = 1;
    }
}
class LevelMid extends LevelBase {
    constructor() {
        const pre = () => this;
        assert.throws(ReferenceError, function() {
            pre();
        });
        super();
        this.pre = pre;
    }
}
class LevelLeaf extends LevelMid {
    constructor() {
        const pre = () => this;
        assert.throws(ReferenceError, function() {
            pre();
        });
        super();
        this.preLeaf = pre;
    }
}
const leaf = new LevelLeaf();
assert.sameValue(leaf.pre() === leaf, true);
assert.sameValue(leaf.preLeaf() === leaf, true);
assert.sameValue(leaf.base, 1);

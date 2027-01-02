/*---
description: Arrow functions capture lexical super property and super() bindings
features: [arrow-function, class-fields-public, super]
---*/
class A {
    foo() {
        return "A.foo:" + this.id;
    }
    get prop() {
        return "get:" + this.id;
    }
    static sfoo() {
        return "A.sfoo";
    }
    static get sprop() {
        return "A.sprop";
    }
}
class B extends A {
    constructor(id) {
        const pre = () => super.foo();
        super();
        this.id = id;
        this.pre = pre;
        this.ctorSuper = () => super.foo();
        this.ctorProp = () => super.prop;
    }
    m() {
        return () => () => super.foo();
    }
    get g() {
        return () => super.prop;
    }
    set s(v) {
        this.setter = () => super.prop + ":" + v;
    }
    fieldArrow = () => super.foo();
    fieldProp = () => super.prop;
    static sm() {
        return () => super.sfoo();
    }
    static sg = () => super.sprop;
    static {
        this.sb = () => super.sfoo();
    }
}
const b = new B("B1");
assert.sameValue(b.pre(), "A.foo:B1");
assert.sameValue(b.ctorSuper(), "A.foo:B1");
assert.sameValue(b.ctorProp(), "get:B1");
assert.sameValue(b.m()()(), "A.foo:B1");
assert.sameValue(b.g(), "get:B1");
assert.sameValue(b.fieldArrow(), "A.foo:B1");
assert.sameValue(b.fieldProp(), "get:B1");
assert.sameValue(B.sm()(), "A.sfoo");
assert.sameValue(B.sg(), "A.sprop");
assert.sameValue(B.sb(), "A.sfoo");
b.s = 7;
assert.sameValue(b.setter(), "get:B1:7");

class CtorSuper extends A {
    constructor() {
        const callSuper = () => super();
        callSuper();
        this.id = "CS";
        this.after = () => super.foo();
    }
}
const cs = new CtorSuper();
assert.sameValue(cs.after(), "A.foo:CS");

class Post extends A {
    constructor() {
        super();
        this.afterCtor = () => super();
    }
}
const ps = new Post();
assert.throws(ReferenceError, function() {
    ps.afterCtor();
});

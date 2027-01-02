/*---
description: Arrow functions capture lexical this across escaped, nested, class, and object contexts
features: [arrow-function, class-fields-public]
---*/
function makeThis() {
    return () => this;
}
const o = { k: 42 };
const escaped = makeThis.call(o);
assert.sameValue(escaped(), o);
assert.sameValue(escaped.call({ k: 1 }), o);
assert.sameValue(escaped.apply({ k: 2 }, []), o);
assert.sameValue(escaped.bind({ k: 3 })(), o);

const holder = {
    v: 11,
    make() {
        return () => () => this.v;
    },
};
const nested = holder.make()();
assert.sameValue(nested(), 11);
assert.sameValue(nested.call({ v: 1 }), 11);

class Base {
    constructor(a) {
        this.api = a;
    }
    N(x) {
        return x;
    }
}
class Sub extends Base {
    constructor(a) {
        super(a);
        this.cb = () => this.N("ok");
    }
}
assert.sameValue(new Sub({}).cb(), "ok");

class F {
    x = 7;
    cb = () => this.x;
    nested = () => () => this.x + 1;
}
const f = new F();
assert.sameValue(f.cb(), 7);
assert.sameValue(f.nested()(), 8);

class S {
    static x = 9;
    static cb = () => this.x;
    static make() {
        return () => this.x;
    }
}
assert.sameValue(S.cb(), 9);
assert.sameValue(S.make()(), 9);

class SB {
    static x = 3;
    static {
        this.cb = () => this.x;
    }
}
assert.sameValue(SB.cb(), 3);

const lit = {
    v: "lit",
    m() {
        return () => this.v;
    },
    get g() {
        return () => this.v;
    },
};
assert.sameValue(lit.m()(), "lit");
assert.sameValue(lit.g(), "lit");

class Method {
    constructor() {
        this.v = "m";
    }
    make() {
        return () => this.v;
    }
}
assert.sameValue(new Method().make()(), "m");

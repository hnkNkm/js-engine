/*---
description: Arrow functions capture lexical new.target from enclosing functions and classes
features: [arrow-function, class-fields-public]
---*/
function Ctor() {
    this.nt = () => new.target;
    this.nested = () => () => new.target;
}
const plain = Ctor();
assert.sameValue(plain, undefined);
const inst = new Ctor();
const nt = inst.nt;
const nested = inst.nested;
assert.sameValue(nt() === Ctor, true);
assert.sameValue(nested()() === Ctor, true);
assert.sameValue(nt.call({}), Ctor);

function Plain() {
    return new.target;
}
assert.sameValue(Plain(), undefined);
assert.sameValue(new Plain() === Plain, true);

function outer() {
    return () => new.target;
}
assert.sameValue(outer()(), undefined);

class K {
    constructor() {
        this.nt = () => new.target;
    }
}
assert.sameValue(new K().nt() === K, true);

class F {
    direct = new.target;
    arrow = () => new.target;
    static sarrow = () => new.target;
    static {
        this.block = () => new.target;
    }
}
const f = new F();
assert.sameValue(f.direct, undefined);
assert.sameValue(f.arrow(), undefined);
assert.sameValue(F.sarrow(), undefined);
assert.sameValue(F.block(), undefined);

class M {
    m() {
        return () => new.target;
    }
}
assert.sameValue(new M().m()(), undefined);

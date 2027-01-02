/*---
description: Async and generator functions capture arrow lexical this, new.target, and super
features: [arrow-function, async-functions, generators]
flags: [async]
---*/
class A {
    constructor(x) {
        this.x = x;
    }
    foo() {
        return "A:" + this.x;
    }
}
class D extends A {
    constructor() {
        const preThis = () => this;
        const preSuper = () => super.foo();
        super(4);
        this.preThis = preThis;
        this.preSuper = preSuper;
        this.asyncArrow = async () => {
            await 0;
            return [this.x, new.target === D, super.foo()].join(",");
        };
    }
}
const d = new D();

(async function() {
    assert.sameValue(d.preThis() === d, true);
    assert.sameValue(d.preSuper(), "A:4");
    assert.sameValue(await d.asyncArrow(), "4,true,A:4");

    const obj = {
        v: "async",
        m() {
            return (async () => {
                await 0;
                return this.v;
            })();
        },
    };
    assert.sameValue(await obj.m(), "async");

    function K() {
        this.f = async () => {
            await 0;
            return new.target;
        };
    }
    const k = new K();
    assert.sameValue((await k.f()) === K, true);

    function* gen() {
        yield 1;
        const f = () => this.v;
        const nt = () => new.target;
        yield [f, nt];
        return () => this.v;
    }
    const g = gen.call({ v: "gen" });
    g.next();
    const pair = g.next().value;
    assert.sameValue(pair[0](), "gen");
    assert.sameValue(pair[1](), undefined);
    assert.sameValue(g.next().value(), "gen");
})().then(function() {
    $DONE();
}, $DONE);

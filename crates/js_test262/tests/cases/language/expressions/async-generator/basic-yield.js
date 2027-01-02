/*---
description: async generators suspend at await and yield, awaiting yielded values
flags: [async]
features: [async-iteration, async-generators]
---*/
async function* gen(start) {
    const a = await Promise.resolve(start);
    const b = yield a + 1;
    yield Promise.resolve(b * 2);
    const c = yield { then(resolve) { resolve(b + 3); } };
    return [a, b, c].join(":");
}
async function main() {
    const g = gen(10);
    assert.sameValue(Object.prototype.toString.call(g), "[object AsyncGenerator]");
    assert.sameValue(g[Symbol.asyncIterator](), g);
    const p = g.next();
    assert.sameValue(p instanceof Promise, true);
    assert.sameValue(typeof p.then, "function");
    assert.sameValue((await p).value, 11);
    assert.sameValue((await g.next(20)).value, 40);
    assert.sameValue((await g.next()).value, 23);
    const r4 = await g.next(99);
    assert.sameValue(r4.value, "10:20:99");
    assert.sameValue(r4.done, true);
    const r5 = await g.next();
    assert.sameValue(r5.done, true);
    assert.sameValue(r5.value, undefined);
    $DONE();
}
main().catch((e) => $DONE(e));

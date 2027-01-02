/*---
description: Promise subclass construction and Symbol.species overrides for then/finally
flags: [async]
---*/
async function main() {
    class P extends Promise {}
    const p = P.resolve(1);
    assert.sameValue(p instanceof P, true);
    const tp = p.then((x) => x + 1);
    assert.sameValue(tp instanceof P, true);
    assert.sameValue(await tp, 2);

    let speciesCalls = 0;
    class CS extends Promise {
        static get [Symbol.species]() {
            speciesCalls++;
            return Promise;
        }
    }
    const cp = CS.resolve(10);
    const cd = cp.then((x) => x + 1);
    assert.sameValue(cp instanceof CS, true);
    assert.sameValue(cd instanceof CS, false);
    assert.sameValue(cd instanceof Promise, true);
    assert.sameValue(await cd, 11);

    const ca = CS.all([1, 2]);
    assert.sameValue(ca instanceof CS, true);
    assert.sameValue((await ca).join(","), "1,2");

    const cr = CS.reject("reason");
    assert.sameValue(cr instanceof CS, true);
    let reason;
    await cr.catch((e) => { reason = e; });
    assert.sameValue(reason, "reason");

    const cf = cp.finally(() => "ignored");
    assert.sameValue(cf instanceof CS, false);
    assert.sameValue(cf instanceof Promise, true);
    assert.sameValue(await cf, 10);
    assert.sameValue(speciesCalls > 0, true);
    $DONE();
}
main().catch((e) => $DONE(e));

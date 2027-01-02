/*---
description: Promise capability and subclass constructors for then/finally/resolve/reject/all
flags: [async]
---*/
async function main() {
    let speciesCalls = 0;
    let capCalls = 0;
    class CS extends Promise {
        static get [Symbol.species]() {
            speciesCalls++;
            return class extends Promise {
                constructor(executor) {
                    capCalls++;
                    super(executor);
                }
            };
        }
    }
    const p = CS.resolve(5);
    const t = p.then((x) => x + 1);
    assert.sameValue(p instanceof CS, true);
    assert.sameValue(t instanceof CS, false);
    assert.sameValue(t instanceof Promise, true);
    assert.sameValue(await t, 6);

    const fin = CS.reject("err").finally(() => "ignored");
    assert.sameValue(fin instanceof CS, false);
    assert.sameValue(fin instanceof Promise, true);
    let reason;
    await fin.catch((e) => { reason = e; });
    assert.sameValue(reason, "err");
    assert.sameValue(speciesCalls > 0, true);
    assert.sameValue(capCalls > 0, true);

    class Track extends Promise {
        static made = 0;
        constructor(executor) {
            super(executor);
            Track.made++;
        }
    }
    const a = Promise.resolve.call(Track, 1);
    assert.sameValue(a instanceof Track, true);
    assert.sameValue(Promise.resolve.call(Track, a), a);
    const c = Promise.reject.call(Track, "no");
    assert.sameValue(c instanceof Track, true);
    const d = Promise.all.call(Track, [1, Promise.resolve(2)]);
    assert.sameValue(d instanceof Track, true);
    assert.sameValue(await a, 1);
    assert.sameValue((await d).join(","), "1,2");
    let reason2;
    await c.catch((e) => { reason2 = e; });
    assert.sameValue(reason2, "no");
    assert.sameValue(Track.made > 0, true);
    $DONE();
}
main().catch((e) => $DONE(e));

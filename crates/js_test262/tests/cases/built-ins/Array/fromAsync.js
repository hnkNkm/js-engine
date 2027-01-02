/*---
description: Array.fromAsync handles async/sync iterables, array-like sources, mapFn, and errors
flags: [async]
---*/
(async function() {
    assert.sameValue(Array.fromAsync.length, 1);
    const p = Array.fromAsync([Promise.resolve(1), 2]);
    assert.sameValue(p instanceof Promise, true);
    assert.sameValue((await p).join(","), "1,2");

    assert.sameValue(
        (await Array.fromAsync([Promise.resolve(1), 2], async function(x, i) {
            await null;
            return x * 10 + i;
        })).join(","),
        "10,21"
    );
    assert.sameValue(
        (await Array.fromAsync([1, 2], function(x) { return x + this.base; }, { base: 5 })).join(","),
        "6,7"
    );
    assert.sameValue(
        (await Array.fromAsync({ length: 2, 0: Promise.resolve(3), 1: 4 })).join(","),
        "3,4"
    );
    assert.sameValue((await Array.fromAsync("ab")).join(","), "a,b");
    assert.sameValue((await Array.fromAsync(new Set([7, 8]))).join(","), "7,8");

    async function* ag() {
        yield 1;
        yield Promise.resolve(2);
    }
    assert.sameValue((await Array.fromAsync(ag())).join(","), "1,2");

    function C() {
        this.x = 1;
    }
    const c = await Array.fromAsync.call(C, [1, 2]);
    assert.sameValue(c instanceof C, true);
    assert.sameValue(c.length, 2);
    assert.sameValue(c[0], 1);
    assert.sameValue(c[1], 2);
    assert.sameValue(c.x, 1);
    assert.sameValue((await Array.fromAsync.call({}, [1, 2])).join(","), "1,2");

    let badMap;
    try {
        await Array.fromAsync([1], 2);
    } catch (e) {
        badMap = e;
    }
    assert.sameValue(badMap instanceof TypeError, true);
    let nullErr;
    try {
        await Array.fromAsync(null);
    } catch (e) {
        nullErr = e;
    }
    assert.sameValue(nullErr instanceof TypeError, true);

    const log = [];
    const src = {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next() {
                    log.push("n" + i);
                    return i < 2 ? { value: i++, done: false } : { done: true };
                },
                return() {
                    log.push("r");
                    return { done: true };
                },
            };
        },
    };
    let boom;
    try {
        await Array.fromAsync(src, function(x) {
            log.push("m" + x);
            if (x === 1) throw new Error("boom");
            return x;
        });
    } catch (e) {
        boom = e;
    }
    assert.sameValue(log.join(","), "n0,m0,n1,m1,r");
    assert.sameValue(boom.message, "boom");

    const alog = [];
    const asrc = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    alog.push("n" + i);
                    return Promise.resolve(i < 2 ? { value: i++, done: false } : { done: true });
                },
                return() {
                    alog.push("r");
                    return Promise.resolve({ done: true });
                },
            };
        },
    };
    let aboom;
    try {
        await Array.fromAsync(asrc, function(x) {
            alog.push("m" + x);
            if (x === 1) throw new Error("aboom");
            return x;
        });
    } catch (e) {
        aboom = e;
    }
    assert.sameValue(alog.join(","), "n0,m0,n1,m1,r");
    assert.sameValue(aboom.message, "aboom");

    let rej;
    try {
        await Array.fromAsync({ length: 1, 0: Promise.reject(new Error("pboom")) });
    } catch (e) {
        rej = e;
    }
    assert.sameValue(rej.message, "pboom");

    const glog = [];
    const gsrc = {
        length: 2,
        get 0() {
            glog.push("g0");
            return 1;
        },
        get 1() {
            glog.push("g1");
            throw new Error("gboom");
        },
    };
    let gerr;
    try {
        await Array.fromAsync(gsrc);
    } catch (e) {
        gerr = e;
    }
    assert.sameValue(glog.join(","), "g0,g1");
    assert.sameValue(gerr.message, "gboom");
})().then(function() {
    $DONE();
}, $DONE);

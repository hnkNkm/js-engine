/*---
description: AsyncFromSyncIterator forwarding and async function/generator parameter semantics
flags: [async]
features: [async-iteration, async-generators]
---*/
async function main() {
    const log = [];
    const sync = {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next(v) {
                    log.push("next:" + v);
                    return { value: i < 2 ? i++ : "end", done: false };
                },
                throw(e) {
                    log.push("throw:" + e);
                    return { value: "caught:" + e, done: false };
                },
                return(v) {
                    log.push("return:" + v);
                    return { value: "ret:" + v, done: true };
                }
            };
        }
    };
    async function* delegate() {
        const r = yield* sync;
        return "final:" + r;
    }
    const it = delegate();
    assert.sameValue((await it.next()).value, 0);
    assert.sameValue((await it.next("x")).value, 1);
    assert.sameValue((await it.throw("bad")).value, "caught:bad");
    const end = await it.return("stop");
    assert.sameValue(end.value, "ret:stop");
    assert.sameValue(end.done, true);
    assert.sameValue(log.join("|"), "next:undefined|next:x|throw:bad|return:stop");

    const awaited = [];
    const syncPromises = {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next() {
                    return i < 2
                        ? { value: Promise.resolve(10 + i++), done: false }
                        : { done: true };
                }
            };
        }
    };
    for await (const v of syncPromises) awaited.push(v);
    assert.sameValue(awaited.join(","), "10,11");

    let n = 0;
    async function f(x = ++n, y) { return x; }
    async function g(a, b = ++n, c) { return b; }
    async function* h(a = 1, b) {}
    assert.sameValue(f.length, 0);
    assert.sameValue(g.length, 1);
    assert.sameValue(h.length, 0);
    assert.sameValue(await f(), 1);
    assert.sameValue(await f(), 2);
    assert.sameValue(n, 2);
    assert.sameValue(await g(1), 3);
    assert.sameValue(n, 3);

    async function tdz(a = b, b = 1) { return a; }
    let tdzError = "";
    try {
        await tdz();
    } catch (e) {
        tdzError = e.name;
    }
    assert.sameValue(tdzError, "ReferenceError");
    $DONE();
}
main().catch((e) => $DONE(e));

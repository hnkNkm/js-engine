/*---
description: Async generator yield* forwards next/throw/return arguments and result values
flags: [async]
features: [async-iteration, async-generators]
---*/
async function main() {
    async function* inner() {
        const a = yield 1;
        const b = yield a + 1;
        return b * 2;
    }
    async function* outer() {
        const r = yield* inner();
        yield r;
    }
    const it = outer();
    let r = await it.next();
    assert.sameValue(r.value, 1);
    assert.sameValue(r.done, false);
    r = await it.next(5);
    assert.sameValue(r.value, 6);
    assert.sameValue(r.done, false);
    r = await it.next(7);
    assert.sameValue(r.value, 14);
    assert.sameValue(r.done, false);
    r = await it.next();
    assert.sameValue(r.value, undefined);
    assert.sameValue(r.done, true);

    const log = [];
    const custom = {
        [Symbol.asyncIterator]() {
            return {
                next(v) {
                    log.push("next:" + v);
                    return Promise.resolve({ value: "v" + (v === undefined ? 0 : v), done: false });
                },
                throw(e) {
                    log.push("throw:" + e);
                    return Promise.resolve({ value: "caught:" + e, done: false });
                },
                return(v) {
                    log.push("return:" + v);
                    return Promise.resolve({ value: "ret:" + v, done: true });
                }
            };
        }
    };
    async function* delegate() {
        const r = yield* custom;
        return "final:" + r;
    }
    const dit = delegate();
    assert.sameValue((await dit.next()).value, "v0");
    assert.sameValue((await dit.next("a")).value, "va");
    assert.sameValue((await dit.throw("boom")).value, "caught:boom");
    const end = await dit.return("stop");
    assert.sameValue(end.value, "ret:stop");
    assert.sameValue(end.done, true);
    assert.sameValue(log.join("|"), "next:undefined|next:a|throw:boom|return:stop");
    $DONE();
}
main().catch((e) => $DONE(e));

/*---
description: Async generator return(v) waits for a pending finally and preserves the return value
flags: [async]
features: [async-iteration, async-generators]
---*/
async function main() {
    const log = [];
    async function* g() {
        try {
            yield 1;
        } finally {
            log.push("fin-start");
            await Promise.resolve();
            log.push("fin-end");
            yield "cleanup";
        }
    }
    const it = g();
    const first = await it.next();
    assert.sameValue(first.value, 1);
    assert.sameValue(first.done, false);
    const second = await it.return(42);
    assert.sameValue(second.value, "cleanup");
    assert.sameValue(second.done, false);
    const third = await it.next();
    assert.sameValue(third.value, 42);
    assert.sameValue(third.done, true);
    assert.sameValue(log.join(","), "fin-start,fin-end");

    const it2 = (async function* () {
        try {
            yield "a";
        } finally {
            await Promise.resolve();
        }
    })();
    assert.sameValue((await it2.next()).value, "a");
    const end = await it2.return("done");
    assert.sameValue(end.value, "done");
    assert.sameValue(end.done, true);
    $DONE();
}
main().catch((e) => $DONE(e));

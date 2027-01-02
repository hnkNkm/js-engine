/*---
description: async generator requests queue FIFO and return/throw settle promises
flags: [async]
features: [async-iteration, async-generators]
---*/
async function main() {
    const events = [];
    let release;
    const gate = new Promise((resolve) => { release = resolve; });
    async function* q() {
        events.push("start");
        await gate;
        events.push("after");
        const a = yield "a";
        events.push("a:" + a);
        const b = yield "b";
        events.push("b:" + b);
        return "done";
    }
    const g = q();
    const p1 = g.next();
    const p2 = g.next(1);
    const p3 = g.next(2);
    const p4 = g.next();
    release();
    const rs = await Promise.all([p1, p2, p3, p4]);
    assert.sameValue(events.join(","), "start,after,a:1,b:2");
    assert.sameValue(
        rs.map((r) => (r.value === undefined ? "u" : r.value) + ":" + r.done).join("|"),
        "a:false|b:false|done:true|u:true"
    );

    async function* catcher() {
        try {
            yield 1;
        } catch (e) {
            yield "caught:" + e;
        }
    }
    const c = catcher();
    await c.next();
    const cr = await c.throw("boom");
    assert.sameValue(cr.value, "caught:boom");
    assert.sameValue(cr.done, false);

    async function* ret() {
        yield 1;
        yield 2;
    }
    const rg = ret();
    await rg.next();
    const rr = await rg.return(9);
    assert.sameValue(rr.value, 9);
    assert.sameValue(rr.done, true);
    const rn = await rg.next();
    assert.sameValue(rn.done, true);
    assert.sameValue(rn.value, undefined);
    $DONE();
}
main().catch((e) => $DONE(e));

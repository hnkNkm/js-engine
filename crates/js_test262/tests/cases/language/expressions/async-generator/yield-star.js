/*---
description: async generator yield* delegates to async and sync iterables
flags: [async]
features: [async-iteration, async-generators]
---*/
async function main() {
    async function* inner() {
        yield Promise.resolve(1);
        yield 2;
        return "end";
    }
    async function* outer() {
        const ret = yield* inner();
        yield ret;
    }
    const vals = [];
    for await (const v of outer()) vals.push(v);
    assert.sameValue(vals.join(","), "1,2,end");

    async function* fromArray() {
        yield* [Promise.resolve("x"), "y"];
    }
    const arr = [];
    for await (const v of fromArray()) arr.push(v);
    assert.sameValue(arr.join(","), "x,y");
    $DONE();
}
main().catch((e) => $DONE(e));

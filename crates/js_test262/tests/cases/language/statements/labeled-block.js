/*---
description: Labeled block executes break target jump cleanly
---*/
let state = "start";
blk: {
    state = "mid";
    break blk;
    state = "end";
}
assert.sameValue(state, "mid");

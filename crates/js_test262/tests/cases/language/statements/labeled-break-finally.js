/*---
description: Labeled break executes enclosing finally block
---*/
const trace = [];
outer: for (let i = 0; i < 3; i++) {
    try {
        trace.push("t" + i);
        if (i === 1) break outer;
    } finally {
        trace.push("f" + i);
    }
}
assert.sameValue(trace.join(","), "t0,f0,t1,f1");

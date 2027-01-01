/*---
description: Labeled loops support continue and break to outer label
---*/
const log = [];
outer: for (let i = 0; i < 3; i++) {
    for (let j = 0; j < 3; j++) {
        if (i === 1 && j === 1) continue outer;
        if (i === 2 && j === 0) break outer;
        log.push(i + ":" + j);
    }
}
assert.sameValue(log.join(","), "0:0,0:1,0:2,1:0");

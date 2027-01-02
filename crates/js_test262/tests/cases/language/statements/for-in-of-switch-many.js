/*---
description: 260 sequential for-of, for-in, and switch statements compile and run in one function
---*/
const forOfCount = eval(
    "(function(){ let n = 0; " +
        "for (const x of [1]) n++; ".repeat(260) +
        " return n; })"
);
assert.sameValue(forOfCount(), 260);

const forOfRet = eval(
    "(function(){ " + "for (const x of [1]) {} ".repeat(260) + " return 1; })"
);
assert.sameValue(forOfRet(), 1);

const forInCount = eval(
    "(function(){ let n = 0; " +
        "for (const k in { a: 1 }) n++; ".repeat(260) +
        " return n; })"
);
assert.sameValue(forInCount(), 260);

const switchCount = eval(
    "(function(){ let n = 0; " +
        "switch (1) { case 1: n++; break; } ".repeat(260) +
        " return n; })"
);
assert.sameValue(switchCount(), 260);

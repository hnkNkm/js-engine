/*---
description: try/catch/finally preserves caught values, finally ordering, rethrow, return override, nesting, and loop control
---*/
let caught;
try {
    throw "boom";
} catch (e) {
    caught = e;
}
assert.sameValue(caught, "boom");

const order = [];
try {
    order.push("try");
    throw 7;
} catch (e) {
    order.push("catch:" + e);
} finally {
    order.push("finally");
}
assert.sameValue(order.join(","), "try,catch:7,finally");

const normal = [];
try {
    normal.push("try");
} finally {
    normal.push("finally");
}
assert.sameValue(normal.join(","), "try,finally");

// Rethrow from catch still runs finally before reaching the outer handler.
const rethrowOrder = [];
let outer;
try {
    try {
        throw "a";
    } catch (e) {
        rethrowOrder.push("catch:" + e);
        throw "b";
    } finally {
        rethrowOrder.push("finally");
    }
} catch (e) {
    outer = e;
}
assert.sameValue(rethrowOrder.join(","), "catch:a,finally");
assert.sameValue(outer, "b");

// Return override in finally, and finally side effects on a kept return value.
function overrideReturn() {
    try {
        return 1;
    } finally {
        return 2;
    }
}
assert.sameValue(overrideReturn(), 2);

const finLog = [];
function keepReturn() {
    try {
        return 1;
    } finally {
        finLog.push("finally");
    }
}
assert.sameValue(keepReturn(), 1);
assert.sameValue(finLog.join(","), "finally");

// Throw override in finally.
let finalErr;
try {
    try {
        throw 1;
    } finally {
        throw 2;
    }
} catch (e) {
    finalErr = e;
}
assert.sameValue(finalErr, 2);

// Nested try/catch/finally ordering.
const nested = [];
try {
    try {
        throw 1;
    } catch (e) {
        nested.push("inner:" + e);
        throw 2;
    } finally {
        nested.push("inner-finally");
    }
} catch (e) {
    nested.push("outer:" + e);
} finally {
    nested.push("outer-finally");
}
assert.sameValue(nested.join(","), "inner:1,inner-finally,outer:2,outer-finally");

// Loop break/continue execute finally.
const loop = [];
for (let i = 0; i < 5; i++) {
    try {
        if (i === 1) continue;
        if (i === 3) break;
        loop.push("body" + i);
    } finally {
        loop.push("finally" + i);
    }
}
assert.sameValue(loop.join(","), "body0,finally0,finally1,body2,finally2,finally3");

// Labeled break through nested finally blocks.
const labeled = [];
outerLoop: for (let i = 0; i < 3; i++) {
    try {
        try {
            if (i === 1) break outerLoop;
            labeled.push("body" + i);
        } finally {
            labeled.push("inner" + i);
        }
    } finally {
        labeled.push("outer" + i);
    }
}
assert.sameValue(labeled.join(","), "body0,inner0,outer0,inner1,outer1");

// Closures and destructuring inside catch keep their values after catch registers are released.
const fns = [];
for (let i = 0; i < 3; i++) {
    try {
        throw { v: i, arr: [i, i + 10] };
    } catch (e) {
        let { v, arr: [a, b] } = e;
        fns.push(() => v + ":" + a + ":" + b);
    }
    let after = i * 100;
    fns.push(() => after);
}
assert.sameValue(fns.map((f) => f()).join("|"), "0:0:10|0|1:1:11|100|2:2:12|200");

// Optional catch binding.
let optionalRan = false;
try {
    throw 1;
} catch {
    optionalRan = true;
}
assert.sameValue(optionalRan, true);

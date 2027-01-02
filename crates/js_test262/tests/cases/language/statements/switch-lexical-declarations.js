/*---
description: let and const declarations inside switch case clauses are hoisted to the switch block
---*/
function f(x) {
    switch (x) {
        case 1:
            let a = 1;
            return a;
        default:
            return -1;
    }
}
function g(x) {
    switch (x) {
        case 2:
            const b = 2;
            return b;
    }
}
assert.sameValue(f(1), 1);
assert.sameValue(f(0), -1);
assert.sameValue(g(2), 2);

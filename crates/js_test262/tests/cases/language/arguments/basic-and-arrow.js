/*---
description: arguments object inside functions and nested arrow functions
features: [arrow-function]
---*/
function add() {
    return arguments.length === 2 ? arguments[0] + arguments[1] : -1;
}
assert.sameValue(add(19, 23), 42);

function outer() {
    const f = () => arguments[0] * 2;
    return f();
}
assert.sameValue(outer(21), 42);

/*---
description: 120 deeply nested calls compile and preserve result and argument evaluation order
---*/
const trace = [];
function f(a, b, c, d) {
    trace.push(a);
    return a + b + c + d;
}
let expr = "x";
for (let i = 0; i < 120; i++) {
    expr = "f(" + expr + ",1,2,3)";
}
const run = eval("(function(f, x){ return " + expr + "; })");
const result = run(f, 1);
assert.sameValue(result, 721);
assert.sameValue(trace.length, 120);
assert.sameValue(trace[0], 1);
assert.sameValue(trace[119], 715);

const order = [];
function id(v) {
    order.push(v);
    return v;
}
function sum3(a, b, c) {
    return a + b + c;
}
assert.sameValue(sum3(id(1), id(2), id(3)), 6);
assert.sameValue(order.join(","), "1,2,3");

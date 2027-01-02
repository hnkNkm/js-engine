/*---
description: 160-link method chains compile and preserve receiver, result, and call order
---*/
const log = [];
const obj = {
    value: 0,
    put(a, b) {
        log.push(this.value);
        this.value += a * b;
        return this;
    },
};
let chain = "obj";
for (let i = 0; i < 160; i++) {
    chain += ".put(1,2)";
}
const run = eval("(function(obj){ return " + chain + "; })");
const result = run(obj);
assert.sameValue(result, obj);
assert.sameValue(obj.value, 320);
assert.sameValue(log.length, 160);
assert.sameValue(log[0], 0);
assert.sameValue(log[159], 318);

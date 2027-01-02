/*---
description: for-in destructuring supports nested defaults and rest elements
---*/
const out = [];
for (const { a = 1, b: [c = 2] = [] } in { x: 1, y: 2 }) {
    out.push(a + ":" + c);
}
assert.sameValue(out.join(","), "1:2,1:2");

const chars = [];
for (const [first, ...rest] in { ab: 1, xyz: 2 }) {
    chars.push(first + ":" + rest.join(""));
}
assert.sameValue(chars.join(","), "a:b,x:yz");

const defaults = [];
for (let [first, second = "z"] in { a: 1 }) {
    defaults.push(first + second);
}
assert.sameValue(defaults.join(","), "az");

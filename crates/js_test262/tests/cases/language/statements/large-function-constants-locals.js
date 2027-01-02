/*---
description: Large function with thousands of unique constants and locals compiles and returns the correct checksum
---*/
const count = 3000;
const decls = [];
const refs = [];
for (let i = 0; i < count; i++) {
    decls.push("var v" + i + "=" + (1000000 + i) + ";");
    refs.push("v" + i);
}
const stringDecls = [];
for (let i = 0; i < 10; i++) {
    stringDecls.push('var s' + i + '="c' + i + '";');
}
const source =
    "(function(){" +
    decls.join("") +
    stringDecls.join("") +
    "var total = 0; total += " +
    refs.join("+") +
    '; return total + ":" + s0 + ":" + s9; })';
const fn = eval(source);
const expectedTotal = (count * (2000000 + count - 1)) / 2;
assert.sameValue(fn(), expectedTotal + ":c0:c9");

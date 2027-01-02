/*---
description: Global and sticky RegExp exec advances lastIndex and preserves captures
---*/
const re = /(a)(b)?/g;
const s = "abac";
let m = re.exec(s);
assert.sameValue(m[0], "ab");
assert.sameValue(m[1], "a");
assert.sameValue(m[2], "b");
assert.sameValue(m.index, 0);
assert.sameValue(re.lastIndex, 2);
m = re.exec(s);
assert.sameValue(m[0], "a");
assert.sameValue(m[1], "a");
assert.sameValue(m[2], undefined);
assert.sameValue(m.index, 2);
assert.sameValue(re.lastIndex, 3);
m = re.exec(s);
assert.sameValue(m, null);
assert.sameValue(re.lastIndex, 0);

const all = [...s.matchAll(/(a)(b)?/g)];
assert.sameValue(all.length, 2);
assert.sameValue(all[0][0], "ab");
assert.sameValue(all[0][1], "a");
assert.sameValue(all[0][2], "b");
assert.sameValue(all[0].index, 0);
assert.sameValue(all[1][0], "a");
assert.sameValue(all[1][2], undefined);
assert.sameValue(all[1].index, 2);

const repl = /(a)(b)?/g;
repl.lastIndex = 99;
assert.sameValue("abac".replace(repl, "[$1:$2]"), "[a:b][a:]c");
assert.sameValue(repl.lastIndex, 0);

const zero = /(?:)/g;
m = zero.exec("ab");
assert.sameValue(m.index, 0);
assert.sameValue(zero.lastIndex, 0);
m = zero.exec("ab");
assert.sameValue(m.index, 0);
assert.sameValue(zero.lastIndex, 0);

const sticky = /a/y;
sticky.lastIndex = 1;
assert.sameValue(sticky.test("ba"), true);
assert.sameValue(sticky.lastIndex, 2);
sticky.lastIndex = 0;
assert.sameValue(sticky.test("ba"), false);
assert.sameValue(sticky.lastIndex, 0);

const reset = /a/g;
reset.lastIndex = 1;
assert.sameValue(reset.exec("ba")[0], "a");
assert.sameValue(reset.lastIndex, 2);
assert.sameValue(reset.exec("ba"), null);
assert.sameValue(reset.lastIndex, 0);

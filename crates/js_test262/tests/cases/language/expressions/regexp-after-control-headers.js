/*---
description: Regex literals after if/for/while headers and division after grouping
---*/
let count = 0;
for (let i = 0; i < 2; i++) /\s/.test(" ") && count++;
if (true) /\s/.test(" ") && count++;
let k = 1;
while (k--) /\s/.test(" ") && count++;
assert.sameValue(count, 4);

if ((true)) /re/.test("re") && count++;
for (;;) {
    /re/.test("re") && count++;
    break;
}
assert.sameValue(count, 6);

const a = 6, b = 4, c = 2;
assert.sameValue((a + b) / c, 5);
let x;
x = (a) / b;
assert.sameValue(x, 1.5);
function f(v) { return v * 2; }
assert.sameValue(f(3) / b, 1.5);
let r = 0;
const y = 8, z = 2;
if (true) r = (y) / z;
assert.sameValue(r, 4);
let t = true;
r = 0;
while (t) r = y / z, t = false;
assert.sameValue(r, 4);
r = 0;
for (let i = 0; i < 1; i++) r = y / z;
assert.sameValue(r, 4);

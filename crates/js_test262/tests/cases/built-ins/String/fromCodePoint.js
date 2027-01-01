/*---
description: String.fromCodePoint handles supplementary plane characters
---*/
const s = String.fromCodePoint(65, 0x1F600);
assert.sameValue(s.length, 3);
assert.sameValue(s.codePointAt(1), 0x1F600);

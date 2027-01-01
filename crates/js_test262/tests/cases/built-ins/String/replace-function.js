/*---
description: String.prototype.replace and replaceAll accept function replacers
---*/
assert.sameValue("a1b2".replace(/(\d)/, (m, g, off) => g + "@" + off), "a1@1b2");
assert.sameValue("x1y2".replaceAll(/(\d)/g, (m) => "[" + m + "]"), "x[1]y[2]");
assert.sameValue("aa-aa".replaceAll("aa", (m, off) => "B" + off), "B0-B3");

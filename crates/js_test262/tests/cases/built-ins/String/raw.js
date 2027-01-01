/*---
description: String.raw leaves escape sequences uninterpreted
---*/
assert.sameValue(String.raw`hi\n${2 + 3}!`, "hi\\n5!");
assert.sameValue(String.raw({ raw: ["a", "b", "c"] }, 1, 2), "a1b2c");

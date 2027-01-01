/*---
description: AggregateError stores errors array and message
---*/
const err = new AggregateError([1, 2, 3], "many failed");
assert.sameValue(err.name, "AggregateError");
assert.sameValue(err.message, "many failed");
assert.sameValue(err.errors.join(","), "1,2,3");
assert.sameValue(err instanceof Error, true);

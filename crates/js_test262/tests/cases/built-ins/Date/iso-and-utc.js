/*---
description: Date UTC construction and ISO formatting
---*/
const d = new Date(Date.UTC(2024, 0, 15, 12, 30, 45, 500));
assert.sameValue(d.toISOString(), "2024-01-15T12:30:45.500Z");
assert.sameValue(d.getUTCFullYear(), 2024);
assert.sameValue(d.getUTCMonth(), 0);
assert.sameValue(d.getUTCDate(), 15);

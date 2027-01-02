/*---
description: Date.prototype.setYear Annex B and legacy/locale string methods
---*/
const d = new Date(Date.UTC(2020, 5, 15, 10, 20, 30, 400));
d.setYear(99);
assert.sameValue(d.toISOString(), "1999-06-15T10:20:30.400Z");
d.setYear(2001);
assert.sameValue(d.toISOString(), "2001-06-15T10:20:30.400Z");

const zero = new Date(0);
assert.sameValue(Number.isNaN(zero.setYear(NaN)), true);
const inv = new Date(NaN);
inv.setYear(2000);
assert.sameValue(inv.toISOString(), "2000-01-01T00:00:00.000Z");

const valid = new Date(0);
assert.sameValue(valid.toGMTString(), valid.toUTCString());
assert.sameValue(valid.toGMTString(), "Thu, 01 Jan 1970 00:00:00 GMT");
assert.sameValue(typeof valid.toLocaleDateString(), "string");
assert.sameValue(typeof valid.toLocaleTimeString(), "string");
assert.sameValue(valid.toLocaleDateString().length > 0, true);
assert.sameValue(valid.toLocaleTimeString().length > 0, true);
assert.sameValue(valid.toLocaleDateString() === "Invalid Date", false);
assert.sameValue(valid.toLocaleTimeString() === "Invalid Date", false);

const invalid = new Date(NaN);
assert.sameValue(invalid.toGMTString(), "Invalid Date");
assert.sameValue(invalid.toLocaleDateString(), "Invalid Date");
assert.sameValue(invalid.toLocaleTimeString(), "Invalid Date");

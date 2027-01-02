/*---
description: Date getTimezoneOffset and local setters (engine local time is UTC)
---*/
const d = new Date(0);
assert.sameValue(d.getTimezoneOffset(), 0);
assert.sameValue(Number.isNaN(new Date(NaN).getTimezoneOffset()), true);
assert.throws(TypeError, function() {
    Date.prototype.getTimezoneOffset.call({});
});

const a = new Date(0);
a.setFullYear(2000, 1, 29);
assert.sameValue(a.toISOString(), "2000-02-29T00:00:00.000Z");
a.setMonth(11, 31);
assert.sameValue(a.toISOString(), "2000-12-31T00:00:00.000Z");
a.setDate(1);
assert.sameValue(a.toISOString(), "2000-12-01T00:00:00.000Z");
a.setHours(12, 30, 15, 250);
assert.sameValue(a.toISOString(), "2000-12-01T12:30:15.250Z");
a.setMinutes(1, 2, 3);
assert.sameValue(a.toISOString(), "2000-12-01T12:01:02.003Z");
a.setSeconds(4, 5);
assert.sameValue(a.toISOString(), "2000-12-01T12:01:04.005Z");
a.setMilliseconds(6);
assert.sameValue(a.toISOString(), "2000-12-01T12:01:04.006Z");

const overflow = new Date(Date.UTC(2020, 0, 31));
overflow.setMonth(1);
assert.sameValue(overflow.toISOString(), "2020-03-02T00:00:00.000Z");
const zeroDate = new Date(Date.UTC(2020, 0, 1));
zeroDate.setDate(0);
assert.sameValue(zeroDate.toISOString(), "2019-12-31T00:00:00.000Z");
const hourOverflow = new Date(Date.UTC(2020, 0, 1, 23, 0, 0));
hourOverflow.setHours(25);
assert.sameValue(hourOverflow.toISOString(), "2020-01-02T01:00:00.000Z");

function base() {
    return new Date(Date.UTC(2020, 5, 15, 10, 20, 30, 400));
}
let t = base();
t.setFullYear(2021);
assert.sameValue(t.toISOString(), "2021-06-15T10:20:30.400Z");
t = base();
t.setMonth(1);
assert.sameValue(t.toISOString(), "2020-02-15T10:20:30.400Z");
t = base();
t.setDate(20);
assert.sameValue(t.toISOString(), "2020-06-20T10:20:30.400Z");
t = base();
t.setHours(5);
assert.sameValue(t.toISOString(), "2020-06-15T05:20:30.400Z");
t = base();
t.setMinutes(5);
assert.sameValue(t.toISOString(), "2020-06-15T10:05:30.400Z");
t = base();
t.setSeconds(5);
assert.sameValue(t.toISOString(), "2020-06-15T10:20:05.400Z");
t = base();
t.setMilliseconds(5);
assert.sameValue(t.toISOString(), "2020-06-15T10:20:30.005Z");

const inv = new Date(NaN);
assert.sameValue(Number.isNaN(inv.setDate(5)), true);
const inv2 = new Date(NaN);
inv2.setFullYear(2000);
assert.sameValue(inv2.toISOString(), "2000-01-01T00:00:00.000Z");

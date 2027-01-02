/*---
description: RegExp named capture groups, groups object, and d flag indices
---*/
const m = /(?<year>\d{4})-(?<month>\d{2})(?<day>-\d{2})?/.exec("2024-07");
assert.sameValue(m.groups.year, "2024");
assert.sameValue(m.groups.month, "07");
assert.sameValue(m.groups.day, undefined);
assert.sameValue("day" in m.groups, true);
assert.sameValue(Object.getPrototypeOf(m.groups), null);
assert.sameValue("id-42".match(/(?<kind>[a-z]+)-(?<num>\d+)/).groups.num, "42");
assert.sameValue("a1b2".replace(/(?<d>\d)/g, "[$<d>]"), "a[1]b[2]");

const d = /(?<x>a)(?<y>b)?/d.exec("a");
assert.sameValue(d.indices[0][0], 0);
assert.sameValue(d.indices[0][1], 1);
assert.sameValue(d.indices[2], undefined);
assert.sameValue(d.indices.groups.x[0], 0);
assert.sameValue(d.indices.groups.x[1], 1);
assert.sameValue(d.indices.groups.y, undefined);
const emoji = /(😀)/d.exec("x😀y");
assert.sameValue(emoji.index, 1);
assert.sameValue(emoji.indices[1][0], 1);
assert.sameValue(emoji.indices[1][1], 3);

const all = [..."a1b22".matchAll(/(?<n>\d+)/gd)];
assert.sameValue(all.length, 2);
assert.sameValue(all[1].groups.n, "22");
assert.sameValue(all[1].indices.groups.n[0], 3);
assert.sameValue(all[1].indices.groups.n[1], 5);
assert.sameValue("a1b2".split(/(\d)/).join("|"), "a|1|b|2|");

assert.throws(SyntaxError, function() {
    new RegExp("(?<x>a)(?<x>b)");
});
assert.throws(SyntaxError, function() {
    new RegExp("(?<1a>a)");
});

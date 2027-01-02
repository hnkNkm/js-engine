/*---
description: RegExp prototype Symbol.match/replace/search/matchAll and custom protocol objects
---*/
assert.sameValue("abac".match(/a./g).join(","), "ab,ac");
const customMatch = {
    [Symbol.match](s) { return "custom:" + s; }
};
assert.sameValue("abc".match(customMatch), "custom:abc");

assert.sameValue("a1b22".replace(/(\d+)/g, "[$1]"), "a[1]b[22]");
assert.sameValue("a1b22".replace(/(\d+)/g, (m, p1) => "(" + p1 + ")"), "a(1)b(22)");
assert.sameValue("abc-12".replace(/(?<word>[a-z]+)-(\d+)/, "$<word>:$2"), "abc:12");
const customReplace = {
    [Symbol.replace](s, r) { return s + ":" + r; }
};
assert.sameValue("x".replace(customReplace, "y"), "x:y");

const searchRe = /b(c)/g;
searchRe.lastIndex = 3;
assert.sameValue("abcabc".search(searchRe), 1);
assert.sameValue(searchRe.lastIndex, 3);
const customSearch = {
    [Symbol.search](s) { return s.length; }
};
assert.sameValue("abcd".search(customSearch), 4);

const matches = [..."a12b3".matchAll(/(\d)(\d)?/g)];
assert.sameValue(matches.length, 2);
assert.sameValue(matches[0][0], "12");
assert.sameValue(matches[0][1], "1");
assert.sameValue(matches[0][2], "2");
assert.sameValue(matches[0].index, 1);
assert.sameValue(matches[1][0], "3");
assert.sameValue(matches[1][1], "3");
assert.sameValue(matches[1][2], undefined);
assert.sameValue(matches[1].index, 4);
const customAll = {
    [Symbol.matchAll](s) { return ["m:" + s]; }
};
assert.sameValue("q".matchAll(customAll)[0], "m:q");

/*---
description: Annex B global escape and unescape operate on UTF-16 code units
---*/
assert.sameValue(escape("ABC abc 123 @*_+-./"), "ABC%20abc%20123%20@*_+-./");
assert.sameValue(escape("~!()'"), "%7E%21%28%29%27");
assert.sameValue(escape("\u00e4"), "%E4");
assert.sameValue(escape("\u20ac"), "%u20AC");
assert.sameValue(escape("\ud83d\ude00"), "%uD83D%uDE00");
assert.sameValue(escape("\ud800"), "%uD800");
assert.sameValue(escape("\udc00"), "%uDC00");
assert.sameValue(escape(undefined), "undefined");
assert.sameValue(escape(null), "null");
assert.sameValue(escape(123), "123");
assert.throws(TypeError, function() {
    escape(Symbol("x"));
});

assert.sameValue(unescape("%41%u0042%uD83D%uDE00"), "AB\ud83d\ude00");
assert.sameValue(unescape("%u00e9"), "\u00e9");
assert.sameValue(unescape("%25"), "%");
assert.sameValue(unescape("%"), "%");
assert.sameValue(unescape("%4"), "%4");
assert.sameValue(unescape("%zz"), "%zz");
assert.sameValue(unescape("%u12"), "%u12");
assert.sameValue(unescape("%uZZZZ"), "%uZZZZ");
assert.sameValue(unescape(undefined), "undefined");
const lone = unescape("%uD800");
assert.sameValue(lone.length, 1);
assert.sameValue(lone.charCodeAt(0), 0xD800);
assert.sameValue(unescape(escape("\u00e4")), "\u00e4");

/*---
description: String.prototype isWellFormed and toWellFormed handle unpaired surrogates
---*/
assert.sameValue("abc".isWellFormed(), true);
assert.sameValue("\ud83d\ude00".isWellFormed(), true);
assert.sameValue("a\ud800b".isWellFormed(), false);
assert.sameValue("a\udc00b".isWellFormed(), false);
assert.sameValue("\ude00\ud83d".isWellFormed(), false);

const wf = "a\ud800b\udc00c\ud83d\ude00".toWellFormed();
assert.sameValue(wf.length, 7);
assert.sameValue(wf.charCodeAt(0), 0x61);
assert.sameValue(wf.charCodeAt(1), 0xFFFD);
assert.sameValue(wf.charCodeAt(2), 0x62);
assert.sameValue(wf.charCodeAt(3), 0xFFFD);
assert.sameValue(wf.charCodeAt(4), 0x63);
assert.sameValue(wf.charCodeAt(5), 0xD83D);
assert.sameValue(wf.charCodeAt(6), 0xDE00);
assert.sameValue("abc".toWellFormed(), "abc");
assert.throws(TypeError, function() {
    String.prototype.isWellFormed.call(null);
});
assert.throws(TypeError, function() {
    String.prototype.toWellFormed.call(undefined);
});

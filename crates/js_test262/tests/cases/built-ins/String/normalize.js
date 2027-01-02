/*---
description: String.prototype.normalize validates forms and preserves code units
---*/
assert.sameValue("\u00e9".normalize(), "\u00e9");
assert.sameValue("\u00e9".normalize("NFC"), "\u00e9");
assert.sameValue("\u00e9".normalize("NFD"), "\u00e9");
assert.sameValue("\u00e9".normalize("NFKC"), "\u00e9");
assert.sameValue("\u00e9".normalize("NFKD"), "\u00e9");
assert.sameValue("a\u0301".normalize("NFC"), "a\u0301");
assert.sameValue("x".normalize(undefined), "x");
assert.sameValue("\ud83d".normalize().charCodeAt(0), 0xD83D);
assert.throws(RangeError, function() {
    "x".normalize("nfc");
});
assert.throws(TypeError, function() {
    "x".normalize(Symbol());
});
assert.throws(TypeError, function() {
    String.prototype.normalize.call(null);
});

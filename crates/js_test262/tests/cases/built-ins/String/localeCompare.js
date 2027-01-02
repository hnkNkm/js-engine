/*---
description: String.prototype.localeCompare performs UTF-16 code unit lexical comparison
---*/
assert.sameValue("a".localeCompare("b"), -1);
assert.sameValue("b".localeCompare("a"), 1);
assert.sameValue("abc".localeCompare("abc"), 0);
assert.sameValue("A".localeCompare("a"), -1);
assert.sameValue("\ud800".localeCompare("\ue000"), -1);
assert.sameValue("\ud800".localeCompare("\ud800"), 0);
assert.sameValue(
    String.fromCharCode(0xD800, 0xDE00).localeCompare(String.fromCharCode(0xD800)),
    1
);
assert.sameValue("a".localeCompare(undefined), -1);
assert.sameValue("a".localeCompare("b", "ja", { sensitivity: "base" }), -1);
assert.throws(TypeError, function() {
    String.prototype.localeCompare.call(null, "a");
});

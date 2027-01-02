/*---
description: String.prototype toLocaleLowerCase and toLocaleUpperCase
---*/
assert.sameValue("AbC".toLocaleLowerCase(), "abc");
assert.sameValue("AbC".toLocaleUpperCase(), "ABC");
assert.sameValue(
    "\u0130\u00df\u00e9".toLocaleLowerCase(),
    "\u0130\u00df\u00e9".toLowerCase()
);
assert.sameValue(
    "\u0130\u00df\u00e9".toLocaleUpperCase(),
    "\u0130\u00df\u00e9".toUpperCase()
);
assert.sameValue("a".toLocaleLowerCase("tr"), "a");
assert.sameValue("a".toLocaleUpperCase("tr"), "A");
assert.sameValue(typeof String.prototype.toLocaleLowerCase, "function");
assert.sameValue(typeof String.prototype.toLocaleUpperCase, "function");
assert.throws(TypeError, function() {
    String.prototype.toLocaleLowerCase.call(null);
});
assert.throws(TypeError, function() {
    String.prototype.toLocaleUpperCase.call(undefined);
});

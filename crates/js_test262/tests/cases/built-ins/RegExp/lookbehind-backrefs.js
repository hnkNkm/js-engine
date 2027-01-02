/*---
description: RegExp lookbehind assertions and backreferences
---*/
assert.sameValue(/(?<=foo)bar/.exec("foobar")[0], "bar");
assert.sameValue(/(?<=foo)bar/.exec("foobar").index, 3);
assert.sameValue(/(?<=(a+))b/.exec("aaab")[1], "aaa");
assert.sameValue(/(?<=a|ab)c/.test("abc"), true);
assert.sameValue(/(?<!foo)bar/.test("bazbar"), true);
assert.sameValue(/(?<!foo)bar/.test("foobar"), false);
assert.sameValue(/(?<!(a))b/.exec("cb")[1], undefined);
assert.sameValue(/(\w+)\s+\1/.exec("hi hi")[0], "hi hi");
assert.sameValue(/([a-z]+)\1/i.test("Abab"), true);
assert.sameValue(/(?<w>[a-z]+)-\k<w>/i.exec("Foo-fOO")[0], "Foo-fOO");
assert.sameValue(/(a)?\1/.test(""), false);
assert.sameValue(/(a)?\1/.test("aa"), true);
assert.throws(SyntaxError, function() {
    new RegExp("(a)\\2");
});
assert.throws(SyntaxError, function() {
    new RegExp("\\k<missing>");
});

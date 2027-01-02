/*---
description: RegExp source preserves constructor lone surrogates and applies spec escaping
---*/
const HI = "\uD801";
const LO = "\uDC00";
const PAIR = "\uD801\uDC00";
const bs = "\\";

const rLone = new RegExp(HI);
const rLow = new RegExp(LO);
const rPair = new RegExp(PAIR);
assert.sameValue(rLone.source, HI);
assert.sameValue(rLone.source.length, 1);
assert.sameValue(rLow.source, LO);
assert.sameValue(rPair.source, PAIR);

assert.sameValue(new RegExp("\\uD801").source, "\\uD801");
assert.sameValue(new RegExp("\\n").source, "\\n");
assert.sameValue(new RegExp("").source, "(?:)");
assert.sameValue(new RegExp("a/b").source, "a\\/b");
assert.sameValue(new RegExp("a\\/b").source, "a\\/b");
assert.sameValue(new RegExp("a" + bs + bs + "/b").source, "a" + bs + bs + bs + "/b");
assert.sameValue(new RegExp("[/]").source, "[\\/]");
assert.sameValue(new RegExp("\n").source, "\\n");
assert.sameValue(new RegExp("\r").source, "\\r");
assert.sameValue(new RegExp("\u2028").source, "\\u2028");
assert.sameValue(new RegExp("\u2029").source, "\\u2029");

assert.sameValue(/[\uD801]/.source, "[\\uD801]");
assert.sameValue(/a\/b/.source, "a\\/b");
assert.sameValue(/\n/.source, "\\n");

assert.sameValue(new RegExp(rLone).source, HI);
assert.sameValue(new RegExp(new RegExp("a/b")).source, "a\\/b");
const flagged = new RegExp(rLone, "gi");
assert.sameValue(flagged.source, HI);
assert.sameValue(flagged.flags, "gi");

const compiled = new RegExp("x");
compiled.compile(HI);
assert.sameValue(compiled.source, HI);
compiled.compile("a/b");
assert.sameValue(compiled.source, "a\\/b");

assert.sameValue(rLone.toString(), "/" + HI + "/");
assert.sameValue(new RegExp("a/b").toString(), "/a\\/b/");
assert.sameValue(new RegExp("").toString(), "/(?:)/");

const desc = Object.getOwnPropertyDescriptor(new RegExp("a/b"), "source");
assert.sameValue(desc.value, "a\\/b");
assert.sameValue(desc.writable, true);
assert.sameValue(desc.enumerable, true);
assert.sameValue(desc.configurable, true);

assert.sameValue(rLone.test(HI), true);
assert.sameValue(rLow.test(LO), true);
assert.sameValue(rPair.test(PAIR), true);
assert.sameValue(new RegExp("\\uD801").test(HI), true);
assert.sameValue(new RegExp(HI).exec(HI)[0], HI);

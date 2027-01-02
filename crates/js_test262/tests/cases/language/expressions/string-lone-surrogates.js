/*---
description: Lone UTF-16 surrogate escapes in string and template literals
---*/
const s = "\ud801";
assert.sameValue(s.length, 1);
assert.sameValue(s.charCodeAt(0), 0xD801);
assert.sameValue(JSON.stringify(s), "\"\\ud801\"");
assert.sameValue(JSON.parse(JSON.stringify(s)).charCodeAt(0), 0xD801);
assert.sameValue((s + "a").length, 2);
assert.sameValue((s + "a").charCodeAt(0), 0xD801);
assert.sameValue((s + "a").charCodeAt(1), 97);
const pair = "\uD83D\uDE00";
const cp = "\u{1F600}";
assert.sameValue(pair, cp);
assert.sameValue(pair.length, 2);
assert.sameValue(pair.charCodeAt(0), 0xD83D);
assert.sameValue(pair.charCodeAt(1), 0xDE00);
assert.sameValue(pair.codePointAt(0), 0x1F600);
assert.sameValue(String.fromCharCode(0xD801), s);
assert.sameValue(String.fromCodePoint(0xD800).charCodeAt(0), 0xD800);
assert.sameValue(String.fromCodePoint(0x1F600), pair);
assert.sameValue(JSON.stringify(pair), JSON.stringify(cp));
const t = `\ud801${1}`;
assert.sameValue(t.length, 2);
assert.sameValue(t.charCodeAt(0), 0xD801);

/*---
description: encodeURIComponent and decodeURIComponent roundtrip
---*/
const raw = "hello world?a=1&b=2";
const enc = encodeURIComponent(raw);
assert.sameValue(enc, "hello%20world%3Fa%3D1%26b%3D2");
assert.sameValue(decodeURIComponent(enc), raw);

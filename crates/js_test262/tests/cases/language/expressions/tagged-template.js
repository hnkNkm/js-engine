/*---
description: Tagged template literal provides frozen cooked and raw arrays
---*/
function tag(strings, v) {
    assert.sameValue(Object.isFrozen(strings), true);
    assert.sameValue(Object.isFrozen(strings.raw), true);
    return strings[0] + "|" + strings.raw[0] + "|" + v;
}
assert.sameValue(tag`a\nb${7}`, "a\nb|a\\nb|7");

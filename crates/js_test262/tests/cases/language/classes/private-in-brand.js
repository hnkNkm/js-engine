/*---
description: Private field brand check with in operator
features: [class-fields-private-in]
---*/
class Box {
    #token = 1;
    has(x) {
        return #token in x;
    }
}
const b = new Box();
assert.sameValue(b.has(b), true);
assert.sameValue(b.has({}), false);
assert.sameValue("#token" in b, false);

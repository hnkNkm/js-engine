/*---
description: Private class fields and methods are hidden from reflection
features: [class-fields-private, class-methods-private]
---*/
class Secret {
    #value = 21;
    pub = 1;
    #double() {
        return this.#value * 2;
    }
    get() {
        return this.#double();
    }
}
const s = new Secret();
assert.sameValue(s.get(), 42);
assert.sameValue(Object.keys(s).join(","), "pub");
assert.sameValue(Object.getOwnPropertyNames(s).join(","), "pub");
assert.sameValue(Reflect.ownKeys(s).join(","), "pub");
assert.sameValue(JSON.stringify(s), '{"pub":1}');

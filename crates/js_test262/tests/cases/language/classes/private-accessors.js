/*---
description: Private class getters and setters
features: [class-methods-private]
---*/
class Holder {
    #n = 0;
    get #val() { return this.#n * 2; }
    set #val(v) { this.#n = v + 1; }
    run(x) {
        this.#val = x;
        return this.#val;
    }
}
const h = new Holder();
assert.sameValue(h.run(20), 42);
assert.sameValue(Object.keys(h).length, 0);

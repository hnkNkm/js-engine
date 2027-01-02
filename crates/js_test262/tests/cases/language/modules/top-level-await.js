/*---
description: top-level await suspends and resumes module evaluation with live exports
flags: [module]
---*/
export const immediate = await Promise.resolve(42);
export let after = immediate + 1;

assert.sameValue(immediate, 42);
assert.sameValue(after, 43);

let total = 0;
for (const v of await Promise.resolve([1, 2, 3])) {
    total += v;
}
assert.sameValue(total, 6);

let caught = "";
try {
    await Promise.reject("rejected");
} catch (e) {
    caught = String(e);
}
assert.sameValue(caught, "rejected");

const dep = await import("./top-level-await_FIXTURE.js");
assert.sameValue(dep.value, 7);
assert.sameValue(dep.doubled, 14);

export const ok = true;

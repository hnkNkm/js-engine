/*---
description: named re-exports and export * are live and exclude default
flags: [module]
---*/
import * as named from "./reexports-named_FIXTURE.js";
import * as star from "./reexports-star_FIXTURE.js";
import * as shadow from "./reexports-shadow_FIXTURE.js";
import { bump } from "./reexports-base_FIXTURE.js";

assert.sameValue(named.renamedA, 1);
assert.sameValue(named.b, 2);
assert.sameValue(named.def, 4);
assert.sameValue(named.own, 100);

assert.sameValue(star.a, 1);
assert.sameValue(star.b, 2);
assert.sameValue(star.c, 3);
assert.sameValue(star.own, 200);
assert.sameValue("default" in star, false);
assert.sameValue(Object.keys(star).sort().join(","), "a,b,bump,c,own");

assert.sameValue(shadow.a, 999);
assert.sameValue(shadow.b, 2);

assert.sameValue(bump(), 11);
assert.sameValue(named.renamedA, 11);
assert.sameValue(star.a, 11);
assert.sameValue(shadow.a, 999);
assert.sameValue(shadow.b, 2);

export const ok = true;

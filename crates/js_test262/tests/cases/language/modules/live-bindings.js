/*---
description: imported named, default, and namespace bindings are live views
flags: [module]
---*/
import { count, inc } from "./live-bindings_FIXTURE.js";
import defaultValue, { alias, bump } from "./live-bindings_FIXTURE.js";
import * as ns from "./live-bindings_FIXTURE.js";

assert.sameValue(count, 0);
assert.sameValue(ns.count, 0);
assert.sameValue(defaultValue, 10);
assert.sameValue(alias, 10);
assert.sameValue(ns.default, 10);
assert.sameValue(ns.alias, 10);

assert.sameValue(inc(), 1);
assert.sameValue(count, 1);
assert.sameValue(ns.count, 1);

assert.sameValue(bump(), 13);
assert.sameValue(defaultValue, 13);
assert.sameValue(alias, 13);
assert.sameValue(ns.default, 13);
assert.sameValue(ns.alias, 13);

export const ok = true;

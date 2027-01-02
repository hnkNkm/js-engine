/*---
description: ES module reserved and string export/import names
flags: [module]
---*/
import * as ns from "./export-string-names_FIXTURE.js";
import { default as d, "foo-bar" as fb } from "./export-string-names_FIXTURE.js";
assert.sameValue(ns.default, 42);
assert.sameValue(ns["foo-bar"], 1);
assert.sameValue(d, 42);
assert.sameValue(fb, 1);
assert.sameValue(ns.bump(), 2);
assert.sameValue(ns["foo-bar"], 2);
assert.sameValue(fb, 2);
const local = 9;
export { local as default, local as "local-name", local as if };
export { default as foo, "foo-bar" as bar } from "./export-string-names_FIXTURE.js";

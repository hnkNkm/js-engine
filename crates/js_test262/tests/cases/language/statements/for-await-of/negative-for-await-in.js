/*---
description: for await with a for-in head is a SyntaxError
negative:
  phase: parse
  type: SyntaxError
features: [async-iteration]
---*/
async function f() {
    for await (const x in {}) {}
}

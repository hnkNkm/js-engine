/*---
description: var declaration in a for-let body conflicts with the loop binding
negative:
  phase: parse
  type: SyntaxError
---*/
for (let x = 0; x < 1; x++) {
    var x = 1;
}

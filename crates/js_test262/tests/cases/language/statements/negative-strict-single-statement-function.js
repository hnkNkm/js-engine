/*---
description: Function declaration in a single-statement position is a strict-mode SyntaxError
flags: [onlyStrict]
negative:
  phase: parse
  type: SyntaxError
---*/
if (true) function f() {}

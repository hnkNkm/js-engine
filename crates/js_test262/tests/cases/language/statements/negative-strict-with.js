/*---
description: with statement is a SyntaxError in strict mode
flags: [onlyStrict]
negative:
  phase: parse
  type: SyntaxError
---*/
with ({}) {}

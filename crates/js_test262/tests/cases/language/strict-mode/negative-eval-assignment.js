/*---
description: strict mode early error for assignment to eval
flags: [onlyStrict]
negative:
  phase: parse
  type: SyntaxError
---*/
eval = 1;

/*---
description: strict mode early error for deleting an unqualified identifier
flags: [onlyStrict]
negative:
  phase: parse
  type: SyntaxError
---*/
var value = 1;
delete value;

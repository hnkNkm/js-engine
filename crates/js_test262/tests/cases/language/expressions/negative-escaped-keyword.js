/*---
description: Escaped keywords are invalid as identifiers
negative:
  phase: parse
  type: SyntaxError
---*/
var \u0069f = 1;

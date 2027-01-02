/*---
description: top-level let and var redeclaration conflicts are SyntaxErrors
negative:
  phase: parse
  type: SyntaxError
---*/
let conflict = 1;
var conflict = 2;

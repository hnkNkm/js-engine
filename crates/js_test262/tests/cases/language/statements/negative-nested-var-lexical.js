/*---
description: Nested var declaration conflicts with an outer lexical binding
negative:
  phase: parse
  type: SyntaxError
---*/
let x = 1;
{
    var x = 2;
}

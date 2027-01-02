/*---
description: Duplicate block-level function declarations are a strict-mode SyntaxError
flags: [onlyStrict]
negative:
  phase: parse
  type: SyntaxError
---*/
{
    function f() {}
    function f() {}
}

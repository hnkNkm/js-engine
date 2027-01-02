/*---
description: Emoji is not a valid IdentifierStart character
negative:
  phase: parse
  type: SyntaxError
---*/
const 😀 = 1;

/*---
description: ZWNJ is allowed only in IdentifierPart, not IdentifierStart
negative:
  phase: parse
  type: SyntaxError
---*/
const \u200Ca = 1;

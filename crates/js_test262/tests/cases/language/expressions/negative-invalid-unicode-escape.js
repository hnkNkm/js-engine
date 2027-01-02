/*---
description: Out-of-range unicode escape in string literal is a SyntaxError
negative:
  phase: parse
  type: SyntaxError
---*/
"\u{110000}";

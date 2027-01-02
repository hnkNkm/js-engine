/*---
description: top-level await is not allowed in scripts
negative:
  phase: parse
  type: SyntaxError
---*/
await 1;

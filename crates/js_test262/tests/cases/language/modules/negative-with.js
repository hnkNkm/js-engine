/*---
description: with statement is a SyntaxError in modules (always strict)
flags: [module]
negative:
  phase: parse
  type: SyntaxError
---*/
with ({}) {}
export const ok = true;

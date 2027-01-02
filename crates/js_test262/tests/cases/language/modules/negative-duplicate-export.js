/*---
description: duplicate export names are a SyntaxError
flags: [module]
negative:
  phase: parse
  type: SyntaxError
---*/
export const x = 1;
export { x as x };

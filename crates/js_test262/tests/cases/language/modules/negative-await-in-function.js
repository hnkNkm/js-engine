/*---
description: await inside a non-async function is a SyntaxError even in modules
flags: [module]
negative:
  phase: parse
  type: SyntaxError
---*/
function f() {
    await 1;
}
export const x = 1;

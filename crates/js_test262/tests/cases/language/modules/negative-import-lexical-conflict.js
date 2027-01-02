/*---
description: Imported binding conflicts with a lexical declaration
flags: [module]
negative:
  phase: parse
  type: SyntaxError
---*/
import { a } from "./namespace-descriptors-order_FIXTURE.js";
let a = 1;
export const ok = a;

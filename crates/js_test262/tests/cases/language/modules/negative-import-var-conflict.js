/*---
description: Imported binding conflicts with a var declaration
flags: [module]
negative:
  phase: parse
  type: SyntaxError
---*/
import { a } from "./namespace-descriptors-order_FIXTURE.js";
var a = 1;
export const ok = a;

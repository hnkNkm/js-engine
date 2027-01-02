/*---
description: Duplicate imported bindings are a SyntaxError
flags: [module]
negative:
  phase: parse
  type: SyntaxError
---*/
import { a } from "./namespace-descriptors-order_FIXTURE.js";
import { a } from "./namespace-descriptors-order_FIXTURE.js";
export const ok = a;

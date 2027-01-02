/*---
description: for await at script top level is a SyntaxError
negative:
  phase: parse
  type: SyntaxError
features: [async-iteration]
---*/
for await (const x of []) {}

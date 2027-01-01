/*---
description: Mixing BigInt and Number in addition throws TypeError
features: [BigInt]
negative:
  phase: runtime
  type: TypeError
---*/
1n + 1;

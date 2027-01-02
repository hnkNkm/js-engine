/*---
description: Duplicate lexical declarations in a switch block are SyntaxErrors
negative:
  phase: parse
  type: SyntaxError
---*/
switch (1) {
    case 1:
        let x = 1;
    case 2:
        let x = 2;
}

/*---
description: Lexical declaration redeclaring a catch parameter is a SyntaxError
negative:
  phase: parse
  type: SyntaxError
---*/
try {
    throw 1;
} catch (e) {
    let e = 2;
}

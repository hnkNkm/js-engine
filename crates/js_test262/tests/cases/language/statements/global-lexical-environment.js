/*---
description: script globals unify with globalThis while top-level let/const stay lexical
---*/
var globalVar = 1;
function globalFn() { return 2; }
let globalLet = 3;
const globalConst = 4;

assert.sameValue(globalThis.globalVar, 1);
assert.sameValue(globalThis.globalFn, globalFn);
assert.sameValue(globalThis.Object, Object);
assert.sameValue(globalThis.console, console);
assert.sameValue(typeof globalThis.globalLet, "undefined");
assert.sameValue(typeof globalThis.globalConst, "undefined");
assert.sameValue(globalLet + globalConst, 7);

globalThis.dynamicGlobal = 5;
assert.sameValue(dynamicGlobal, 5);
dynamicGlobal = 6;
assert.sameValue(globalThis.dynamicGlobal, 6);

let constError = false;
try {
    globalConst = 9;
} catch (e) {
    constError = e instanceof TypeError;
}
assert.sameValue(constError, true);

/*---
description: Function.prototype call, apply, and bind
---*/
function greet(prefix, suffix) {
    return prefix + this.name + suffix;
}
const target = { name: "JS" };
assert.sameValue(greet.call(target, "<", ">"), "<JS>");
assert.sameValue(greet.apply(target, ["[", "]"]), "[JS]");
const bound = greet.bind(target, "(");
assert.sameValue(bound(")"), "(JS)");

/*---
description: class methods and field initializers are always strict
features: [class-fields-public, class-static-block]
---*/
let methodThrew = false;
let fieldThrew = false;
let staticThrew = false;
class StrictClass {
    method() {
        try {
            classMethodUndeclared = 1;
        } catch (e) {
            methodThrew = e instanceof ReferenceError;
        }
    }
    field = (() => {
        try {
            classFieldUndeclared = 1;
            return false;
        } catch (e) {
            return e instanceof ReferenceError;
        }
    })();
    static {
        try {
            classStaticUndeclared = 1;
        } catch (e) {
            staticThrew = e instanceof ReferenceError;
        }
    }
    getThis() {
        return this;
    }
}
const instance = new StrictClass();
instance.method();
assert.sameValue(methodThrew, true);
assert.sameValue(instance.field, true);
assert.sameValue(staticThrew, true);
assert.sameValue(typeof classMethodUndeclared, "undefined");
assert.sameValue(typeof classFieldUndeclared, "undefined");
assert.sameValue(typeof classStaticUndeclared, "undefined");

const getThis = instance.getThis;
assert.sameValue(getThis(), undefined);

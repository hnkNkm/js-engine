/*---
description: Derived constructor return values and duplicate super() semantics
features: [class, super]
---*/
class Base {
    constructor() {
        this.base = 1;
    }
}

class ObjectReturnBeforeSuper extends Base {
    constructor() {
        return { ok: 1 };
    }
}
const obj = new ObjectReturnBeforeSuper();
assert.sameValue(obj.ok, 1);
assert.sameValue(obj instanceof ObjectReturnBeforeSuper, false);

class PrimitiveReturnBeforeSuper extends Base {
    constructor() {
        return 42;
    }
}
assert.throws(TypeError, function() {
    new PrimitiveReturnBeforeSuper();
});

class ImplicitUndefinedBeforeSuper extends Base {
    constructor() {}
}
assert.throws(ReferenceError, function() {
    new ImplicitUndefinedBeforeSuper();
});

class ExplicitUndefinedBeforeSuper extends Base {
    constructor() {
        return undefined;
    }
}
assert.throws(ReferenceError, function() {
    new ExplicitUndefinedBeforeSuper();
});

class PrimitiveReturnAfterSuper extends Base {
    constructor() {
        super();
        return 42;
    }
}
assert.throws(TypeError, function() {
    new PrimitiveReturnAfterSuper();
});

class UndefinedReturnAfterSuper extends Base {
    constructor() {
        super();
        return undefined;
    }
}
const normal = new UndefinedReturnAfterSuper();
assert.sameValue(normal instanceof UndefinedReturnAfterSuper, true);
assert.sameValue(normal.base, 1);

class DuplicateSuper extends Base {
    constructor() {
        super();
        assert.throws(ReferenceError, () => super());
    }
}
const dup = new DuplicateSuper();
assert.sameValue(dup instanceof DuplicateSuper, true);

class ArrowSuperTwice extends Base {
    constructor() {
        const callSuper = () => super();
        callSuper();
        this.callSuper = callSuper;
    }
}
const arrowSuper = new ArrowSuperTwice();
assert.throws(ReferenceError, function() {
    arrowSuper.callSuper();
});

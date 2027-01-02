/*---
description: Direct eval reads and updates enclosing lexical let/const and parameters while indirect eval remains global
---*/
{
    let x = 10;
    assert.sameValue(eval("x + 5"), 15);
    const y = 20;
    assert.sameValue(eval("x + y"), 30);
    eval("x = 11");
    assert.sameValue(x, 11);
}

function f(a, b) {
    let local = a + b;
    const closure = () => a + b + local;
    return eval("a + b + local") + ":" + closure();
}
assert.sameValue(f(2, 3), "10:10");

{
    let x = 1;
    {
        let x = 2;
        assert.sameValue(eval("x"), 2);
    }
    assert.sameValue(eval("x"), 1);
}

function make(a) {
    let x = 10;
    return () => eval("a + x");
}
assert.sameValue(make(5)(), 15);

globalThis.__indirectEvalProbe = 77;
assert.sameValue((0, eval)("__indirectEvalProbe"), 77);
{
    let localOnly = 123;
    assert.sameValue(eval("localOnly"), 123);
    assert.sameValue((0, eval)("typeof localOnly"), "undefined");
}

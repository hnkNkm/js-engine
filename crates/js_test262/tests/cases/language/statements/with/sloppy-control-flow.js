/*---
description: Control flow, exceptions, finally, and returns interact correctly with with
---*/
var retObj = { v: "start" };
function ret() {
    with (retObj) {
        try {
            return v;
        } finally {
            v = "fin";
        }
    }
}
assert.sameValue(ret(), "start");
assert.sameValue(retObj.v, "fin");

function loopControl() {
    var o = { v: "obj", i: 0 };
    var seen = [];
    with (o) {
        for (var i = 0; i < 3; i++) {
            if (i === 1) continue;
            seen.push(v);
        }
    }
    return seen.join(",") + "|" + o.i + "|" + typeof i;
}
assert.sameValue(loopControl(), "obj,obj|3|undefined");

function breakControl() {
    var o = { v: "loop", j: 0 };
    var seen = [];
    with (o) {
        for (var j = 0; j < 5; j++) {
            if (j === 2) break;
            seen.push(v);
        }
    }
    return seen.join(",") + "|" + o.j + "|" + typeof j;
}
assert.sameValue(breakControl(), "loop,loop|2|undefined");

function catchWith() {
    var o = { v: "thrown" };
    try {
        with (o) {
            throw v;
        }
    } catch (e) {
        return e;
    }
}
assert.sameValue(catchWith(), "thrown");

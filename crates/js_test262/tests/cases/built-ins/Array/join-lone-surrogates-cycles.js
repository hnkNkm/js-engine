/*---
description: Array.prototype.join and toString preserve lone surrogates, holes, nesting, and cycles
---*/
const HI = "\uD801";
const LO = "\uDC00";

assert.sameValue(["a" + HI, "b" + LO].join(HI), "a" + HI + HI + "b" + LO);
assert.sameValue(["a" + HI, "b"].join({ toString() { return LO + "|"; } }), "a" + HI + LO + "|b");
assert.sameValue([1, , null, undefined].join("|"), "1|||");
assert.sameValue([1, , null, undefined].join(), "1,,,");
assert.sameValue([HI, [LO, "x"]].join("|"), HI + "|" + LO + ",x");
assert.sameValue([HI, LO].toLocaleString(), HI + "," + LO);

const cyc = [];
cyc.push("x", cyc, "y");
assert.sameValue(cyc.join("-"), "x--y");
assert.sameValue(cyc.toString(), "x,,y");
const self = [];
self.push(self);
assert.sameValue(self.join("-"), "");
const m1 = [];
const m2 = [];
m1.push(m2);
m2.push(m1);
assert.sameValue(m1.join("-"), "");
const sepCyc = [1];
sepCyc.push(sepCyc);
assert.sameValue(sepCyc.join(sepCyc), "11,");

const obj = { toString() { return "o" + HI; } };
assert.sameValue([1, obj, [2, [LO]]].join("|"), "1|o" + HI + "|2," + LO);
assert.sameValue(Array.prototype.join.call({ 0: HI, 1: LO, length: 2 }, "|"), HI + "|" + LO);

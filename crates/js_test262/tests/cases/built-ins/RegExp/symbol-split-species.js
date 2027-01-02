/*---
description: RegExp Symbol.split captures, limits, zero-length matches, and species construction
---*/
assert.sameValue("a1b22c".split(/(\d+)/).join("|"), "a|1|b|22|c");
assert.sameValue("a1b22c".split(/(\d+)/, 3).join("|"), "a|1|b");
assert.sameValue("abc".split(/(?:)/).join("|"), "a|b|c");
assert.sameValue("abc".split(/(?:)/, 2).join("|"), "a|b");
const custom = {
    [Symbol.split](s, limit) { return [s, limit]; }
};
assert.sameValue("abc".split(custom, 0).join(","), "abc,0");

let speciesCalls = 0;
class MyRegExp extends RegExp {
    static get [Symbol.species]() {
        speciesCalls++;
        return RegExp;
    }
}
assert.sameValue("a,b,c".split(new MyRegExp(",", "g")).join("|"), "a|b|c");
assert.sameValue(speciesCalls > 0, true);

let zeroCalls = 0;
class ZeroSpecies extends RegExp {
    static get [Symbol.species]() {
        zeroCalls++;
        return RegExp;
    }
}
assert.sameValue("abc".split(new ZeroSpecies("b"), 0).length, 0);
assert.sameValue(zeroCalls > 0, true);

let execCalls = 0;
class CustomSplit extends RegExp {
    static get [Symbol.species]() {
        return function (pat, flags) {
            const src = pat.source;
            return {
                lastIndex: 0,
                exec(str) {
                    execCalls++;
                    const idx = this.lastIndex;
                    if (str.slice(idx, idx + src.length) === src) {
                        this.lastIndex = idx + src.length;
                        return { 0: src, index: idx, input: str, length: 1 };
                    }
                    return null;
                }
            };
        };
    }
}
assert.sameValue("axbxc".split(new CustomSplit("x", "g")).join("|"), "a|b|c");
assert.sameValue(execCalls > 0, true);

class BadSpecies extends RegExp {
    static get [Symbol.species]() { return 1; }
}
assert.throws(TypeError, () => "a".split(new BadSpecies("a")));

/*---
description: Many sequential try/catch, try/finally, and try/catch/finally blocks compile and run within one function
---*/
// Each eval compiles one function containing hundreds of sequential try blocks,
// which previously leaked catch/finally temporary registers and hit the 255 limit.
const catchFn = eval(
    "(function(){ let sum = 0; " +
        "try { throw 1; } catch (e) { sum += e; }".repeat(260) +
        " return sum; })"
);
assert.sameValue(catchFn(), 260);

const finallyFn = eval(
    "(function(){ let n = 0; " +
        "try { n += 1; } finally { n += 1; }".repeat(260) +
        " return n; })"
);
assert.sameValue(finallyFn(), 520);

const bothFn = eval(
    "(function(){ let n = 0; " +
        "try { throw 1; } catch (e) { n += e; } finally { n += 10; }".repeat(130) +
        " return n; })"
);
assert.sameValue(bothFn(), 1430);

// Mixing shapes sequentially in one function keeps register use bounded too.
const mixedFn = eval(
    "(function(){ let out = []; " +
        "try { throw 'a'; } catch (e) { out.push(e); } finally { out.push('f1'); }".repeat(60) +
        "try { out.push('t'); } finally { out.push('f2'); }".repeat(60) +
        " return out.length + ':' + out[0] + ':' + out[out.length - 1]; })"
);
assert.sameValue(mixedFn(), "240:a:f2");

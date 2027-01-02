# Changelog

All notable changes to this project are documented in this file. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Unicode 18.0.0 identifiers and RegExp property escapes**: `crates/js_syntax/src/unicode_id.rs`
  provides the complete Unicode 18.0.0 `ID_Start`/`ID_Continue` tables (including
  `Other_ID_Start`/`Other_ID_Continue`), replacing approximate identifier predicates.
  `crates/js_vm/src/unicode_props.rs` provides generated Unicode 18.0.0 tables for
  `\p{...}`/`\P{...}` covering General_Category, Script, Script_Extensions, and binary
  properties including `Bidi_Mirrored`.
- **Strict/redeclaration parser early errors**: strict-mode directives, strict reserved
  words/legacy octals/duplicate parameters, script lexical/var/function conflicts,
  block/catch/for/switch lexical conflicts, and module import/export redeclarations are
  validated by the parser. Covered by `crates/js_syntax/tests/parse_validation.rs` (11 tests)
  and `crates/js_syntax/tests/unicode_identifiers.rs` (8 tests).
- **Async iteration, generators, and loops**: loop-body `IteratorClose` with `finally`
  ordering; sync/async `yield*` `next`/`throw`/`return` argument forwarding and missing
  method protocol handling; pending `finally`/await execution on generator and
  suspended-yield async generator `return(v)`; synchronous generator/async generator
  parameter evaluation with TDZ/rest/`length`; `for-let` per-iteration bindings including
  destructuring and labeled jumps; full `AsyncFromSyncIterator` wrapper objects/prototypes
  with throw/return forwarding, value awaiting, close-on-rejection, and realm prototype;
  open upvalue preservation/restoration across `await`/yield; spec-shaped for-await tick
  ordering. Covered by `stage24_async_semantics.rs` (7 tests) and
  `stage26_promise_capability.rs` (6 tests).
- **Promise capability and subclass support**: `NewPromiseCapability`,
  `Promise[Symbol.species]`, subclass/custom capability constructors, executor validation,
  and capability-based reactions across `then`/`catch`/`finally` and all Promise statics
  (`resolve`/`reject`/`all`/`allSettled`/`any`/`race`/`withResolvers`/`try`), including
  capability rejection on errors and per-element already-called guards. Covered by
  `stage26_promise_capability.rs` and `stage31_conformance.rs`.
- **Exact UTF-16 string/JSON/Array/RegExp/module paths**: lone UTF-16 surrogates are
  preserved across all String methods (search/trim/case/repeat/pad/split/replace/
  replaceAll/iterator/`String.raw`/`toString`/`valueOf`/constructor), VM paths
  (spread/`Array.from`/indexing/own descriptors/object spread/rest/property keys/semantic
  conversions), `JSON.stringify`/`JSON.parse` (including indentation gaps, replacer
  property lists, `toJSON`, and wrapper unboxing), `Array.prototype.join` (holes, nested
  arrays, cycles), RegExp UTF-16 input/captures/`lastIndex`/raw constructor `source`, and
  UTF-16 module loader/resolver hooks. Covered by `stage25_string_surrogates.rs` (9 tests),
  `stage30_string_vm_paths.rs`, `stage30_module_specifiers.rs`, `stage30_regexp_utf16.rs`,
  `stage30_regexp_lastindex.rs`, `stage31_json_string_edges.rs`, and
  `stage32_small_edges.rs`.
- **UTF-16-aware module loader/resolver hooks**: backward-compatible
  `HostHooks::load_module_utf16` / `resolve_module_utf16` default to lossy delegation to
  legacy `&str` hooks while allowing hosts to preserve lone surrogates in static/dynamic
  imports and `import.meta.resolve`.
- **RegExp protocol and `v` mode**: `RegExp.prototype[Symbol.{match,matchAll,replace,
  search,split}]`, species split, custom Symbol dispatch from `String.prototype` methods,
  generic `exec`-based fallback for non-builtin regexp-like objects, `v`-mode set
  operations (`--`/`&&`), nested classes, `\q{...}` string disjunctions, reserved
  punctuator validation, string-disjunction case folding, and full Unicode 18.0.0
  property escapes. Well-known RegExp protocol symbols are always GC-rooted. Covered by
  `stage26_regexp_protocol.rs` (12 tests) and `stage30_well_known_symbols.rs`.
- **Function prototype/constructability metadata**: `FunctionData`/`FunctionProto`/
  `JsFunction` now track method/constructability/prototype metadata. Ordinary functions
  and class constructors are constructable with own `prototype` (class constructor
  prototype non-writable); arrows, methods/getters/setters, and async non-generator
  functions are non-constructable without own `prototype`; sync/async generators have own
  `prototype` but are non-constructable; bound functions preserve target constructability,
  expose no own `prototype`, derive length, and delegate `instanceof`. Covered by
  `stage29_function_prototype.rs` (3 tests).
- **Proxy enumeration and HostObject freeze/seal**: `for...in` and object spread/rest now
  route through Proxy `ownKeys`/`getOwnPropertyDescriptor`/`getPrototypeOf` traps with
  prototype-chain shadowing, symbol support, and trap ordering (`stage29_proxy_enumeration.rs`).
  `HostObject` gains backward-compatible `freeze`/`seal`/`is_frozen`/`is_sealed` default
  hooks wired into `Object.freeze`/`seal`/`isFrozen`/`isSealed`, including `HostFunction`
  extensibility and constructor-prototype writability (`stage29_host_freeze.rs`).
- **Module namespace descriptors/order and Map/Set heap accounting**: module namespace own
  keys are sorted by UTF-16 code units and expose `writable: true`/`enumerable: true`/
  `configurable: false` descriptors mirrored from binding cells; assignment/defineProperty
  and `Object.freeze` follow Module Namespace exotic rules (`stage29_module_namespace.rs`).
  Map/Set entry/value storage and table overhead now contribute to `approx_heap_bytes`,
  with growth prechecks in `Map.set`/`Set.add` and `structuredClone` (`stage29_heap_accounting.rs`).
- **Sloppy-mode `with` statement**: AST/parser support with strict-mode and invalid-body
  early errors; compiler/VM object-environment lookup with `Symbol.unscopables`, binding
  rechecks, call/this bases, assignment/update/delete/typeof, closures, `var` hoisting,
  function declarations, control flow/`finally`/labels, async/generator suspension,
  primitive/nullish errors, and script completion values. Covered by `stage32_with.rs`
  (9 tests) and curated `language/statements/with/*` cases.
- **Number/Boolean/Symbol wrapper objects**: callable vs constructable Number/Boolean
  constructors, Number/Boolean/Symbol prototype methods and receiver validation,
  `Symbol.prototype.valueOf`/`@@toPrimitive`/description/constructor/`toStringTag`,
  `Object(primitive)` wrappers with hidden `"\0primitive"`/`"\0string"` slots, wrapper
  JSON/`structuredClone`/GC/proxy/descriptor behavior, and Node-matching
  `Number.prototype.toLocaleString`. Covered by `stage33_wrappers.rs` (9 tests) and curated
  wrapper cases.
- **Numeric string coercion**: subtraction/multiplication/arithmetic/bitwise/unary helper
  paths apply JS `ToNumber` to string operands (`"2"*3` etc.), covered by
  `stage30_numeric_strings.rs` and curated `numeric-string-coercion.js`.
- **Issue #10 missing standard built-ins**: Date local=UTC `getTimezoneOffset` (returns 0
  for valid dates), local `setFullYear`/`setMonth`/`setDate`/`setHours`/`setMinutes`/
  `setSeconds`/`setMilliseconds`, Annex B `setYear`, `toGMTString`, and
  `toLocaleDateString`/`toLocaleTimeString` aliases; global Annex B `escape`/`unescape`;
  String `localeCompare` (locale-insensitive UTF-16 code-unit comparison), `normalize`
  (validates NFC/NFD/NFKC/NFKD; identity without normalization tables),
  `toLocaleLowerCase`/`toLocaleUpperCase`, `isWellFormed`/`toWellFormed`; all 11
  TypedArray kinds' static `from`/`of` and prototype `lastIndexOf`/`toReversed`/`toSorted`/
  `with`; `Array.fromAsync` (async/sync iterables, array-like, mapfn, custom constructors,
  iterator close); and Object.prototype Annex B `__defineGetter__`/`__defineSetter__`/
  `__lookupGetter__`/`__lookupSetter__`. Covered by `stage35_builtins_issue10.rs` (6 tests)
  and curated cases.
- **Resizable ArrayBuffer, SharedArrayBuffer, and FinalizationRegistry**: `ArrayBuffer`
  gains `maxByteLength`/`resizable`/`detached`, `resize`, `transfer`, and
  `transferToFixedLength` (zero-filled growth, old-buffer detach, fixed vs resizable
  transfer); TypedArray/DataView support resizable, out-of-bounds, and detached bounds;
  `SharedArrayBuffer` supports fixed/growable buffers, `grow`, `slice`, views, separate
  prototypes, and structuredClone copy (no Atomics/cross-thread); `FinalizationRegistry`
  supports `register`/`unregister` with CanBeHeldWeakly targets/tokens and GC-driven cleanup
  queued as microtasks. `structuredClone` preserves resizable/shared buffers and rejects
  detached/SAB transfers. Covered by `stage36_buffer_finalization.rs` (7 tests) and curated
  cases.
- **Issue #11 arrow lexical captures and derived-constructor TDZ**: arrows now capture
  lexical `this`/`new.target`/`super`/`[[HomeObject]]` across nested/escaped/class-field/
  static-block/method/getter/setter/async/generator frames. Derived constructors start
  `this` in TDZ with a shared placeholder cell for super construction, throw
  `ReferenceError` for `this`/`super.prop`/pre-super arrow reads before `super()`, enforce
  single `super()` initialization, and implement derived return semantics (object allowed,
  primitive `TypeError`, uninitialized `undefined` `ReferenceError`); class fields/static
  blocks accept `new.target` (undefined). Covered by `stage34_arrow_lexical.rs` (8 tests)
  and curated arrow/derived cases.
- **Issue #12 generalized weak keys and ephemeron GC**: `WeakMap`/`WeakSet`/`WeakRef` (and
  `FinalizationRegistry` targets/tokens) accept all CanBeHeldWeakly keys—Object/Array/
  Function/NativeFn/HostObject and non-registered Symbol (including well-known symbols)—
  while registered `Symbol.for` symbols and primitives throw `TypeError`; `get`/`has`/
  `delete` on non-keys return `undefined`/`false`/`false`. Ephemeron fixpoint marking,
  dead-key pruning, and WeakRef clearing cover all weak-key arenas; WeakMap/WeakSet
  constructors follow the iterator protocol and close iterators on errors. Covered by
  `stage34_weak_keys.rs` (5 tests) and curated cases.
- **Issue #13 computed property access on primitives and strings**: `eval_get_elem` now
  routes primitive/string lookups through `value_to_prop_key` and
  `get_value_prop_with_getter_key`, so computed `expr[key]` matches dot access: String
  `length`, canonical numeric indices, out-of-range `undefined`, prototype methods/getters,
  and lone-surrogate code units; Number/Boolean/Symbol/BigInt prototype methods/getters;
  computed Symbol and well-known symbol keys; correct primitive receivers; nullish
  `TypeError`; object/array/function/host/Proxy paths unchanged. Covered by
  `stage37_issue13_elem.rs` (3 tests) and curated cases
  (`built-ins/String/computed-property-access.js`,
  `language/expressions/computed-property-primitives.js`,
  `language/expressions/computed-property-symbol-keys.js`). Commit 95dc235.
- **Issue #14 sequential try/catch/finally register release**: `StmtKind::Try` now
  saves/restores `next_reg` around `exc_reg`/`rethrow_reg` allocation so sequential try
  blocks no longer leak registers and hit the 255-register limit; handler metadata, catch
  destructuring, closures, loops, and `finally` semantics are preserved. Covered by
  `stage37_issue14_try_regs.rs` (8 tests) and curated
  `language/statements/try-catch-finally-semantics.js` and `try-register-release.js`.
  Commits 65bc758 and e660e10.
- **Symbol well-known descriptions and `@@toPrimitive` protocol**: all 13 well-known
  symbols now carry their spec descriptive names (`Symbol.iterator`, etc.) for
  `description`/`toString`/`String()`/wrapper accessors. `Symbol.prototype[@@toPrimitive]`
  remains hint-ignoring per ECMA-262/Node v22 (returns the symbol; explicit
  `String(Symbol())` yields the descriptive string; implicit coercion throws `TypeError`).
  Covered by `stage38_symbol_protocol.rs` (1 test) and curated
  `built-ins/Symbol/well-known-descriptions-and-to-primitive.js`. Commits 97685a9 and
  e1d5060.
- **Issue #15 deep nested calls and method chains**: wide spill slots
  (`GetLocalWide`/`SetLocalWide`) and an iterative spill compiler driver compile deeply
  nested calls and method chains while preserving callee/receiver-before-argument
  evaluation order, `this`, optional chains, spread, `new`, exceptions,
  closures/async/generators, and GC tracing. Compiler nesting depth is 192 while parser
  depth stays 128 (nested calls up to ~126; method chains verified to 300 in default
  test threads and 1000 via the CLI main stack). Covered by `stage40_issue15_calls.rs`
  (8 tests) and curated `language/expressions/deep-nested-calls.js` /
  `long-method-chains.js`. Commit 0a0eb2b.
- **Issue #16 `class extends Array`/`extends null`, computed-key object rest, and direct
  eval**: `class extends Array` now creates real Array exotic objects with subclass
  prototype/species and `Array.of`/`Array.from`/Array method behavior; `class extends null`
  has a null `prototype.__proto__`, constructor `Function.prototype` chain, and `super()`
  `TypeError`. Computed-key object rest uses a `ToPropertyKey` opcode and `CopyProps`
  excluded-key arrays for declarations, assignments, nesting, symbols, numeric keys,
  getters, and Proxy ordering. Direct eval uses `CallEval*` opcodes and per-site `EvalSite`
  metadata to compile against caller lexical/parameter/upvalue/`arguments`/`with` bindings
  with TDZ/const/strict/closure/GC handling, indirect eval global behavior, and non-strict
  var conflict checks. Covered by `stage39_issue16_class.rs` (4 tests),
  `stage40_issue16_rest.rs` (3 tests), `stage40_issue16_eval.rs` (11 tests), and curated
  `language/classes/extends-array-and-null.js`,
  `language/statements/object-rest-computed-keys.js`, and
  `language/statements/direct-eval-lexical.js`. Commits 5e246e8, edfb867, c96ca5d, and
  5845c35.
- **Issue #17 ForIn/ForOf/Switch register release and long chains**: `ForIn`/`ForOf`/
  `Switch` save/restore `next_reg` so temporary registers are released; left-spine
  binary/logical/comma lowering and parser `RedeclarationValidator`/`Validator` traversal
  are iterative, allowing 260 sequential loops/switches and 1000-term operator chains.
  Covered by `stage39_issue17_compiler_regs.rs` (5 tests) and curated
  `language/statements/for-in-of-switch-many.js` /
  `language/expressions/long-operator-chains.js`. Commit 2082729.
- **Issue #18 compiler constant/local hash lookup**: `ConstantKey` hashing deduplicates
  constants (including float bit patterns, `-0`, NaN, atoms, and BigInt) and active-local
  name/slot indexes replace linear scans across shadowing/scopes/captures. A ~2.45 MB
  synthetic function with 20k constants/locals and 320k references compiles in ~0.5 s in
  debug builds. Hard limits remain 65,536 constant-pool entries, 65,535 IC slots, and i16
  jump offsets ±32,767 (no long-jump fallback). Covered by
  `stage39_issue18_compiler_perf.rs` (3 tests) and curated
  `language/statements/large-function-constants-locals.js`. Commit d93c5e3.
- **Curated Test262 expansion**: curated suite now contains **214 `.js` files / 9
  `_FIXTURE.js` fixtures / 205 collected cases** under `built-ins/` and `language/`; the
  compliance gate requires `passed >= 205`. New cases cover issues #1–#18 plus the Symbol
  protocol follow-up: commit 8d66925 added 5 curated cases (3 computed-access cases for
  Issue #13 and 2 try semantics/register-release cases for Issue #14) and raised the
  compliance gate, commit 97685a9 added the symbol descriptions/`@@toPrimitive` case and
  raised the gate at that revision, and commit 494e84c added 8 cases for issues #15–#18
  (`deep-nested-calls.js`, `long-method-chains.js`, `long-operator-chains.js`,
  `extends-array-and-null.js`, `object-rest-computed-keys.js`,
  `direct-eval-lexical.js`, `for-in-of-switch-many.js`, and
  `large-function-constants-locals.js`) and raised the gate to 205. The suite also covers
  with, wrappers, UTF-16 paths, Promise subclass/capability, RegExp protocol/v-mode,
  function metadata, Proxy enumeration, HostObject freeze/seal, module namespace
  descriptors, heap accounting, arrow lexical/derived TDZ, weak keys, Issue #10 built-ins,
  resizable/shared buffers, and FinalizationRegistry.
- **Tests and examples**: `stage24`–`stage40` regression suites cover async semantics,
  string surrogates, Promise capability, RegExp protocol, issues #7–#18, function/Proxy/
  HostObject/module/heap fixes, UTF-16 VM/module/RegExp paths, numeric coercion,
  conformance, JSON/String edges, `with`, Array.join/RegExp source, wrappers, arrow lexical
  captures/derived TDZ, weak keys, Issue #10 built-ins, buffers/FinalizationRegistry,
  computed primitive/string property access, sequential try register release, Symbol
  protocol descriptions/`@@toPrimitive`, deep calls/chains, direct eval, class
  extends Array/null, computed-key object rest, loop/switch register stability, and
  compiler hash performance. The workspace has 464 `#[test]` tests (`js_vm`: 360 across
  63 files, 359 integration + 1 inline). `browser_dom.rs` continues to demonstrate
  `own_keys`/descriptors, callable host objects, and a stateful traced `HostFunction`.

### Fixed

- **Issue #1 leading/trailing-dot decimals**: `.5`, `.5624`, `.01`, `.5e2`, `.5E-2`, `1.`,
  `1.e2`, and `1..toString()` work while `a.5`, `a?.5`, and `1.toString()` remain
  `SyntaxError`; ASI is preserved. Covered by `stage23_issues_syntax.rs` and curated
  `leading-dot-decimals*.js`.
- **Issue #2 switch lexical hoisting**: `let`/`const` declarations in `switch` clauses are
  hoisted to the switch block; regression coverage in `stage23_issues_syntax.rs`,
  `stage23_issues_vm.rs`, and curated switch lexical cases.
- **Issue #3 Unicode identifier escapes**: `\uXXXX`/`\u{...}` escapes work in identifiers,
  property names, labels, and private names; escaped reserved words are rejected in
  identifier positions and accepted in property-name/alias positions. Identifier
  validation now uses the complete Unicode 18.0.0 `ID_Start`/`ID_Continue` tables from
  `unicode_id.rs` (no approximation).
- **Issue #4 lone UTF-16 surrogate escapes**: exact code units are preserved through
  string/template literals, all String methods, VM paths, JSON parse/stringify,
  `Array.prototype.join`, RegExp input/captures/`source`, computed property keys, and
  UTF-16 module hooks. `Runtime::format_value`/`read_string_value` remain display-lossy by
  design; use `js_string_utf16`/`Runtime::read_string_units` for exact units. Covered by
  `stage23_issues_syntax.rs`, `stage25_string_surrogates.rs`, `stage30_string_vm_paths.rs`,
  `stage30_regexp_utf16.rs`, `stage31_json_string_edges.rs`, and `stage32_small_edges.rs`.
- **Issue #5 `in` on functions and static setter receivers**: `in`/`Reflect.has` work on
  `Function`/`NativeFn` values (backing object, function own properties,
  `Function.prototype` chain); arrows no longer report own `prototype`; primitives still
  throw `TypeError`. Class static setters receive the constructor function as `this`
  through `SetProp`/`SetElem`/`Reflect.set`/`Object.defineProperty`/`super` (including
  Babel private static helpers). Function kind metadata now also fixes class/object
  methods and async non-generator function `prototype`/constructability behavior. Covered
  by `stage23_issues_vm.rs` and `stage29_function_prototype.rs`.
- **Issue #6 module export/import names and `for..in` destructuring**: module names accept
  reserved words, escaped keywords, and string literals (`export { x as default }`,
  `export { default as foo } from`, `export { x as "foo-bar" }`, string imports/re-exports,
  `export * as "..."`) with live bindings, dynamic import, and namespace access. `for..in`
  supports destructuring declarations/assignments with per-iteration lexical scopes and
  `var` hoisting. Covered by `stage23_issues_syntax.rs` and curated module/for-in cases.
- **Issue #7 Array/String/wrapper own descriptors**: shared own-property descriptor/key
  enumeration across `Object.getOwnPropertyDescriptor(s)`, `Reflect.getOwnPropertyDescriptor`,
  `hasOwnProperty`/`Object.hasOwn`, `keys`/`values`/`entries`, `getOwnPropertyNames`/
  `Symbols`, and Proxy invariants. Array `length` and present canonical indices track
  sparse holes and frozen/writable flags; primitive String and String wrapper `length`/
  index descriptors, wrapper construction/coercion, and array/string-aware
  `Object.defineProperty`/`Reflect.defineProperty` are supported. Covered by
  `stage27_issue7_descriptors.rs` (6 tests).
- **Issue #8 register-heavy array literals**: the contiguous-register `ArrayLiteral` fast
  path is compiled speculatively and rolled back (code/constants/IC slots/exception
  handlers/nested protos/upvalues/captured-local flags) on register-limit errors, retrying
  with the low-register `NewArray(0)+SpreadPush` path while preserving the fast path for
  safe flat literals. Covered by `stage27_issue8_array_literal.rs` (6 tests) and curated
  `large-nested-array-literals.js`.
- **Issue #9 RegExp after control-flow headers**: the lexer recognizes RegExp literals
  after `if`/`for`/`while` headers (including an empty `for` header) while preserving
  division after grouping/calls/statements, nested headers, and header contents. Covered
  by `stage28_issue9_regex_header.rs` (6 tests) and curated
  `regexp-after-control-headers.js`.
- **Issue #10 Date/String/escape/TypedArray/Object/Array.fromAsync gaps**: implemented the
  missing built-ins and Annex B helpers listed above, including Date local=UTC semantics,
  escape/unescape UTF-16 code-unit behavior, String well-formed helpers and locale aliases,
  TypedArray static/prototype additions, Array.fromAsync iterator close and custom
  constructors, and Object.prototype Annex B accessor validation/prototype lookup. Covered
  by `stage35_builtins_issue10.rs` and curated cases.
- **Issue #11 arrow lexical `this` and derived constructor `super()`/return semantics**:
  arrows capture lexical bindings instead of reading the caller frame, shared derived
  `this` cells update after `super()`, pre-super `this`/`super.prop` reads throw
  `ReferenceError`, duplicate `super()` throws `ReferenceError` after invoking the super
  constructor, and derived returns follow object/primitive/undefined rules. Class
  field/static-block `new.target` is valid and undefined. Covered by
  `stage34_arrow_lexical.rs` and curated cases.
- **Issue #12 weak collection keys and iterator protocol**: WeakMap/WeakSet/WeakRef now
  accept all object-like values and non-registered symbols as weak keys, reject
  registered symbols/primitives, generalize ephemeron/WeakRef pruning across arenas, and
  make WeakMap/WeakSet constructors use the iterator protocol with iterator close on
  errors. Covered by `stage34_weak_keys.rs` and curated cases.
- **Issue #13 computed primitive/string property access**: computed property access on
  String primitives now resolves `"length"`, canonical indices, out-of-range keys, methods,
  accessors, Symbol keys, and lone-surrogate code units; Number/Boolean/Symbol/BigInt
  computed access resolves prototype methods/getters and computed Symbol keys with correct
  primitive receivers and dot-access parity, while nullish bases still throw `TypeError`.
  Covered by `stage37_issue13_elem.rs` (3 tests) and curated computed-property cases.
- **Issue #14 try/catch/finally temporary register leak**: sequential `try`/`catch` and
  `try`/`finally` blocks no longer retain temporary exception/rethrow registers after
  compilation, so functions with hundreds of try blocks compile and run within the
  255-register limit without changing catch/finally behavior. Covered by
  `stage37_issue14_try_regs.rs` (8 tests) and curated try cases.
- **Symbol protocol descriptions and `@@toPrimitive`**: well-known symbols expose their
  spec names through `description`/`toString`/`String()` and wrapper accessors, and
  `Symbol.prototype[@@toPrimitive]` ignores the hint and returns the symbol per
  ECMA-262/Node v22 while explicit `String(Symbol())` remains descriptive and implicit
  coercion throws `TypeError`. Covered by `stage38_symbol_protocol.rs` (1 test) and
  curated `well-known-descriptions-and-to-primitive.js`.
- **Issue #15 deep call/method-chain compilation**: deeply nested calls and method chains
  no longer fail on register/compiler recursion limits; wide spill slots and the iterative
  spill compiler preserve evaluation order, receiver binding, optional/spread/new forms,
  exceptions, closures, async/generators, and GC. Covered by
  `stage40_issue15_calls.rs` (8 tests) and curated deep-call/method-chain cases. Commit
  0a0eb2b.
- **Issue #16 class/object-rest/direct-eval fixes**: `class extends Array` now behaves as
  a real Array subclass (exotic elements, species, `Array.of`/`Array.from`, methods,
  `Reflect.construct`), `class extends null` establishes the null prototype and
  constructor chain and rejects `super()`, computed-key object rest honors key coercion,
  ordering, symbols, getters, and Proxy sources, and direct eval resolves caller
  lexical/parameter/upvalue/`arguments`/`with` bindings (TDZ/const/strict/closures/GC,
  indirect global eval). Covered by `stage39_issue16_class.rs` (4 tests),
  `stage40_issue16_rest.rs` (3 tests), `stage40_issue16_eval.rs` (11 tests), and curated
  cases. Commits 5e246e8, edfb867, c96ca5d, 5845c35.
- **Issue #17 ForIn/ForOf/Switch register leak and chain depth**: `next_reg` is saved and
  restored around ForIn/ForOf/Switch temporaries, and long binary/logical/comma chains and
  parser validators are processed iteratively, so 260 sequential loops/switches and
  1000-term chains compile without register exhaustion or stack overflow. Covered by
  `stage39_issue17_compiler_regs.rs` (5 tests) and curated cases. Commit 2082729.
- **Issue #18 compiler quadratic constant/local lookup**: constant deduplication uses a
  hash index keyed by value representation (including float bits, `-0`, NaN, atoms, and
  BigInt) and active locals use name/slot hash indexes, eliminating O(N²) compilation for
  large functions (20k constants/locals, 320k references, ~2.45 MB synthetic source
  compiles in ~0.5 s debug). Covered by `stage39_issue18_compiler_perf.rs` (3 tests) and
  curated `large-function-constants-locals.js`. Commit d93c5e3.
- **Resizable/shared buffers and FinalizationRegistry fixes**: ArrayBuffer resize/transfer
  detaches old buffers and preserves resizable metadata where required; TypedArray/DataView
  enforce resizable/detached bounds; SharedArrayBuffer grow/slice/views and structuredClone
  copies work with separate prototypes; FinalizationRegistry validates targets/tokens/held
  values and queues cleanup microtasks for dead targets. Covered by
  `stage36_buffer_finalization.rs` and curated cases.
- **Test262-driven fixes**: `for await` destructuring binding/assignment patterns and
  destructuring iterator close; `switch` lexical hoisting and single-statement declaration
  errors; Promise combinator streaming iteration, iterator close on error, element guards,
  and capability rejection; TypedArray shared prototype accessors and constructor chain;
  Unicode whitespace/line terminators; async generator own `prototype` and `SetFunctionName`;
  Promise resolving-function metadata and descriptors; class static `await` binding early
  errors; async generator early errors; named function expression self-binding and
  implicit `arguments`; for-await `in`/sloppy arguments/eval handling; PromiseResolve
  constructor lookup and iterator return close. Covered by `stage22_test262_fixes.rs` and
  `stage31_conformance.rs`.
- **String/JSON/RegExp wrapper and UTF-16 fixes**: String method receivers/arguments use
  spec ToString ordering without lossy fallbacks; JSON stringify uses UTF-16 buffers with
  clamped gaps and exact replacer/toJSON key/this semantics; JSON.parse coerces input via
  exact ToString; RegExp runs on UTF-16 code-unit tokens with lone-surrogate support,
  exact capture/indices offsets, raw constructor source escaping, and `lastIndex` ToNumber
  coercion. `String(Object(Symbol("x")))`, template literals, array joins, and value-to-
  string helpers throw `TypeError` when object coercion yields a Symbol primitive, while
  explicit `String(Symbol())` keeps the descriptive string. Covered by
  `stage30_*`, `stage31_json_string_edges.rs`, `stage32_small_edges.rs`, and
  `stage33_wrappers.rs`.
- **Primitive coercion and Promise/async conformance gaps**: functions/native functions
  participate in ToPrimitive/arithmetic/comparison/unary coercion; `Object(primitive)`
  creates real wrappers; Promise combinators have correct descriptors, already-called
  guards, anonymous resolving functions, and capability rejection; parser early errors
  cover async generator `super`/`await`/`yield`, rest trailing commas, and yield-star
  newline; generator return runs iterator cleanup and rejects non-object iterator return
  results. Covered by `stage31_conformance.rs`.

### Changed

- **Module namespace descriptors/order**: namespace own keys are UTF-16-sorted and expose
  `writable: true`/`enumerable: true`/`configurable: false`; `Object.freeze` and mutation
  attempts follow Module Namespace exotic semantics.
- **Heap accounting**: `approx_heap_bytes` now includes Map/Set entry/value storage and
  table overhead; `Map.set`/`Set.add` and `structuredClone` precheck payload growth.
- **HostObject and HostHooks**: `HostObject` supports freeze/seal/isFrozen/isSealed hooks;
  `HostHooks` supports UTF-16 module loader/resolver hooks with backward-compatible
  default delegation.
- **Curated Test262 and external probe**: curated suite is 214 `.js` / 9 fixtures / 205
  collected with gate `passed >= 205`. Informational local probe on pinned
  `tc39/test262` `3bdf15a6e251c469fea90cc613486b84272785a7`: targeted subsets before
  `with` were 2441/2448 (99.71%); after `with`, `with` 181/181, `addition` 48/48, `let`
  145/145, `Promise/{all,allSettled,any,race}` each 100%, `for-await-of` 1234/1234, and
  `async-generator` **631/631 (100%)** including all 11 eval-filtered cases. Additional
  probes: `arrow-function` 341/348 (97.99%; remaining syntax/eval/restricted-property
  pre-existing), `WeakMap` 107/141 (75.89%; remaining upsert/metadata/newTarget/array
  accessor), `WeakSet` 77/85 (90.59%), `WeakRef` 23/29 (79.31%), and `this` 6/6. The
  official workflow remains informational and non-blocking.
- **Formatting/docs**: README, AGENTS, architecture, CHANGELOG, SECURITY, and CONTRIBUTING
  synchronized with current counts, test files, capabilities, and remaining limitations.

### Known limitations

- **Direct eval**: direct eval resolves caller lexical/parameter/upvalue/`arguments`/`with`
  bindings with TDZ/const/strict/closure/GC support and indirect eval remains global, but
  non-strict direct eval `var`/function declarations stay eval-local instead of
  leaking/updating the caller var/parameter environment, and parser-contextual
  `new.target`/`super` inside eval source is unsupported (`SyntaxError`).
- **Display-lossy string helpers**: `Runtime::format_value`/`read_string_value` are
  display-oriented lossy UTF-8 views; use `js_string_utf16`/`Runtime::read_string_units`
  for exact lone-surrogate units. Default `Array.prototype.sort` string comparison also
  goes through this display view.
- **Array attribute/hole model**: array elements use a compact vector plus a single
  `frozen` flag rather than independent per-index attributes; defining one index as
  non-writable/non-configurable can freeze the whole array, and `new Array(n).fill(undefined)`
  leaves holes instead of creating present properties.
- **RegExp edges**: ignore-case matching uses Rust simple `to_lowercase` rather than full
  Unicode CaseFolding (multi-character folding/exceptions). The generic `exec`-based
  `RegExp.prototype[Symbol.split]` fallback for non-builtin regexp-like objects simplifies
  code-unit stepping/flag handling. `new RegExp(lone).source` raw source preservation is
  fixed.
- **Promise/function edges**: native built-ins are not individually realm-tagged, so
  cross-realm Promise constructor calls tag with the caller realm; `Promise.prototype.then`
  requires an actual engine Promise exotic rather than arbitrary thenable/object receivers.
- **Date/String/Intl edges**: engine local time is fixed to UTC, so
  `Date.prototype.getTimezoneOffset()` returns 0 for valid dates, local `set*`/`setYear`
  compute in UTC, and `toLocaleDateString`/`toLocaleTimeString` alias `toDateString`/
  `toTimeString` without Intl/timezone support. `String.prototype.normalize` validates
  NFC/NFD/NFKC/NFKD but is identity because no Unicode normalization tables are bundled;
  `localeCompare` ignores locales/options and compares UTF-16 code units;
  `toLocaleLowerCase`/`toLocaleUpperCase` ignore locale and alias case conversion.
- **SharedArrayBuffer/weak collections/FinalizationRegistry edges**: SharedArrayBuffer is
  single-runtime only (fixed/growable buffers, views, slice/grow; no Atomics or
  cross-thread sharing); structuredClone copies it and rejects transfer. WeakMap/WeakSet
  lack proposal upsert methods (`getOrInsert`/`getOrInsertComputed`) and have metadata/
  newTarget/array-accessor conformance gaps. FinalizationRegistry cleanup is a GC-driven
  microtask approximation queued during weak pruning; timing is not guaranteed and held
  values are retained until cleanup runs.
- **Detached view contract**: after ArrayBuffer transfer/detach, TypedArray
  length/byteLength/byteOffset are 0 and DataView `byteLength`/`byteOffset` getters return
  0 (existing contract), while TypedArray/DataView methods throw `TypeError`.
- **Proxy/HostObject**: HostObjects cannot be Proxy targets and are rejected by
  `structuredClone`; `HostObject::trace`/`HostFunction::with_trace` must mark every stored
  JS reference.
- **Modules**: cyclic re-export/star resolution beyond tested cases remains best-effort;
  default `load_module_utf16`/`resolve_module_utf16` delegate lossily to legacy `&str`
  hooks unless overridden.
- **Resource limits/non-GC metadata**: `max_heap_bytes` is approximate (though now includes
  Map/Set payloads); host callbacks and source compilation are outside fuel accounting.
  Parser depth 128 limits nested calls to ~126; method chains are larger via the CLI stack
  (~300 safe in 2 MB test threads); compiler depth is 192; constant pool 65,536, IC slots
  65,535, and i16 jump offsets ±32,767 are hard limits without long-jump fallback.
  `ShapeTree`, compiled bytecode `protos`, IC `feedback`, and interned `AtomTable` (including
  its UTF-16 side table) grow monotonically and are not GC-reclaimed. There is no JIT;
  `Runtime` is single-threaded and the core performs no OS I/O, timers, or event loop.
- **Test262 scope**: the curated suite is the required gate (205 collected from 214 `.js`
  files; 9 fixtures, gate `passed >= 205`); official `tc39/test262` remains informational/
  non-blocking with incomplete harness support (limited `$262`, no dual strict/sloppy
  execution, simplified frontmatter, no per-test wall-clock timeout, and known harness-file
  incompatibilities). Additional probe gaps include arrow-function syntax/eval/
  restricted-property, WeakMap upsert/metadata/newTarget/array-accessor, and remaining
  WeakSet/WeakRef cases. Full official Test262 conformance is not claimed.

## [0.1.0] - 2027-01-02

Initial public release of the scratch, zero-external-dependency JavaScript engine for a
lightweight custom browser. The workspace contains `js_common`, `js_syntax`, `js_bytecode`,
`js_vm`, `js_ffi`, `js_cli`, and `js_test262`; all core crates and examples are
`#![forbid(unsafe_code)]`, and `unsafe` is confined to the C ABI boundary in `js_ffi`.

### Added

- **Language syntax**: `let`/`const`/`var` with TDZ, destructuring (declarations,
  assignments, defaults, rest, holes), templates and tagged templates, `?.`/`??`/logical
  assignment, arrow functions, classes with `extends`/`super`/`static` blocks and
  public/static/`#private` fields, methods, getters/setters, and `#field in obj`.
- **Strict mode**: `"use strict"` directives, module/class strictness, parser context
  validation and early errors, strict `this`/assignment/`delete` semantics.
- **ES modules**: lexical module scope, live imported bindings, `export *`, `export * as
  ns`, named re-exports, live `export default` function/class bindings, immutable namespace
  objects, cyclic imports, module cache/evaluation promises, dynamic `import()`,
  `import.meta`, and top-level `await` with microtask resumption.
- **Functions and concurrency**: closures with open/closed upvalues, `arguments`,
  generators (`function*`, `yield`, `yield*`, `.next`/`.return`/`.throw`), `async`/`await`
  and `Promise` reactions driven by an explicit embedder-drained microtask queue.
- **Values and built-ins**: IEEE 754 `Number`, arbitrary-precision `BigInt`
  (`asIntN`/`asUintN`), NaN-boxed `JsValue` with SSO strings, Latin-1/UTF-16 strings,
  `Symbol` and well-known symbols, `Object`, `Array`, `String`, `Number`, `Math`, `Date`,
  `JSON`, URI helpers, `Error` hierarchy (including `AggregateError` and `cause`),
  `Promise` combinators, `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `Proxy`/`Reflect`,
  `ArrayBuffer`, all 11 `TypedArray` kinds, `DataView`, and `structuredClone`.
- **Regular expressions**: scratch Thompson NFA / PikeVM engine for ordinary patterns
  (`MAX_PIKE_STEPS = 50_000_000`) plus a step-limited backtracker
  (`MAX_BACKTRACK_STEPS = 500_000`) for backreferences and lookbehind; exceeding either cap
  throws a catchable `RangeError`.
- **VM and object model**: 32-bit fixed-width bytecode ISA, register-based interpreter,
  12-byte `ObjectRecord`, shared `Shape` transition tree, 4-way polymorphic inline cache,
  exception handler tables, and two-word property instructions.
- **Memory management**: typed generational arenas and incremental tri-color mark-and-sweep
  GC with split marking/sweeping budgets, write barriers, ephemeron handling, weak
  collections, GC-managed native function entries and symbols, `HostObject` tracing, and
  `Runtime::create_realm`/`destroy_realm` teardown and slot reuse.
- **Embedder API**: `Runtime`/`Realm` separation, `HostHooks` injection
  (`StdoutHostHooks`, `BufferHostHooks`, module loader, interrupt polling), `HostObject`
  with `get_prop`/`set_prop`/`trace`, `drain_microtasks`, `gc_step`/`collect_garbage`, fuel
  limits, `InterruptHandle`, max heap and call-stack limits. `browser_dom.rs` is a
  reference DOM-style embedder example.
- **C ABI (`js_ffi` / `include/js_engine.h`)**: `rlib`/`staticlib`/`cdylib` builds,
  version/ABI macros, error strings and status codes, script/module evaluation, microtask
  draining, GC stepping, limit setters, and cross-thread interrupt control.
- **CLI (`js_cli`)**: `-e/--eval`, file and `.mjs`/`--module` execution, `--dump-bc`,
  `--stress-gc`, `--gc-stats`, `--max-fuel`, and line REPL.
- **Compliance and quality infrastructure**: Test262-compatible runner with frontmatter,
  assertion prelude, `$262`/`$DONE` and curated compliance suite; deterministic xorshift
  fuzz-smoke test (`stage16_fuzz_smoke.rs`); in-process benchmark example (`bench.rs`,
  full and `quick` modes); multi-OS CI matrix (Ubuntu/macOS), release-check job, and Nix
  flake checks.

### Known limitations

The initial release had earlier limitations in RegExp property escapes/v-mode/prototype
symbol methods, Proxy enumeration, HostObject freeze/seal, module namespace ordering and
descriptors, Map/Set heap accounting, async generator/iterator semantics, Promise
capability/subclass support, Unicode identifier tables, lone-surrogate string/JSON/RegExp
paths, function prototype metadata, `with`, and wrapper objects. These were addressed in
the Unreleased changes above; remaining limitations are documented in the current
Unreleased section, [README.md](README.md), and [SECURITY.md](SECURITY.md).

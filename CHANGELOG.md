# Changelog

All notable changes to this project are documented in this file. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Informational external Test262 CI**: added `.github/workflows/test262-external.yml`
  (`workflow_dispatch` and weekly `schedule` only, job-level `continue-on-error: true`)
  that sparse-clones `tc39/test262` at pinned commit
  `3bdf15a6e251c469fea90cc613486b84272785a7`, runs tiny 100% directories plus
  `--limit 30` smoke sets under `timeout 60s`, writes summaries to
  `$GITHUB_STEP_SUMMARY`, and uploads JSON reports as artifacts. The curated in-repo
  suite remains the required CI gate.
- **Expanded `HostObject` API** (backward-compatible defaults): key-aware
  `get_prop_key`/`set_prop_key` with symbol support, `own_keys`,
  `get_own_property_descriptor`/`define_own_property` with public
  `HostPropertyDescriptor` (data/accessor values and
  writable/enumerable/configurable flags plus builder helpers),
  `delete_own_property`, `has_property`, `is_extensible`/`prevent_extensions`,
  and callable/constructable behavior (`is_callable`/`call`,
  `is_constructor`/`construct`). Host own keys and descriptors are honored by
  `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/
  `getOwnPropertyDescriptor(s)`/`assign`/`defineProperty`/`hasOwn`/
  `isExtensible`/`preventExtensions`/`getPrototypeOf`, `Reflect.*`,
  `JSON.stringify`, `for...in`, object spread, `in`/`delete`, and property
  get/set. Callable host objects integrate with `typeof`, call/new dispatch,
  `instanceof`, `Function.prototype.{call,apply,bind,toString}`, and
  `format_value`.
- **`HostFunction`** convenience wrapper for stateful callable host objects:
  captures `FnMut` callbacks plus optional trace/constructor hooks, with
  `with_constructor_prototype` for own `prototype` properties. `HostFunction`
  and `HostPropertyDescriptor` are re-exported from `js_vm`.
- **Per-realm microtasks**: `MicrotaskQueue` entries are now tagged with their
  originating `RealmId` (`QueuedMicrotask`); Promise reactions use
  `PromiseRecord.realm`, async resumes use `SuspendedAsyncFrame.realm`, and
  `queueMicrotask` uses the caller realm. `Runtime::drain_microtasks(realm)`
  executes only that realm's FIFO queue and leaves other realms queued;
  `has_pending_microtasks_for(realm)` is added. Destroying a realm drops its
  queued microtasks and cancels scheduled host tasks.
- **Event-loop / rejection hooks**: `HostHooks::on_unhandled_rejection(realm,
  promise, reason, handled)` runs alongside the JS rejection tracker;
  `HostHooks::schedule_task(realm, callback)` / `cancel_task(realm, id)` back
  `Runtime::schedule_task`/`cancel_task` (whose callbacks are GC-traced while
  pending) and host-driven JS `setTimeout`/`clearTimeout` globals (the delay
  argument is advisory; no internal event loop or timer thread is created).
- **Async generators and `for await...of`**: `async function*`
  declarations/expressions and object/class async generator methods return async
  generator objects with promise-returning `next`/`return`/`throw`, FIFO-queued
  concurrent requests, `Symbol.asyncIterator` returning self, and
  `[object AsyncGenerator]` tagging. Async generators support `await`, `yield`
  (the operand/thenable is awaited; a rejected operand injects a throw at the
  yield point), and async `yield*` over sync/async iterables. `for await (... of
  ...)` works in async functions/generators and module top-level await, prefers
  `Symbol.asyncIterator` and falls back to sync iterables, awaits the next-result
  object and value, and is rejected in sync contexts, `for await...in`, and
  classic `for await (;;)`. Adds `GetAsyncIterator`/`CallIteratorNext`/
  `RequireObject` opcodes, `RealmData` async iterator/generator prototypes, and
  GC tracing for request queues, `current_request`, and async-frame
  `generator_id`/`raw_args`. Covered by `stage21_async_generators.rs` and the
  curated Test262 async-generator/for-await-of cases; see Known limitations
  below.
- **Resource limits and runtime hardening**: `tick_work`/`work_step`/
  `alloc_work_step` checkpoints in built-in loops (every 1024 iterations;
  allocation steps also run `gc_safepoint`); RegExp `StepLimiter` polling every
  4096 steps with `MAX_PIKE_STEPS = 50_000_000` and
  `MAX_BACKTRACK_STEPS = 500_000` mapped to catchable `RangeError`;
  `max_fuel == 0` still polls the interrupt flag and
  `HostHooks::check_interrupt`; `drain_microtasks` resets fuel once per
  top-level drain; generator/async resume enforces `max_call_stack_depth`;
  parser/compiler/JSON/`structuredClone` nesting caps of 128/70/128/128;
  `ensure_heap_bytes` with a GC retry before `OutOfMemory`; fallible buffer
  allocation, checked length caps, and a 512 MiB single-allocation cap;
  `approx_heap_bytes` includes BigInt limbs, property-slot values, buffers,
  arrays, strings, protos, and shapes (Map/Set payloads are not separately
  counted). `Interrupted` and `OutOfMemory` remain uncatchable. Covered by
  `stage20_limits.rs`.
- **Tests and examples**: `stage19_host_api.rs` covers host enumeration,
  descriptors, define/delete/has/extensibility, accessors, callable and
  constructable host objects, `HostFunction` GC tracing, per-realm microtask
  isolation, unhandled-rejection/task hooks, and stress GC.
  `stage20_limits.rs` covers fuel/work checkpoints, RegExp step limits,
  microtask drain reset, generator/async resume depth, heap prechecks, huge
  allocations, and parser/JSON/clone depth caps. `browser_dom.rs` demonstrates
  `own_keys`/descriptors and a stateful traced `HostFunction`.

### Fixed

- **Test262-driven fixes**: `for await` destructuring binding/assignment patterns
  and destructuring iterator close; `switch` lexical hoisting and single-statement
  declaration errors; `Promise.all`/`allSettled`/`any`/`race` streaming iteration and
  iterator close on error; TypedArray shared prototype accessors and constructor
  chain; Unicode whitespace/line terminators in the lexer; async generator own
  `prototype` object and function name. Covered by `stage22_test262_fixes.rs`
  (8 tests).
- **Leading-dot decimals (issue #1)**: numeric literals may start with `.` (`.5`,
  `.5624`, `.01`, `.5e2`, `.5E-2`) and end with `.` (`1.`, `1.e2`); `1..toString()`
  works while `a.5`, `a?.5`, and `1.toString()` remain `SyntaxError`s. ASI after
  leading-dot literals is preserved. Covered by `stage23_issues_syntax.rs` and
  `language/expressions/leading-dot-decimals.js`.
- **Switch lexical hoisting (issue #2)**: `let`/`const` declarations in `switch`
  case clauses are hoisted to the switch block. This was already fixed in `fa5eb2e`;
  this batch adds regression coverage in `stage23_issues_syntax.rs`,
  `stage23_issues_vm.rs`, and `language/statements/switch-lexical-declarations.js`.
- **Unicode escapes in identifiers (issue #3)**: `\uXXXX` and `\u{...}` escapes are
  accepted in identifiers, property names, labels, and private names, with code-point
  and identifier-character validation; escaped reserved words are rejected in
  identifier positions (including bindings, labels, and shorthand properties) and
  accepted in property-name/alias positions. Identifier predicates are approximate
  (`char::is_alphabetic`/`is_alphanumeric` plus combining-mark ranges and ZWNJ/ZWJ; no
  full Unicode tables). Covered by `stage23_issues_syntax.rs` and curated
  `identifier-unicode-escapes.js`, `negative-escaped-keyword.js`, and
  `negative-invalid-unicode-escape.js`.
- **Lone UTF-16 surrogate escapes (issue #4)**: string and template literals preserve
  exact lone UTF-16 code units from `\uXXXX`/`\u{...}` escapes via an `AtomTable`
  UTF-16 side table and heap `Utf16` strings. Exact units are preserved through
  `length`/`charCodeAt`/`codePointAt`/`charAt`/`slice`/`substring`/`substr`/`at`/
  `concat`, the `String` constructor/`fromCharCode`/`fromCodePoint`, `+`, ToString,
  templates/tagged templates, `JSON.parse`/`stringify`, and computed property keys.
  `Runtime::format_value`/`read_string_value` and other String methods (`split`/
  `replace`/`indexOf`/`includes`/`startsWith`/`endsWith`, trim/case/pad/repeat, string
  iterator, `String.raw`) remain lossy (may substitute U+FFFD); module specifiers with
  lone surrogates use the lossy atom view. Covered by `stage23_issues_syntax.rs` and
  `string-lone-surrogates.js`.
- **`in` on functions and static setter receivers (issue #5)**: `in` and
  `Reflect.has` now work on `Function`/`NativeFn` values (backing object, function own
  properties, and the `Function.prototype` chain), and arrow functions no longer
  report an own `prototype` in `in`/`hasOwnProperty`/`getOwnPropertyDescriptor`/get/
  set/delete; primitives still throw `TypeError`. Class static setters now receive the
  constructor function as `this` through `SetProp`/`SetElem`/`Reflect.set`/
  `Object.defineProperty`/`super` (fixing Babel private static field helpers). Class/
  object methods and async non-generator functions still report an own `prototype`
  because `FunctionProto` lacks `is_method` metadata. Covered by
  `stage23_issues_vm.rs`.
- **Module export/import names and `for..in` destructuring (issue #6)**: module
  export/import names accept reserved words, escaped keywords, and string literals
  (including `export { x as default }`, `export { default as foo } from`,
  `export { x as "foo-bar" }`, string imports/re-exports, and `export * as "..."`)
  with live bindings, dynamic import, and namespace access. `for..in` supports
  destructuring binding/assignment patterns with per-iteration lexical scopes and
  `var` hoisting. Issue sub-items #6.1/#6.2 already passed before this batch; #6.3/
  #6.4 were fixed here. Covered by `stage23_issues_syntax.rs` and curated
  `export-string-names.js` and `for-in-destructuring.js`.
- **Issue-fix regression coverage**: added `stage23_issues_vm.rs` (6 tests),
  `stage23_issues_syntax.rs` (7 tests), and 8 new curated Test262 cases (plus 1
  fixture), bringing the curated suite to 106 collected cases from 114 `.js` files.

### Changed

- Host property paths in the VM now dispatch through descriptor-aware
  key-aware helpers; the VM snapshots `HostObject::trace` roots before invoking
  host callbacks and applies write barriers for host-stored symbol keys/values.
- `MicrotaskQueue::enqueue`/`enqueue_job`/`pop` are realm-aware; `MicrotaskJob`
  remains the job payload inside `QueuedMicrotask`.
- `js_runtime_has_pending_microtasks` reports pending jobs for the default
  realm to match `js_runtime_drain_microtasks`.
- Built-in loops and the RegExp engines now poll fuel/interrupts through work
  checkpoints instead of running unthrottled; allocations enforce the
  single-allocation cap and approximate byte budget. `max_fuel == 0` disables
  only fuel accounting, not interrupt polling.

### Known limitations

- **Async generators / `for await`**: sync and async `yield*` do not forward
  received `next`/`throw`/`return` arguments to the delegated iterator; loop-body
  iterator close (`return()`) on abrupt `break`/`continue`/`throw`/`return` is not
  implemented for sync or async `for-of`/`for await` (destructuring iterator close
  is covered); `return(v)` on a suspended-yield async
  generator completes immediately without running pending `finally` blocks
  (mirrors sync generators); open upvalues across `await` are closed at
  suspension and closure-mutated outer locals are not synced back on resume; the
  sync `for await` fallback returns the sync iterator directly rather than a full
  `AsyncFromSyncIterator` object/prototype with `throw`/`return` forwarding;
  async generator execution may start synchronously inside `next()` up to the
  first await/yield (microtask timing approximation).
- **Test262 conformance gaps**: async generator parameter timing/default TDZ/`length`,
  loop-body abrupt iterator close for `for-of`/`for await`, some async-from-sync
  tick ordering, sloppy arguments/eval bindings, strict/redeclaration parse
  validation, approximate Unicode identifier predicates, per-iteration for-let
  freshness, and Promise capability/subclass constructors remain. External official
  Test262 subsets are informational only; see `docs/architecture.md` §9.
- **Strings / lone surrogates**: lone UTF-16 surrogate escapes are preserved through
  the core APIs listed under Fixed (issue #4), but `Runtime::format_value`/
  `read_string_value` and the remaining String methods (`split`/`replace`/`indexOf`/
  `includes`/`startsWith`/`endsWith`, trim/case/pad/repeat, string iterator,
  `String.raw`) may replace them with U+FFFD; module specifiers with lone surrogates
  use the lossy atom view. The `AtomTable` UTF-16 side table is non-GC metadata.
- **Escaped identifier predicates**: Unicode escape validation uses approximate
  `char::is_alphabetic`/`char::is_alphanumeric` plus combining ranges and ZWNJ/ZWJ
  rather than full `ID_Start`/`ID_Continue` tables.
- **Function `prototype` metadata**: arrow functions have no own `prototype`, but
  class/object methods and async non-generator functions still report one through
  `in`/`hasOwnProperty`/`getOwnPropertyDescriptor`/get/set/delete because
  `FunctionProto` lacks method metadata.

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
- **ES modules**: lexical module scope, live imported bindings (named, default,
  namespace), `export *`, `export * as ns`, named re-exports, live `export default`
  function/class bindings, immutable namespace objects (`Symbol.toStringTag = "Module"`,
  non-extensible, TDZ-aware, live data properties), cyclic
  imports without deadlock, module cache and evaluation promises, dynamic `import()`,
  `import.meta`, and top-level `await` with microtask resumption (static importers await
  pending async dependencies). Curated module compliance cases cover live bindings,
  re-exports/star ambiguity, namespace immutability, TLA, dynamic import, and early errors.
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
  (`MAX_BACKTRACK_STEPS = 500_000`) for backreferences and lookbehind; exceeding
  either cap throws a catchable `RangeError`. Lookahead/lookbehind, numeric and named
  backreferences, named groups, `d` indices, `g`/`i`/`m`/`s`/`y`/`d`/`u`/`v` flags,
  and a limited `\p{...}` subset (General_Category `L`/`Lu`/`Ll`/`N`/`Nd`/`Z`,
  `ASCII`, `White_Space`, `Script=Latin/Greek/Cyrillic`) are supported. `v` rejects
  set operations, nested classes, and `\q{...}` with `SyntaxError`.
  `.test`/`.exec` with `.index`/`.input`/`compile`, and `String`
  match/matchAll/replace/search/split integration.
  `RegExp.prototype[Symbol.match/replace/search/split]` is not implemented.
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

- **RegExp**: ordinary patterns use the PikeVM (`MAX_PIKE_STEPS = 50_000_000`);
  backreferences/lookbehind use the backtracker (`MAX_BACKTRACK_STEPS = 500_000`);
  both report a catchable `RangeError` on overflow. `\p{...}` supports only the subset
  above. `v` supports `u`-equivalent matching and the `unicodeSets` property but rejects
  set operations (`--`/`&&`), nested character classes, and `\q{...}` with
  `SyntaxError`. `RegExp.prototype[Symbol.match/replace/search/split]` is not
  implemented; `String.prototype` methods handle built-in RegExp objects directly.
- **Proxy**: `for...in` and object spread (`CopyProps`) are VM-opcode paths and do not
  consult Proxy traps. Host objects cannot be Proxy targets.
- **structuredClone**: `transfer` moves ArrayBuffers only. Functions, symbols,
  WeakMap/WeakSet/WeakRef, Promise, Generator, Proxy, HtmlDda, and host objects are
  rejected with `TypeError`; Map/Set/Date/RegExp/TypedArray/DataView/Error and cyclic
  graphs are cloned.
- **Module namespaces**: non-extensible with null prototype and live enumerable
  non-writable/non-configurable data properties mirrored from binding cells.
  `export *` names are appended after local exports, so own-key enumeration order is
  definition order rather than the specification's sorted order; ambiguous names are
  excluded and the `writable: true` descriptor attribute is not reproduced. Assignments
  to imported bindings are rejected at compile time as `SyntaxError`s. Link-time
  resolution of cyclic re-exports/stars still being instantiated is best-effort.
- **HostObject**: no dedicated `Object.freeze`/`Object.seal` hooks (only
  `is_extensible`/`prevent_extensions`); host objects cannot be Proxy targets and are
  rejected by `structuredClone`. `HostObject::trace`/`HostFunction::with_trace` must
  mark every stored JS reference.
- **Resource limits**: `max_heap_bytes` is an approximate estimate from fixed per-slot
  constants plus buffers, arrays, strings, BigInt limbs, property-slot values, protos,
  and shapes; Map/Set payloads are not separately counted. Built-in work checkpoints
  run every 1024 iterations and RegExp polls every 4096 steps; host callbacks and
  source compilation are outside fuel accounting. Single allocations are capped at
  512 MiB; parser/compiler/JSON/clone nesting caps are 128/70/128/128;
  `max_call_stack_depth` applies to calls, module entry, and generator/async resume
  (`RangeError`); fuel exhaustion and heap-limit failures are uncatchable
  `Interrupted`/`OutOfMemory`.
- **Non-GC metadata**: `ShapeTree` shapes/transitions, compiled bytecode protos,
  inline-cache feedback, and the interned `AtomTable` grow monotonically. Destroying a
  realm reclaims objects, native functions, and symbols, but not this metadata;
  bounding it would require a generation/compaction redesign.
- **Runtime model**: there is no JIT and no `unsafe` in the engine core; hot-path
  performance relies on the bytecode interpreter, `Shape` caching, and the 4-way PIC.
  `Runtime` is single-threaded and not `Send`/`Sync`; only `InterruptHandle` is safe to
  use from another thread. The engine core performs no OS I/O, timers, event loop, or
  thread management; embedders inject host behavior through `HostHooks`, drive
  per-realm `drain_microtasks`, and schedule `gc_step`.
- **Untrusted input**: still requires host-side limits and sandboxing as described in
  [SECURITY.md](SECURITY.md).

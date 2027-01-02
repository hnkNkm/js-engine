# Changelog

All notable changes to this project are documented in this file. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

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
- **Tests and examples**: `stage19_host_api.rs` covers host enumeration,
  descriptors, define/delete/has/extensibility, accessors, callable and
  constructable host objects, `HostFunction` GC tracing, per-realm microtask
  isolation, unhandled-rejection/task hooks, and stress GC. `browser_dom.rs`
  demonstrates `own_keys`/descriptors and a stateful traced `HostFunction`.

### Changed

- Host property paths in the VM now dispatch through descriptor-aware
  key-aware helpers; the VM snapshots `HostObject::trace` roots before invoking
  host callbacks and applies write barriers for host-stored symbol keys/values.
- `MicrotaskQueue::enqueue`/`enqueue_job`/`pop` are realm-aware; `MicrotaskJob`
  remains the job payload inside `QueuedMicrotask`.
- `js_runtime_has_pending_microtasks` reports pending jobs for the default
  realm to match `js_runtime_drain_microtasks`.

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
- **Regular expressions**: scratch Thompson NFA / PikeVM engine with linear worst-case
  matching (`O(pattern_len * input_len)`), avoiding backtracking ReDoS behavior;
  `.test`/`.exec` with `.index`/`.input`, `String` match/replace/split integration.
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

- `ShapeTree` shapes/transitions, compiled bytecode protos, inline-cache feedback, and the
  interned `AtomTable` are non-GC metadata and grow monotonically. Destroying a realm
  reclaims objects, native functions, and symbols, but not this metadata; bounding it
  would require a generation/compaction redesign.
- Module namespaces are implemented as non-extensible objects with null prototypes and
  live enumerable non-writable/non-configurable data properties mirrored from binding
  cells; `export *` names are appended after local exports, so own-key enumeration order
  is definition order rather than the specification's sorted order. Ambiguous `export *`
  names are excluded. Assignments to imported bindings are rejected at compile time as
  `SyntaxError`s. Experimental link-time resolution of cyclic re-exports/stars that are
  still being instantiated is best-effort.
- There is no JIT and no `unsafe` in the engine core; hot-path performance relies on the
  bytecode interpreter, `Shape` caching, and the 4-way PIC.
- The engine core performs no OS I/O, timers, or thread management. Embedders must inject
  host behavior through `HostHooks`, drive `drain_microtasks`, and schedule `gc_step`.
- `Runtime` is single-threaded and not `Send`/`Sync`; only `InterruptHandle` is safe to
  use from another thread.
- Passing large or adversarial untrusted input still requires host-side limits and
  sandboxing as described in [SECURITY.md](SECURITY.md).

# Security Policy

## Reporting a vulnerability

Please do not open a public issue with exploit details for an unpatched vulnerability.
Use GitHub's private vulnerability reporting for this repository if it is enabled, or
contact the maintainer through GitHub (`@hnkNkm`) to arrange a private report. Include:

- the affected commit or version,
- a minimal reproducer (JavaScript source, embedding/C API calls, and toolchain),
- the observed impact (panic/crash, incorrect memory access, resource exhaustion, sandbox
  escape, etc.), and
- any suggested mitigation.

No dedicated security email address is published; GitHub is the source of truth for
project contacts. We will acknowledge a report as soon as practical and coordinate
disclosure after a fix is available.

## Security model

`js-engine` is a scratch JavaScript engine intended to be embedded in a lightweight
custom browser. Its security posture is deliberately conservative:

- **No JIT, no `W^X` memory**: JavaScript is compiled to a 32-bit fixed-width bytecode and
  executed by an interpreter. The engine never allocates executable memory and does not
  generate native code.
- **Memory safety in the engine core**: `js_common`, `js_syntax`, `js_bytecode`, `js_vm`,
  `js_cli`, `js_test262`, and the examples are `#![forbid(unsafe_code)]`. The only
  `unsafe` code is the C ABI boundary in `crates/js_ffi/src/lib.rs`, which validates null
  pointers, lengths, and UTF-8 inputs and documents ownership/threading rules in
  `include/js_engine.h`.
- **Zero external dependencies**: the workspace uses Rust `std` only. There is no
  third-party parser, regex engine, GC, or async runtime to audit.
- **Single-threaded runtime**: a `Runtime` is owned by one thread and uses `Rc`/`RefCell`
  state. It is not `Send`/`Sync`. Only `InterruptHandle` (and the corresponding
  `js_runtime_interrupt`/`js_runtime_clear_interrupt` C calls) is designed to be touched
  from another thread, and only while the runtime is executing and not being freed.
- **Bounded execution**: embedders can set fuel with `Runtime::set_max_fuel`
  (default 10,000,000; `0` disables fuel accounting) and interrupt execution with
  `InterruptHandle` or `HostHooks::check_interrupt`. Fuel is charged on calls,
  constructs, and backward jumps (`tick_fuel`); built-in loops also poll every 1024
  iterations (`work_step`/`alloc_work_step`) and RegExp engines every 4096 steps.
  With `max_fuel == 0`, fuel is unlimited but the interrupt flag and hook are still
  polled. Fuel exhaustion and interrupts surface as uncatchable
  `VmError::Interrupted`. RegExp execution is additionally capped at
  `MAX_PIKE_STEPS = 50_000_000` (ordinary patterns) and
  `MAX_BACKTRACK_STEPS = 500_000` (backreferences/lookbehind); exceeding either cap
  throws a catchable `RangeError`.
- **Heap and depth limits**: `max_heap_objects` bounds live arena allocations;
  `max_heap_bytes` bounds `approx_heap_bytes` (fixed per-slot estimates plus buffers,
  arrays, strings, BigInt limbs, property-slot values, protos, shapes, and Map/Set entry/
  value storage and table overhead). Limits are checked at `gc_safepoint` and via
  `ensure_heap_bytes` before large allocations, with a GC retry before raising uncatchable
  `VmError::OutOfMemory`; `Map.set`/`Set.add` and `structuredClone` precheck Map/Set
  payload growth, and any single allocation above 512 MiB is rejected.
  `max_call_stack_depth` (default 1024) applies to calls, module entry, and
  generator/async resume, throwing a catchable `RangeError` on overflow. Parser,
  compiler, JSON, and `structuredClone` nesting are capped at 128, 192, 128, and 128
  respectively; nested calls are limited by parser depth to ~126, while method chains can
  be longer (~300 safe in 2 MB test threads, 1000 verified via the CLI main stack).
  Compiler hard limits are 65,536 constant-pool entries, 65,535 IC slots, and i16 jump
  offsets ±32,767 (no long-jump fallback). BigInt size caps apply
  (`MAX_BIGINT_BITS = 1_000_000`).
- **No ambient host authority**: the engine core performs no file, network, timer, or
  thread I/O. Module loading, console output, clocks, and host objects are injected by the
  embedder through `HostHooks` and `HostObject`; the host decides what capabilities
  untrusted scripts can reach.
- **GC safety surface**: `HostObject::trace` must mark every stored `JsValue`/`ObjectId`.
  Incorrect tracing can leave stale handles and trigger panics when freed arena IDs are
  accessed; this is an embedder bug, not a memory-safety unsoundness, because the core is
  safe Rust. WeakMap/WeakSet/WeakRef/FinalizationRegistry keys and targets may be host
  objects; host objects stored as weak values must still trace their children, and live
  weak values are marked through ephemeron fixpoint handling.

## Known limitations and embedding guidance

- **Untrusted content still needs a host sandbox.** The engine does not provide process
  isolation, identity/eligibility checks, CSP, or capability enforcement. Run untrusted
  content in a separate process or otherwise sandboxed host with OS-level resource limits
  in addition to VM limits.
- **Some costs are outside VM fuel.** Fuel and work checkpoints bound bytecode and many
  built-in loops, but not source parsing/compilation, module loading, host callbacks,
  allocation throughput, or host-side I/O. Checkpoints are throttled (every 1024
  iterations; RegExp every 4096 steps), so a single expensive host callback or huge
  input still needs host-side wall-clock/process limits.
- **Non-GC metadata grows monotonically.** Shapes/transitions (`ShapeTree`), compiled
  bytecode protos, inline-cache feedback, and interned atoms (`AtomTable`, including its
  lone-surrogate UTF-16 side table) are not reclaimed by GC. Realm teardown reclaims
  objects, native functions, and symbols, but not this metadata. Long-lived runtimes
  evaluating ever-changing untrusted source should be periodically recycled or
  process-isolated.
- **RegExp**: ordinary patterns use the PikeVM (`MAX_PIKE_STEPS = 50_000_000`) and
  backreferences/lookbehind use the backtracker (`MAX_BACKTRACK_STEPS = 500_000`), with
  overflow mapped to catchable `RangeError`; large patterns/inputs still consume CPU and
  memory up to those caps, so bound sizes at the host boundary. Unicode 18.0.0 property
  escapes, `v`-mode set operations/nested classes/`\q{...}`/reserved punctuators/case
  folding, `RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]`, species split,
  UTF-16 input/captures, and raw constructor `source` are implemented. Remaining edges:
  ignore-case uses Rust simple `to_lowercase` rather than full Unicode CaseFolding, and
  the generic `exec`-based `Symbol.split` fallback for non-builtin regexp-like objects
  simplifies code-unit stepping/flag handling.
- **Proxy, structuredClone, and modules**: `for...in` and object spread/rest now route
  through Proxy traps. Host objects still cannot be Proxy targets. `structuredClone`
  transfers only ArrayBuffers and rejects functions, symbols, WeakMap/WeakSet/WeakRef,
  FinalizationRegistry, Promise, Generator, Proxy, HtmlDda, and host objects with
  `TypeError`; it clones resizable ArrayBuffers, copies SharedArrayBuffers, rejects
  detached buffers/SAB transfer, and clones Map/Set/Date/RegExp/TypedArray/DataView/Error/
  cyclic graphs and Number/Boolean/String/BigInt/Symbol wrapper objects. Module namespaces
  expose live enumerable, writable:true, configurable:false data properties with
  UTF-16-sorted keys and reject `Object.freeze` and mutation per the Module Namespace
  exotic; cyclic re-export/star resolution beyond tested cases remains best-effort.
  `load_module_utf16`/`resolve_module_utf16` default to lossy delegation to legacy `&str`
  hooks unless overridden.
- **HostObject**: `freeze`/`seal`/`is_frozen`/`is_sealed` hooks are supported with
  backward-compatible defaults, and `HostObject::trace`/`HostFunction::with_trace` must
  mark every stored JS reference. Host objects cannot be Proxy targets and are rejected by
  `structuredClone`.
- **Direct eval and remaining async/Promise/function edges**: direct eval resolves caller
  lexical/parameter/upvalue/`arguments`/`with` bindings with TDZ/const/strict/closure/GC
  support, and indirect eval remains global, but non-strict direct eval `var`/function
  declarations stay eval-local instead of leaking/updating the caller var/parameter
  environment, and parser-contextual `new.target`/`super` inside eval source is
  unsupported (`SyntaxError`). Native built-ins are not individually realm-tagged, so
  cross-realm Promise constructor calls tag with the caller realm; `Promise.prototype.then`
  requires an actual engine Promise exotic rather than arbitrary thenable/object receivers.
  Arrow lexical `this`/`new.target`/`super` capture and derived-constructor `this` TDZ
  before `super()` are implemented; class fields/static blocks accept `new.target`.
- **Date/String/Intl edges**: engine local time is fixed to UTC, so
  `Date.prototype.getTimezoneOffset()` returns 0 for valid dates, local `set*`/`setYear`
  compute in UTC, and `toLocaleDateString`/`toLocaleTimeString` alias `toDateString`/
  `toTimeString` without timezone/Intl support. `String.prototype.normalize` validates
  NFC/NFD/NFKC/NFKD but is identity (no Unicode normalization tables);
  `localeCompare` ignores locale/options and compares UTF-16 code units;
  `toLocaleLowerCase`/`toLocaleUpperCase` ignore locale and alias normal case conversion.
- **SharedArrayBuffer, weak collections, and FinalizationRegistry**: `SharedArrayBuffer`
  supports fixed/growable buffers, views, `slice`/`grow`, and structuredClone copies in a
  single `Runtime`, but there is no `Atomics` or cross-thread shared memory. WeakMap/WeakSet
  lack proposal upsert methods (`getOrInsert`/`getOrInsertComputed`) and have metadata/
  newTarget/array-accessor conformance gaps. `FinalizationRegistry` cleanup is a GC-driven
  microtask approximation queued during weak pruning; timing is not guaranteed and held
  values remain retained until cleanup executes. After detach, DataView
  `byteLength`/`byteOffset` getters return 0 by existing contract while view methods throw
  `TypeError`.
- **Strings and identifiers**: Unicode identifier validation uses the complete Unicode
  18.0.0 `ID_Start`/`ID_Continue` tables in `unicode_id.rs`. Lone UTF-16 surrogates are
  preserved through string/template literals, all String methods, VM paths, JSON
  parse/stringify, `Array.prototype.join`, RegExp input/captures/`source`, computed
  property keys, and UTF-16 module hooks; `isWellFormed`/`toWellFormed` handle lone
  surrogates explicitly. `Runtime::format_value`/`read_string_value` are display-lossy by
  design (use `js_string_utf16`/`Runtime::read_string_units` for exact units), and default
  `Array.prototype.sort` string comparison goes through that display view.
  `String.prototype.normalize` is identity without normalization tables; `localeCompare`
  and `toLocale*` ignore locale/options.
- **Array attribute/hole model**: arrays use a compact element vector plus a single
  `frozen` flag rather than independent per-index attributes; defining one index as
  non-writable/non-configurable can freeze the whole array, and `new Array(n).fill(undefined)`
  leaves holes instead of present properties.
- **Heap accounting is approximate**: `max_heap_bytes` includes Map/Set payload/table
  overhead but remains an estimate from fixed constants and listed allocations; use
  `max_heap_objects`, process isolation, or OS-level memory limits for hard guarantees.
- **Microtask and host responsibilities.** Embedders must drain microtasks per realm
  after evaluation (`Runtime::drain_microtasks(realm)`) and drive incremental GC. Queued
  jobs are tagged with their originating `RealmId`; destroying a realm drops its pending
  jobs and calls `HostHooks::cancel_task` for its scheduled host tasks. `HostObject`
  callbacks run in-process and must not panic or hold `RefCell` borrows across JS calls;
  `HostObject::trace` must mark every stored value.
- **C ABI callers** must follow the ownership and threading rules in
  `include/js_engine.h`. Do not free a runtime while another thread may call interrupt
  functions on its handle, and do not use borrowed error strings after the next call or
  free.
- **Not a formally verified ECMAScript implementation.** The engine targets practical
  ES6+ compatibility and a curated Test262 suite (214 `.js` files, 9 `_FIXTURE.js`
  fixtures, 205 collected cases, gate `passed >= 205` at this revision); treat conformance
  gaps as correctness issues, not as sandbox guarantees. Official `tc39/test262` runs are
  informational only (`.github/workflows/test262-external.yml`, non-blocking); the
  runner's harness support is incomplete (limited `$262`, no dual strict/sloppy execution,
  simplified frontmatter, no per-test wall-clock timeout, and known harness-file
  incompatibilities), so passing external subsets do not imply full conformance. Recent
  local probe on pinned commit `3bdf15a6e251c469fea90cc613486b84272785a7`: targeted
  subsets before `with` were 2441/2448 (99.71%); after `with`, `with` 181/181, `addition`
  48/48, `let` 145/145, `Promise/{all,allSettled,any,race}` each 100%, `for-await-of`
  1234/1234, and `async-generator` **631/631 (100%)** including all 11 eval-filtered
  cases. Additional probes:
  `arrow-function` 341/348 (97.99%; remaining syntax/eval/restricted-property),
  `WeakMap` 107/141 (75.89%; remaining upsert/metadata/newTarget/array accessor),
  `WeakSet` 77/85 (90.59%), `WeakRef` 23/29 (79.31%), `this` 6/6. Remaining gaps are
  tracked in `docs/architecture.md` §9 and the Unreleased known limitations in
  `CHANGELOG.md`.

## Supported versions

Security fixes are applied to the `main` branch. As this is a pre-1.0 project, there is no
separate long-term-support branch; pin to a commit or tag and update deliberately.

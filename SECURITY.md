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
  arrays, strings, BigInt limbs, property-slot values, protos, and shapes; Map/Set
  payloads are not separately counted). Limits are checked at `gc_safepoint` and via
  `ensure_heap_bytes` before large allocations, with a GC retry before raising
  uncatchable `VmError::OutOfMemory`; any single allocation above 512 MiB is rejected.
  `max_call_stack_depth` (default 1024) applies to calls, module entry, and
  generator/async resume, throwing a catchable `RangeError` on overflow. Parser,
  compiler, JSON, and `structuredClone` nesting are capped at 128, 70, 128, and 128
  respectively; BigInt size caps apply (`MAX_BIGINT_BITS = 1_000_000`).
- **No ambient host authority**: the engine core performs no file, network, timer, or
  thread I/O. Module loading, console output, clocks, and host objects are injected by the
  embedder through `HostHooks` and `HostObject`; the host decides what capabilities
  untrusted scripts can reach.
- **GC safety surface**: `HostObject::trace` must mark every stored `JsValue`/`ObjectId`.
  Incorrect tracing can leave stale handles and trigger panics when freed arena IDs are
  accessed; this is an embedder bug, not a memory-safety unsoundness, because the core is
  safe Rust.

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
  bytecode protos, inline-cache feedback, and interned atoms (`AtomTable`) are not
  reclaimed by GC. Realm teardown reclaims objects, native functions, and symbols, but not
  this metadata. Long-lived runtimes evaluating ever-changing untrusted source should be
  periodically recycled or process-isolated.
- **RegExp**: ordinary patterns use the PikeVM (`MAX_PIKE_STEPS = 50_000_000`) and
  backreferences/lookbehind use the backtracker (`MAX_BACKTRACK_STEPS = 500_000`), with
  overflow mapped to catchable `RangeError`; large patterns/inputs still consume CPU and
  memory up to those caps, so bound sizes at the host boundary. `\p{...}` supports only a
  limited subset (General_Category `L`/`Lu`/`Ll`/`N`/`Nd`/`Z`, `ASCII`, `White_Space`,
  `Script=Latin/Greek/Cyrillic`), `v` rejects set operations, nested classes, and
  `\q{...}`, and `RegExp.prototype[Symbol.match/replace/search/split]` is not implemented
  (String methods handle built-in RegExp directly).
- **Proxy, structuredClone, and modules**: `for...in` and object spread do not consult
  Proxy traps; host objects cannot be Proxy targets. `structuredClone` transfers only
  ArrayBuffers and rejects functions, symbols, WeakMap/WeakSet/WeakRef, Promise,
  Generator, Proxy, HtmlDda, and host objects with `TypeError`. Module namespaces expose
  live non-writable/non-configurable data properties in definition order (not the
  specification's sorted order) and do not reproduce `writable: true`; cyclic
  re-export/star resolution during instantiation is best-effort.
- **HostObject**: there are no dedicated `Object.freeze`/`Object.seal` hooks (only
  `is_extensible`/`prevent_extensions`), and `HostObject::trace`/`HostFunction::with_trace`
  must mark every stored JS reference.
- **Async generators and `for await`**: async generator request queues are FIFO,
  promise-backed, and GC-traced. Limitations: sync/async `yield*` does not forward
  received `next`/`throw`/`return` arguments to the delegated iterator; iterator close
  (`return()`) on abrupt `break`/`continue`/`throw`/`return` is not implemented for
  sync or async `for-of`; `return(v)` on a suspended-yield async generator completes
  immediately without running pending `finally` blocks; open upvalues across `await` are
  closed at suspension so closure-mutated outer locals are not synced back on resume;
  the sync `for await` fallback returns the sync iterator directly rather than a full
  `AsyncFromSyncIterator` object/prototype with `throw`/`return` forwarding; async
  generator start may run synchronously inside `next()` up to the first await/yield
  (microtask timing approximation).
- **Strings and identifiers**: lone UTF-16 surrogate escapes are preserved in string and
  template literals and the core string APIs (`length`/`charCodeAt`/`codePointAt`/`charAt`/
  `slice`/`substring`/`substr`/`at`/`concat`, `String` constructor/`fromCharCode`/
  `fromCodePoint`, `+`, ToString, templates/tagged templates, `JSON.parse`/`stringify`,
  computed property keys), but `Runtime::format_value`/`read_string_value` and some String
  methods (`split`/`replace`/`indexOf`/`includes`/`startsWith`/`endsWith`, trim/case/pad/
  repeat, string iterator, `String.raw`) may replace lone surrogates with U+FFFD, and
  module specifiers with lone surrogates use a lossy atom view. Unicode identifier escape
  validation is approximate (`char::is_alphabetic`/`is_alphanumeric` plus combining ranges
  and ZWNJ/ZWJ; no full Unicode tables).
- **Function `prototype` metadata**: arrow functions have no own `prototype`, but class and
  object methods and async non-generator functions still report an own `prototype` through
  `in`/`hasOwnProperty`/`getOwnPropertyDescriptor`/get/set/delete because `FunctionProto`
  lacks method metadata.
- **Heap accounting is approximate**: `max_heap_bytes` omits Map/Set payloads and other
  inline storage not listed above; use `max_heap_objects`, process isolation, or OS-level
  memory limits for hard guarantees.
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
  ES6+ compatibility and a curated Test262 suite (106 collected cases from 114 `.js` files
  at this revision); treat conformance gaps as correctness issues, not as sandbox
  guarantees. Official `tc39/test262` runs are informational only
  (`.github/workflows/test262-external.yml`, non-blocking); the runner's harness support
  is incomplete (limited `$262`, no dual strict/sloppy execution, simplified frontmatter,
  no per-test wall-clock timeout, and known harness-file incompatibilities), so passing
  external subsets do not imply full conformance. Recent local external subsets remain
  partial (for example `async-generator` 478/631 and `TypedArray` 392/1453); remaining
  gaps are tracked in `docs/architecture.md` §9.

## Supported versions

Security fixes are applied to the `main` branch. As this is a pre-1.0 project, there is no
separate long-term-support branch; pin to a commit or tag and update deliberately.

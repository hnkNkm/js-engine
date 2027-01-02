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
- **Bounded execution**: embedders can set a fuel limit with `Runtime::set_max_fuel`
  (default 10,000,000; `0` disables fuel) and interrupt execution with
  `InterruptHandle`. Fuel is charged on function calls and backward jumps and surfaces as
  the uncatchable `VmError::Interrupted`. Heap object/byte limits and maximum call stack
  depth are also configurable; heap limits surface as uncatchable
  `VmError::OutOfMemory`, and call-depth overflow throws a `RangeError`.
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
- **Some costs are outside VM fuel.** Fuel bounds bytecode execution, not source size,
  compilation, host callbacks, module loading, or host-side I/O. Limit input/source sizes,
  module graphs, and host hook costs; combine fuel/interrupts with wall-clock limits and
  process isolation where needed.
- **Non-GC metadata grows monotonically.** Shapes/transitions (`ShapeTree`), compiled
  bytecode protos, inline-cache feedback, and interned atoms (`AtomTable`) are not
  reclaimed by GC. Realm teardown reclaims objects, native functions, and symbols, but not
  this metadata. Long-lived runtimes evaluating ever-changing untrusted source should be
  periodically recycled or process-isolated.
- **RegExp**: the PikeVM avoids backtracking ReDoS blowups in pattern matching, but large
  patterns or inputs still consume CPU and memory proportional to pattern × input size.
  Bound pattern/input sizes at the host boundary.
- **Microtask and host responsibilities.** Embedders must drain microtasks after
  evaluation and drive incremental GC. Jobs already queued in the shared microtask queue
  are not tagged with a realm and are not removed by `destroy_realm`; drain before
  destroying a realm. `HostObject` callbacks run in-process and must not panic or hold
  `RefCell` borrows across JS calls.
- **C ABI callers** must follow the ownership and threading rules in
  `include/js_engine.h`. Do not free a runtime while another thread may call interrupt
  functions on its handle, and do not use borrowed error strings after the next call or
  free.
- **Not a formally verified ECMAScript implementation.** The engine targets practical
  ES6+ compatibility and a curated Test262 suite; treat conformance gaps as correctness
  issues, not as sandbox guarantees.

## Supported versions

Security fixes are applied to the `main` branch. As this is a pre-1.0 project, there is no
separate long-term-support branch; pin to a commit or tag and update deliberately.

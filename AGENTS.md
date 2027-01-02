# Repository Guidelines

## Project Overview

`js-engine` is a scratch-built, zero-external-dependency JavaScript engine in Rust, intended for embedding in a lightweight custom browser. It is a 7-crate Cargo workspace (`edition = "2021"`, `version = "0.1.0"`, `resolver = "2"`).

Core constraints:
- **Zero external crates**: all crates depend only on other workspace crates (`Cargo.lock` contains no third-party packages). Use Rust `std` only.
- **`#![forbid(unsafe_code)]`** in `js_common`, `js_syntax`, `js_bytecode`, `js_vm`, `js_cli`, `js_test262`, and `crates/js_vm/examples/browser_dom.rs`. `unsafe` is allowed only in `crates/js_ffi/src/lib.rs` (C ABI boundary).
- **Embedder-oriented**: engine core performs no OS I/O/timers; `HostHooks` / `HostObject` inject host behavior. `Runtime` (per thread) and `Realm` (per tab/iframe) are separated.
- **Single-threaded runtime**: `Rc`/`RefCell` state; no Rust async runtime; JS async uses an explicit microtask queue driven by the embedder.

Capabilities: ES6+ syntax (classes, private fields/methods, destructuring, templates, optional chaining, leading-dot/trailing-dot decimals, Unicode 18.0.0 `ID_Start`/`ID_Continue` identifiers and escapes, `for..in` destructuring, sloppy-mode `with` with `Symbol.unscopables`, etc.), strict mode (`"use strict"` directive prologues, module/class strictness, strict/redeclaration parser early errors and scope validation, strict `this`/assignment/`delete` runtime semantics), ES modules (including reserved-word, escaped-keyword, and string export/import names, sorted namespace keys with spec `writable: true` descriptors, UTF-16 module loader/resolver hooks), generators, async/await + Promises (thenable resolution, `finally`, combinators, NewPromiseCapability, subclass/species, open upvalues across await/yield, async generator semantics), BigInt, lone UTF-16 surrogates preserved across String methods, VM paths, JSON stringify/parse, Array.join, RegExp input/captures/source, and UTF-16 module hooks, Number/Boolean/Symbol wrapper objects (`Object(primitive)`, construct/call distinction, prototype methods, hidden slots, JSON/structuredClone/GC, implicit Symbol ToString TypeError), numeric string coercion, function prototype/constructability metadata, `in`/`Reflect.has` on functions and constructor-receiver static setters, RegExp (PikeVM with step caps plus step-limited backtracking; full Unicode 18.0.0 property escapes, `v` set operations/nested classes/`\q{...}`/reserved punctuators/case folding, `RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]`, species split, UTF-16 input/captures and raw constructor `source`), Map/Set/WeakMap/WeakSet/WeakRef with Map/Set heap accounting, Proxy/Reflect (trap invariants, revocation, for-in/object-spread traps), HostObject freeze/seal hooks, ArrayBuffer/TypedArray/DataView, structuredClone (ArrayBuffer-only transfer/detach, wrapper objects; rejects functions/symbols/WeakMap/WeakSet/WeakRef/Promise/Generator/Proxy/HtmlDda/host objects), explicit resource limits (fuel/work checkpoints, approximate heap bytes including Map/Set payloads, single-allocation cap, depth caps), and a broad built-in library. `README.md` (Japanese) has the feature matrix and known limitations; `docs/architecture.md` (Japanese) is the design spec and milestone/wave history.

Async generators and `for await...of`: `async function*` declarations/expressions and object/class async generator methods return async generator objects with promise-returning `next`/`return`/`throw`, a FIFO queue for concurrent requests, `Symbol.asyncIterator` returning self, and the `[object AsyncGenerator]` tag. They support `await` and `yield` (yield awaits the operand/thenable; a rejected operand injects a throw), sync/async `yield*` with received `next`/`throw`/`return` argument forwarding, loop-body IteratorClose on abrupt exits with `finally` ordering, suspended-yield `return(v)` running pending `finally` (and awaits), synchronous parameter evaluation/TDZ/`length`, `AsyncFromSyncIterator` wrapper objects/prototypes with `next`/`throw`/`return` forwarding and close-on-rejection, `for-let` per-iteration freshness, and preservation/restoration of open upvalues across `await`/yield. `for await (... of ...)` works in async functions/generators and module top-level await, prefers `Symbol.asyncIterator` and falls back through `AsyncFromSyncIterator`, awaits the next-result object/value with spec tick ordering, and rejects `for await` in sync contexts, `for await...in`, and classic `for await (;;)`. `Promise` supports NewPromiseCapability, `Symbol.species`, subclass/custom capability constructors, and capability-based reactions across `then`/`catch`/`finally` and all static combinators. New opcodes include `GetAsyncIterator`, `CallIteratorNext`, and `RequireObject`; `RealmData` owns `async_iterator_proto`/`async_generator_proto`; GC traces async generator request queues, `current_request`, and async-frame `generator_id`/`raw_args`.
Remaining async/iteration limitations (see CHANGELOG/SECURITY): direct eval evaluates in the realm global script environment with inherited strictness rather than the caller's lexical/parameter environment (the remaining 3 official `async-generator` failures); `Runtime::format_value`/`read_string_value` are display-lossy by design (use `js_string_utf16`/`read_string_units` for exact units), and default `Array.prototype.sort` string comparison goes through that display view. Promise/native built-ins are not individually realm-tagged (cross-realm Promise constructor calls tag with caller realm), `Promise.prototype.then` requires an actual engine Promise exotic, and arrow lexical `this` reads the active caller frame's `this_val` rather than capturing the defining frame. Array elements use a compact vector plus a single `frozen` flag (per-index attribute writes can freeze the whole array, and `new Array(n).fill(undefined)` leaves holes). RegExp ignore-case uses Rust simple `to_lowercase` rather than full Unicode CaseFolding, and the generic non-builtin `Symbol.split` fallback is approximate. Host objects cannot be Proxy targets; official Test262 remains informational/non-blocking.

## Architecture & Data Flow

### Crate dependency graph
```text
js_common
  └── js_syntax
        └── js_bytecode
              └── js_vm
                    ├── js_cli
                    ├── js_ffi
                    └── js_test262
```

### Compilation / execution pipeline
```text
UTF-8 source
  → Lexer::tokenize()                      crates/js_syntax/src/lexer.rs
  → parse_program() / parse_module()       crates/js_syntax/src/parser.rs
  → Program + AstArena                     crates/js_syntax/src/ast.rs
  → compile_program() / compile_module()   crates/js_bytecode/src/compiler.rs
  → BytecodeChunk                          crates/js_bytecode/src/chunk.rs
  → Runtime::execute_chunk() / run_loop()  crates/js_vm/src/vm.rs
```
- `Runtime::compile` / `compile_module` parse into a temporary `AstArena`, compile to `BytecodeChunk`, then `AstArena::clear()` (AST is intentionally short-lived).
- Main `Runtime` entry points: `compile`, `compile_module`, `eval_script`, `eval_module`, `execute_chunk`, `call_value`, `drain_microtasks`, `has_pending_microtasks_for`, `schedule_task`, `cancel_task`, `gc_step`, `collect_garbage`, `create_realm`, `destroy_realm`, `is_realm_alive`.

### Runtime / Realm and global state
- `Runtime` (`crates/js_vm/src/vm.rs`) owns `atoms: AtomTable`, `heap: Heap`, `realms: Vec<RealmData>`, `hooks: Box<dyn HostHooks>`, `microtasks: MicrotaskQueue`, `scheduled_tasks: HashMap<(u32, u64), JsValue>` (GC-traced host task callbacks), `interrupt: InterruptHandle`, register/frame stacks, roots, module stack, and GC phase.
- `RealmData` (`crates/js_vm/src/embedder.rs`) owns per-realm prototypes, `global_object`, `global_lexicals: HashMap<AtomId, GlobalLexicalBinding>`, `module_cache`, `module_records: HashMap<ObjectId, ModuleRecord>` (export tables, star/re-export specifiers, `imports_by_spec`, resolved cells, evaluation promise), `cell_exports` (binding cell to namespace data-property reverse map), `promise_rejection_tracker`, and `destroyed`. `Runtime::destroy_realm(realm)` rejects realm 0 / unknown / already-destroyed realms, clears `global_lexicals`, `module_cache`, `module_records`, `cell_exports`, and the rejection tracker, and removes the realm from GC roots so its objects, native functions, and symbols can be swept. `create_realm()` reuses destroyed slots (keeping `RealmId` indices stable and `realms.len()` bounded); `is_realm_alive(realm)` reports liveness, destroyed-realm `eval_script`/`eval_module`/`drain_microtasks` return `RuntimeError`, and `get_global` returns `undefined`.
- `Runtime::destroy_realm(realm)` also removes queued microtasks and calls `HostHooks::cancel_task` for the destroyed realm's scheduled tasks; queued jobs are tagged with their originating `RealmId` and `drain_microtasks(realm)` only executes that realm's FIFO queue.
- **Important**: the realm's `global_object` is the single source of truth for global object bindings (`globalThis`, built-ins, `var`/function declarations, host globals set via `set_global`/`set_global_str`, and global property assignments). Script top-level `let`/`const`/`class` bindings live in `global_lexicals`, shadow the global object from identifier lookup, are not exposed as `globalThis` properties, and support TDZ (`JsValue::TDZ`) plus const assignment checks. Missing identifier reads throw `ReferenceError`; `typeof` compiles to `GetGlobalOrUndef` so undeclared names yield `"undefined"` without throwing.

### Value, heap, and object model
- `JsValue(u64)` (`crates/js_vm/src/value.rs`) is a NaN-boxed value: canonical NaN, inline ASCII SSO strings (1–6 bytes), and tagged 16-bit sub-tag + 32-bit arena ID. Tags include Undefined/Null/Boolean/TDZ/EmptyString/Int32/AtomString/HeapString/Object/Array/Function/NativeFn/HostObject/Symbol/Accessor/BigInt.
- Strings are 3-tier: inline SSO, interned `AtomString` (`AtomTable`), and heap `JsHeapString` (`EncodedJsString::Latin1` if all code points ≤ U+00FF, else `Utf16`); lengths are UTF-16 code units.
- `Heap` (`crates/js_vm/src/heap.rs`) uses typed generational arenas (`TypedArena<T>`) for objects, property slots, accessors, exotics, async frames, buffers, arrays, functions, upvalues, strings, bigints, host objects, and symbols; native function entries live in `NativeFnTable` (index-addressable `Vec` with liveness/color metadata and a free list). Both native function entries and symbols are GC-managed. Non-GC metadata (`shapes`, `protos`, `feedback`) and `Runtime::atoms` (`AtomTable`) still grow monotonically.
- `ObjectRecord` is exactly 12 bytes (compile-time `assert!`): `shape`, `slots`, `exotic`. Cold metadata (`prototype`, `extensible`, property flags/names) lives on shared `Shape` (`crates/js_vm/src/shape.rs`), with persistent transitions and a 4-way polymorphic inline cache (`FeedbackSlot`). `ExoticData` holds Error/Date/Promise/Generator/RegExp/Map/Set/WeakMap/WeakSet/WeakRef/Proxy/ArrayBuffer/TypedArray/DataView payloads.
- Arrays (`JsArray`), JS functions (`JsFunction`), native functions (`NativeFnId`), and host objects (`HostObjectId`) are separate `JsValue` tags, not `ObjectId`s. Arrays/functions lazily allocate a backing `ObjectId` for named properties.
- `NativeFn` is `fn(&mut Runtime, RealmId, JsValue, &[JsValue]) -> Result<JsValue, VmError>`. Stateful native callbacks use `NativeKind` variants in `Heap::native_fns`; entries are created with `register_native_fn`/`register_native_ctor`/`register_native_kind`/`register_native_kind_with_ctor`. When a `NativeFn` entry is marked, `trace_one_node` traces its `backing_object` and `NativeKind` children (`PromiseSettler` promise/guard, Promise combinator step arrays/objects/reject function, `PromiseFinally` callback/target, `PromiseFinallyPass` target/value, `Bound` target/this/args); `call_native` roots the active native function so its state survives GC triggered inside the call. Stale/freed native fn IDs return `TypeError` on call and `undefined`/inert placeholders on property lookup.

### Bytecode and VM
- 32-bit fixed-width `Instruction` with `ABC`, `ABx`, `AsBx` encodings (`crates/js_bytecode/src/isa.rs`). `FunctionProto`/`BytecodeChunk` in `crates/js_bytecode/src/chunk.rs`. `FunctionProto::is_strict` records directive/module/class strictness, and the VM enforces strict `this` binding, undeclared-assignment, read-only assignment, and `delete` semantics from the active frame's prototype.
- **Two-word instructions**: `GetProp`, `SetProp`, `NewRegExp` read a following `Instruction::prop_extra(const_idx, ic_slot)` word and advance `pc` by 2. Compiler emission, VM dispatch, and disassembler must stay in sync.
- `FunctionProto::nested_protos` are chunk-relative IDs; `Runtime::execute_chunk` patches them by the chunk's base proto ID.
- Exception handling uses `ExceptionHandler` tables + `try_vm!` in `run_loop`; `VmError::{Interrupted, OutOfMemory}` are uncatchable.
- Fuel/work limits: `DEFAULT_MAX_FUEL = 10_000_000`; `tick_fuel` is charged on function calls/constructs and backward jumps, while `tick_work` runs directly or through `work_step`/`alloc_work_step` (every `WORK_TICK_INTERVAL = 1024` iterations in built-in loops; allocation steps also run `gc_safepoint`). RegExp engines poll every 4096 steps (`MAX_PIKE_STEPS = 50_000_000`, `MAX_BACKTRACK_STEPS = 500_000`, exceeding either is a catchable `RangeError`). With `max_fuel == 0` fuel is unlimited, but the `InterruptHandle` flag and `HostHooks::check_interrupt` are still polled (`check_interrupt` is throttled every 1024 `tick_fuel` calls and called directly by `tick_work`). Fuel resets at top-level `execute_chunk`/`execute_module_chunk` when the frame stack is empty and once per top-level `drain_microtasks` drain. Exhaustion/interruption surfaces as the uncatchable `VmError::Interrupted`.
- Depth/allocation limits: `DEFAULT_MAX_CALL_STACK_DEPTH = 1024` and `max_call_stack_depth` is enforced on calls, `execute_chunk`, module entry, and generator/async resume (`RangeError` when exceeded). Parser depth is 128, compiler depth 70, JSON parse/stringify depth 128, and `structuredClone` depth 128. `MAX_BIGINT_BITS = 1_000_000` with additional string/parse/pow caps in `bigint.rs`. `MAX_SINGLE_ALLOC_BYTES = 512 * 1024 * 1024` caps single allocations (arrays, strings, buffers, JSON, clone, typed arrays, promise combinators); `ensure_heap_bytes(extra)` retries after a collection before returning uncatchable `OutOfMemory`. `gc_safepoint` enforces `max_heap_objects` (live allocation count across arenas) and `max_heap_bytes` (approximate estimate from fixed per-slot constants plus buffers, arrays, strings, BigInt limbs, property-slot values, protos, shapes, and Map/Set payload/table overhead; Map.set/Set.add and structuredClone precheck payload growth).
- Script vs module compilation: script compilation emits `DeclareGlobalLexical` (TDZ prelude) / `InitGlobalLexical` for top-level lexical bindings and `DeclareGlobalVar` / `SetGlobal` for global object properties. Module top-level declarations (including `var`, function, class, default and imported bindings) are cell-backed locals: `NewCell` creates a hidden `CELL_VALUE` property object, `GetCell` performs TDZ checks, `SetCell`/`InitCell` write it and mirror its value into namespace data properties, and nested closures capture the cell object as an upvalue. The module prologue registers local exports (`ExportBinding`), named re-exports (`RegisterReExport`) and `export *` sources (`RegisterStarExport`), partially finalizes local namespace properties before imports (`FinalizeModule` with partial flag), links imports (`ImportModule` + `ImportBinding`), waits on pending async dependencies, then fully finalizes the namespace. Module namespaces are non-extensible, have a null prototype and `Symbol.toStringTag = "Module"`, expose UTF-16-sorted own keys with enumerable, writable:true, configurable:false data properties mirrored live from cells, reject `Object.freeze`/assignment/defineProperty mutations per the Module Namespace exotic, and exclude `default`/ambiguous bindings from `export *`. Module entry protos are async-capable: top-level `await` suspends on the existing `SuspendedAsyncFrame`/`MicrotaskQueue` machinery and resolves the module evaluation promise with the namespace (which importers await and dynamic `import()` chains). `eval_module` inserts the namespace into `module_cache`/`module_records` before execution for cycles; circular importers do not await modules currently on the module stack. Static/dynamic imports and `import.meta.resolve` thread exact UTF-16 specifier units through `HostHooks::load_module_utf16`/`resolve_module_utf16` (defaults delegate lossily to legacy `&str` hooks).

### GC and async
- Incremental tri-color mark-and-sweep: `Idle → Marking(Tracer) → Sweeping(SweepState) → Idle` via `Runtime::gc_step(work_budget)`; both marking and sweeping consume the work budget (marking pops gray nodes; sweeping advances per-arena slot cursors). `gc_safepoint` triggers on `stress_gc` or allocation threshold and enforces both `max_heap_objects` and `max_heap_bytes` (see the depth/allocation limits bullet above); roots include frames, upvalues, manual `Runtime::roots`, module stack/cache, non-destroyed realm prototypes/global object/global lexical bindings/rejection tracker, microtasks, async/generator frames, `HostObject::trace`, well-known symbols, `Symbol.for` registry entries, and symbol keys in live object shapes. `NativeFn` and `Symbol` are traced via `GcNode`/`TraceSink`; unreachable native entries and ordinary symbols are swept.
- `Heap::write_barrier` buffers mutations during incremental marking (including native fn/symbol values and symbol property keys). Promise state/reaction mutations and microtask enqueues apply barriers. Ephemeron handling marks `WeakMap` values when keys are live; sweep prunes dead weak keys and clears `WeakRef`. Allocations made between incremental sweep steps are marked live according to per-arena sweep progress and are never collected in the in-flight cycle.
- Scheduled host task callbacks (`Runtime::schedule_task`) are stored in `Runtime::scheduled_tasks` and traced as GC roots until `cancel_task` succeeds or the realm is destroyed; host hooks themselves must still trace any callbacks they persist outside the runtime.
- **No Rust async**: JS async is explicit per-realm `MicrotaskQueue` jobs (`QueuedMicrotask { realm, job }` with `Call`, `PromiseReaction`, `PromiseThenable`, `ResumeAsync`) + `SuspendedAsyncFrame` / `GeneratorState`. Promise jobs use `PromiseRecord.realm`, async resumes use the suspended frame's realm, and `queueMicrotask` uses the caller realm. Embedders and tests call `Runtime::drain_microtasks(realm)` to run only that realm's FIFO queue; `has_pending_microtasks()` reports any pending job and `has_pending_microtasks_for(realm)` scopes the check. Destroyed realms' jobs are dropped rather than executed in another realm.
- `HostHooks` (`console_log`, `now_millis`, `load_module`, `resolve_module`, `load_module_utf16`, `resolve_module_utf16`, `check_interrupt`, `as_any_mut`, `on_unhandled_rejection`, `schedule_task`, `cancel_task`) is injected via `Runtime::new(Box<dyn HostHooks>)`; all new hooks have defaults. `load_module_utf16`/`resolve_module_utf16` default to lossy delegation to legacy `&str` hooks while allowing exact lone-surrogate specifiers. `on_unhandled_rejection` fires alongside the optional JS rejection tracker, and `schedule_task`/`cancel_task` back `Runtime::schedule_task`/`cancel_task` plus host-driven `setTimeout`/`clearTimeout` globals (the delay argument is advisory; no internal event loop exists). Built-in implementations: `StdoutHostHooks` (default), `BufferHostHooks` (deterministic tests), `CliHostHooks`, `Test262Hooks`.
- `HostObject` (`crates/js_vm/src/embedder.rs`) supports legacy `get_prop`/`set_prop` plus key-aware `get_prop_key`/`set_prop_key` (symbols), `own_keys`, `get_own_property_descriptor`/`define_own_property` with public `HostPropertyDescriptor` (data/accessor, flags; `HostPropertyDescriptor::data`/`accessor` default enumerable/configurable true), `delete_own_property`, `has_property`, `is_extensible`/`prevent_extensions`, `freeze`/`seal`/`is_frozen`/`is_sealed`, and callable/constructable behavior (`is_callable`, `call`, `is_constructor`, `construct`). Host objects are held as `Rc<RefCell<dyn HostObject>>`; use `alloc_host_object`, `alloc_shared_host_object`, `with_host_object`, `with_host_object_mut`. `HostFunction` (also re-exported from `js_vm`) is a convenience callable `HostObject` wrapping a `FnMut` callback plus optional trace/constructor hooks for stateful callbacks; host-side `trace(&self, &mut dyn TraceSink)` must still mark every stored JS reference. Callable host objects get `typeof === "function"`, `Function.prototype` inheritance (unless `prototype()` overrides it), `call`/`apply`/`bind`, construction when `is_constructor`, and `instanceof` support.
- Host API limits: `HostObject` supports `freeze`/`seal`/`is_frozen`/`is_sealed` hooks (defaults derived from `own_keys`/descriptors/`prevent_extensions`), host objects cannot be `Proxy` targets (`alloc_proxy` accepts only objects, arrays, and functions), and `structuredClone` rejects host objects. GC tracing uses `HostObject::trace`/`HostFunction::with_trace` with `TraceSink`.

### C ABI (`js_ffi`)
`include/js_engine.h` is the public C header (opaque `js_runtime_t`/`JsRuntimeHandle`, version/ABI macros, `JS_ERR_*` status codes, ownership/threading docs). `crates/js_ffi/src/lib.rs` implements the `extern "C"` surface (17 exported functions): `js_engine_abi_version`, `js_runtime_new`, `js_runtime_free`, `js_runtime_last_error`, `js_runtime_clear_error`, `js_runtime_eval_int32`, `js_runtime_eval_to_utf8`, `js_runtime_eval_module_utf8`, `js_runtime_drain_microtasks`, `js_runtime_has_pending_microtasks`, `js_runtime_gc_step`, `js_runtime_set_max_heap_objects`, `js_runtime_set_max_heap_bytes`, `js_runtime_set_max_call_stack_depth`, `js_runtime_set_max_fuel`, `js_runtime_interrupt`, `js_runtime_clear_interrupt`. All entry points validate null pointers, store formatted errors via `Runtime::format_error`, and contain panics with `catch_unwind` (returning `JS_ERR_PANIC = -5`). `js_ffi` builds `rlib`/`staticlib`/`cdylib`. Module evaluation uses inline source override with the default `StdoutHostHooks` (no loader); `js_runtime_eval_module_utf8` drains microtasks after evaluation before formatting the namespace (top-level await progresses as far as that drain allows; remaining jobs can be drained with `js_runtime_drain_microtasks`). `crates/js_ffi/tests/c_smoke.c` is syntax-checked in CI with `cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c`. Pointer validation and `unsafe` are confined here.

## Key Directories

| Path | Purpose |
|---|---|
| `crates/js_common/src/` | `Span`/`SourceFile`, `AtomTable` + `AtomId`/`WellKnownAtoms` (`atom.rs`), Latin-1/UTF-16 string encoding (`string_util.rs`). |
| `crates/js_syntax/src/` | `token.rs`, `lexer.rs` (ASI, templates, regex/division state, private-name mangling), `ast.rs` (flat `AstArena`), `parser.rs` (recursive descent, ES6+/ESM, strict/redeclaration early errors), `unicode_id.rs` (generated Unicode 18.0.0 `ID_Start`/`ID_Continue` tables). |
| `crates/js_bytecode/src/` | `isa.rs` (opcodes, 32-bit instruction), `chunk.rs` (constants/protos/exception handlers), `compiler.rs` (scope/TDZ/upvalue/class/module compiler), `disasm.rs`. |
| `crates/js_vm/src/` | Core VM: `vm.rs` (`Runtime`, dispatch loop, exceptions, GC, async/generators, property access), `heap.rs`, `shape.rs`, `arena.rs`, `value.rs`, `gc.rs`, `embedder.rs`, `string.rs`, `bigint.rs`, `regexp.rs`, `unicode_props.rs` (generated Unicode 18.0.0 property-escape tables), `lib.rs`. |
| `crates/js_vm/src/builtins/` | One file per built-in family (`object.rs`, `array.rs`, `string.rs`, `number_math.rs`, `promise.rs`, `collections.rs`, `typed_array.rs`, `proxy_reflect.rs`, `weak.rs`, `clone.rs`, etc.); `mod.rs` defines `install_default_builtins` and `define_method` helpers. |
| `crates/js_vm/tests/` | Integration tests: `integration.rs` + `stage1.rs` … `stage33_wrappers.rs` (50 files, 287 integration tests + 1 inline test in `vm.rs` = 288 `js_vm` tests; `stage12_global_environment.rs` covers globalThis unification, ReferenceError/typeof, script lexical TDZ/const, redeclaration, GC roots, and module isolation; `stage13_strict_mode.rs` covers strict directives, early errors, strict `this`/assignment/`delete`, class/module strictness, eval strictness, and parser context validation; `stage14_builtins.rs` covers extended Math, generic array-like Array methods, TypedArray methods, Error `cause`, valueOf, and Date UTC helpers; `stage14_gc_retention.rs` covers native fn/symbol soak reclamation, realm teardown/reuse, incremental-sweep allocation safety, and promise reaction barriers; `stage15_regexp_advanced.rs` covers lookbehind, backreferences, named groups, `d` indices, `u`/`v` behavior, flag properties, String regex integration, ReDoS step limits, and stress GC; `stage15_promise_semantics.rs` covers thenable resolution, `finally`, combinators, rejection tracking, and stress GC; `stage16_fuzz_smoke.rs` is the deterministic xorshift fuzz smoke test; `stage17_modules_advanced.rs` covers live bindings, re-exports/`export *`, immutable namespaces, cycles/TDZ, top-level await, dynamic imports, source overrides, and stress GC; `stage18_proxy_clone.rs` covers Proxy invariants and structuredClone; `stage19`–`stage33` cover host API, limits, async generators, Test262 fixes, issue fixes, Unicode/UTF-16, Promise capability, RegExp protocol, function metadata, Proxy enumeration, HostObject freeze/seal, module namespaces, heap accounting, `with`, wrappers, and conformance regressions) |
| `crates/js_vm/tests/stage19_host_api.rs` | Host API coverage: indexed/numeric/symbol host properties, ownKeys/descriptors/enumeration (Object.*, JSON, for-in, spread, assign), define/delete/has/extensibility, accessors, callable/constructable host objects (`typeof`, call/new, `instanceof`, `Function.prototype.{call,apply,bind,toString}`), stateful `HostFunction` GC tracing, per-realm microtask isolation and realm teardown, unhandled-rejection/task-scheduler hooks, and stress GC. |
| `crates/js_vm/tests/stage20_limits.rs` | Resource-limit coverage: fuel interrupts in long built-ins, checkpoint survival under stress GC, unlimited fuel still polling interrupt hooks, RegExp fuel/step limits, microtask drain fuel reset, generator/async resume call-depth limits, heap byte/object prechecks with GC recovery, 512 MiB single-allocation guards, and parser/JSON/clone depth errors. |
| `crates/js_vm/tests/stage21_async_generators.rs` | Async generator / for-await coverage: prototype methods, awaited yields and rejected-yield throw injection, FIFO concurrent request queue, return/throw/finally, async `yield*`, for-await sync/async/fallback iterables and errors, parser context rejections, module top-level for-await, and stress GC of request queues. |
| `crates/js_vm/tests/stage22_test262_fixes.rs` | Test262-driven fix coverage: `for await` destructuring binding/assignment patterns and destructuring iterator close, `switch` lexical hoisting and single-statement declaration errors, Promise combinator streaming iteration and iterator close on error, TypedArray shared prototype accessors and constructor chain, Unicode whitespace/line terminators, async generator own `prototype` object and `SetFunctionName`, and stress GC. |
| `crates/js_vm/tests/stage23_issues_syntax.rs` | Issue-fix syntax coverage (7 tests): leading/trailing-dot decimals and `1..toString()`, switch lexical regression, Unicode escaped identifiers/property names/labels/private names, lone surrogate strings/templates/JSON/tagged templates, reserved/string module export names, and `for..in` destructuring declarations/assignments. |
| `crates/js_vm/tests/stage23_issues_vm.rs` | Issue-fix VM coverage (6 tests): `in`/`Reflect.has` on functions/native functions/arrows/proxies/host objects, primitive `TypeError`, class static setter constructor receivers (including `super` and Babel private static helpers), stress GC, and switch lexical reproducer. |
| `crates/js_vm/tests/stage24_async_semantics.rs` | Async/iterator/loop semantics (7 tests): loop-body IteratorClose and finally ordering, async/sync yield* next/throw/return forwarding, pending finally on generator return, for-let per-iteration freshness, async generator parameter timing/TDZ/rest/length, AsyncFromSyncIterator semantics and tick ordering. |
| `crates/js_vm/tests/stage25_string_surrogates.rs` | String lone-surrogate coverage (9 tests): search/trim/case/repeat/pad/split/replace/replaceAll/String.raw/iterator/toString/valueOf/constructor preserve exact UTF-16 units. |
| `crates/js_vm/tests/stage26_promise_capability.rs` | Promise capability/subclass/species tests (6 tests): subclass constructor/prototype, static constructor lookup, custom capability/errors, stress GC, for-await tick ordering, open upvalues across await/yield. |
| `crates/js_vm/tests/stage26_regexp_protocol.rs` | RegExp protocol tests (12 tests): Symbol match/matchAll/replace/search/split, custom Symbol dispatch, generic exec-based objects, full Unicode property escapes incl. Bidi_Mirrored, v-mode set ops/nested classes/`\q{}`/case folding, subclass/species split. |
| `crates/js_vm/tests/stage27_issue7_descriptors.rs` | Issue #7 descriptors (6 tests): Array/String/wrapper own descriptors, sparse canonical indices/length writable, defineProperty/Reflect consistency, Proxy descriptor invariants, stress GC. |
| `crates/js_vm/tests/stage27_issue8_array_literal.rs` | Issue #8 array literal fallback (6 tests): register-heavy flat/nested/spread/holes literals, fast-path preservation, rollback on register-limit errors. |
| `crates/js_vm/tests/stage28_issue9_regex_header.rs` | Issue #9 lexer tests (6 tests): RegExp after if/for/while headers incl. empty for header, division after grouping/calls/statements, nested headers and header contents. |
| `crates/js_vm/tests/stage29_function_prototype.rs` | Function metadata tests (3 tests): kind/constructability/prototype matrix, define/delete/bind semantics, metadata/instanceof under stress GC. |
| `crates/js_vm/tests/stage29_proxy_enumeration.rs` | Proxy enumeration tests (3 tests): for-in ownKeys/descriptor/prototype traps, object spread/rest trap ordering and symbols, stress GC. |
| `crates/js_vm/tests/stage29_host_freeze.rs` | HostObject freeze/seal tests (3 tests): default freeze/seal hooks, HostFunction freeze/seal/constructor prototype, stress GC. |
| `crates/js_vm/tests/stage29_module_namespace.rs` | Module namespace tests (4 tests): sorted astral keys, descriptors/live bindings, re-export sorting/liveness, cyclic star/specifier resolution. |
| `crates/js_vm/tests/stage29_heap_accounting.rs` | Map/Set heap accounting tests (3 tests): payload estimate/GC release, byte budget enforcement, structuredClone precheck. |
| `crates/js_vm/tests/stage30_string_vm_paths.rs` | UTF-16 VM path tests (5 tests): spread/Array.from/indexing/own descriptors/object spread-rest/property keys/semantic conversions exact units; display helpers remain lossy. |
| `crates/js_vm/tests/stage30_numeric_strings.rs` | Numeric string coercion test: arithmetic/bitwise/unary operators apply JS ToNumber to string operands (`"2"*3` etc.). |
| `crates/js_vm/tests/stage30_module_specifiers.rs` | UTF-16 module hook tests (2 tests): static/dynamic/import.meta.resolve exact lone surrogates and legacy hook fallback. |
| `crates/js_vm/tests/stage30_well_known_symbols.rs` | Well-known symbol GC root test: RegExp protocol symbols survive collection without JS references. |
| `crates/js_vm/tests/stage30_regexp_utf16.rs` | RegExp UTF-16 tests (3 tests): lone surrogate inputs/captures, string method integration, astral code-unit vs unicode semantics. |
| `crates/js_vm/tests/stage30_regexp_lastindex.rs` | RegExp global/sticky exec lastIndex advancement and ToNumber coercion. |
| `crates/js_vm/tests/stage31_conformance.rs` | Conformance regression tests (9 tests): addition/coercion/primitive wrappers, class static await binding errors, Promise combinator descriptors/guards/capability rejection, async generator early errors, named function expressions, for-await destructuring/sloppy arguments/eval, PromiseResolve constructor/return close, resolving function metadata. |
| `crates/js_vm/tests/stage31_json_string_edges.rs` | JSON/String edge tests (3 tests): UTF-16 stringify indentation/gap clamp, replacer/toJSON/parse surrogates, String wrapper methods and TypeErrors. |
| `crates/js_vm/tests/stage32_with.rs` | Sloppy `with` tests (9 tests): shadowing/prototype/nested scopes, Symbol.unscopables, assignment/update/delete/typeof/Proxy order, closures, var/function/completion, control flow/finally/labels, async/generator suspension, primitive/nullish errors, strict/invalid-body early errors. |
| `crates/js_vm/tests/stage32_small_edges.rs` | Small edge tests (2 tests): Array.join UTF-16 holes/nested/cycles; RegExp constructor source/surrogates/escapes/flags/descriptors. |
| `crates/js_vm/tests/stage33_wrappers.rs` | Wrapper object tests (9 tests): Number/Boolean/Symbol constructors/prototypes/metadata, methods/receiver validation, coercion/equality, JSON/structuredClone, hidden slots/descriptors/Proxy, GC/format/host interaction, Symbol @@toPrimitive/string coercion errors, Node v22 differential cases. |
| `crates/js_vm/examples/bench.rs` | In-process benchmark example (`quick` and full modes). |
| `crates/js_vm/examples/browser_dom.rs` | Reference embedder: DOM-like `HostObject`s with `own_keys`/descriptors, prototypes, `instanceof`, events, promises, a stateful traced `HostFunction`, and GC tracing. |
| `crates/js_cli/src/main.rs` | Standalone CLI/REPL, `CliHostHooks` file module loader, execution flags. |
| `crates/js_ffi/src/lib.rs` | C ABI (`rlib`/`staticlib`/`cdylib`) + inline ABI tests; sole `unsafe` site. |
| `include/js_engine.h` | Public C header (`js_runtime_t`, ABI/version macros, `JS_ERR_*` codes, threading/ownership docs). |
| `crates/js_ffi/tests/c_smoke.c` | C header syntax-check consumer compiled with `cc -fsyntax-only` in CI. |
| `crates/js_test262/src/` | Test262-compatible runner library (`lib.rs`: frontmatter parser, built-in assertion prelude, `$262`/`$DONE`, harness resolution) and CLI (`main.rs`). |
| `crates/js_test262/tests/` | `compliance_suite.rs`, `cli_exit_codes.rs`, + `cases/` curated suite (169 `.js` files total; 9 `_FIXTURE.js` helpers are excluded, leaving 160 collected cases under `built-ins/` and `language/`). |
| `docs/architecture.md` | Japanese design specification: `JsValue` layout, heap/GC, VM, embedder/C ABI, resource limits, milestone/wave progress. |
| `.github/workflows/ci.yml`, `flake.nix`, `.envrc` | Required CI gates (multi-OS test matrix + release-check + Nix), Nix devshell/package, direnv (`use flake`). |
| `.github/workflows/test262-external.yml` | Informational external Test262 workflow (`workflow_dispatch` + weekly `schedule`, `continue-on-error: true`, pinned `tc39/test262` commit, sparse checkout, tiny 100% dirs + `--limit 30` smoke sets). |

## Development Commands

```sh
# Enter dev environment (Nix flake; .envrc uses `use flake`)
nix develop
# or: direnv allow

# Full CI-parity checks
cargo test --workspace --all-targets
cargo run -p js_vm --example browser_dom
cargo run -p js_test262 -- crates/js_test262/tests/cases
cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check   # enforced in CI

# Release parity / benchmarks
cargo test --release --workspace --all-targets
cargo run --release -p js_vm --example bench quick
cargo build --release -p js_cli

# Targeted tests
cargo test -p js_vm --test integration
cargo test -p js_vm --test stage10_weakref_clone
cargo test -p js_vm --test stage16_fuzz_smoke
cargo test -p js_vm --test stage20_limits
cargo test -p js_vm --test stage21_async_generators
cargo test -p js_vm --test stage22_test262_fixes
cargo test -p js_vm --test stage23_issues_syntax
cargo test -p js_vm --test stage23_issues_vm
cargo test -p js_vm --test stage24_async_semantics
cargo test -p js_vm --test stage25_string_surrogates
cargo test -p js_vm --test stage26_promise_capability
cargo test -p js_vm --test stage26_regexp_protocol
cargo test -p js_vm --test stage27_issue7_descriptors
cargo test -p js_vm --test stage27_issue8_array_literal
cargo test -p js_vm --test stage28_issue9_regex_header
cargo test -p js_vm --test stage29_function_prototype
cargo test -p js_vm --test stage29_proxy_enumeration
cargo test -p js_vm --test stage29_host_freeze
cargo test -p js_vm --test stage29_module_namespace
cargo test -p js_vm --test stage29_heap_accounting
cargo test -p js_vm --test stage30_string_vm_paths
cargo test -p js_vm --test stage30_numeric_strings
cargo test -p js_vm --test stage30_module_specifiers
cargo test -p js_vm --test stage30_well_known_symbols
cargo test -p js_vm --test stage30_regexp_utf16
cargo test -p js_vm --test stage30_regexp_lastindex
cargo test -p js_vm --test stage31_conformance
cargo test -p js_vm --test stage31_json_string_edges
cargo test -p js_vm --test stage32_with
cargo test -p js_vm --test stage32_small_edges
cargo test -p js_vm --test stage33_wrappers
cargo test -p js_test262 --test compliance_suite
cargo test -p js_ffi

# CLI / REPL (no args = line REPL)
cargo run -p js_cli -- -e 'console.log([1,2,3].map(x => x * 2).join(","))'
cargo run -p js_cli -- --dump-bc -e 'const add = (a, b) => a + b; add(20, 22)'
cargo run -p js_cli -- --gc-stats -e 'console.log("hi")'
cargo run -p js_cli -- --stress-gc -e 'console.log("hi")'
cargo run -p js_cli -- path/to/entry.mjs        # .mjs auto-runs as module
cargo run -p js_cli -- --module path/to/entry.mjs

# Nix package + binary
nix build
nix flake check
./result/bin/js_cli -e 'console.log("hi")'

# Test262 runner (exits 0 on pass/skip/--help; 1 on failures/crashes/timeouts/nonexistent path/JSON write failure; 2 on usage errors)
cargo run -p js_test262 -- crates/js_test262/tests/cases
cargo run -p js_test262 -- /path/to/test262/test --limit 500 --skip-feature BigInt --json report.json

# External official Test262 (informational only; use --limit and an external timeout for subsets)
timeout 60s cargo run -p js_test262 -- /path/to/test262/test/language/expressions/async-generator --harness-dir /path/to/test262/harness --limit 30
```

CLI flags (`js_cli`): `-e/--eval <code>`, `--module`, `--dump-bc`, `--stress-gc`, `--gc-stats` (stderr), `--max-fuel <n>`, `-h/--help`; errors exit 1, bad args exit 2.
`js_test262` flags: `--filter <pattern>`, `--skip-feature <name>` (repeatable), `--limit <n>`, `--max-fuel <n>` (default `2000000`), `--harness-dir <path>`, `--json <path>`, `-h/--help`; exits 0 on pass/skip-only/zero/`--help`, 1 when failed+crashed+timed_out > 0 or the target path does not exist or the JSON report cannot be written, 2 on usage errors.

## Code Conventions & Common Patterns

- **Formatting/lint**: default `rustfmt` (no config); CI enforces both `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`. Standard Rust naming: `UpperCamelCase` types, `snake_case` functions/fields, `SCREAMING_SNAKE_CASE` constants. Arena handles are `pub struct XId(pub u32)` newtypes (`ObjectId`, `ShapeId`, `RealmId`, etc. in `crates/js_vm/src/arena.rs`). Hot helpers use `#[inline]`. Source comments are mostly English; README/architecture docs are Japanese.
- **Dependencies/safety**: never add external crates; keep `#![forbid(unsafe_code)]` at crate roots and `browser_dom.rs`; keep `unsafe` only in `js_ffi` with `# Safety` docs.
- **Error handling**:
  - Lexer/parser/compiler: `LexError` / `ParseError` / `CompileError` carry `{ message, span }`; `Runtime::compile`/`compile_module` return `Result<_, String>` formatted as `SyntaxError: ... (at start..end)`; `eval_script` maps compile errors to `VmError::SyntaxError`.
  - Built-ins return `Result<JsValue, VmError>`; use `VmError::TypeError(...)`, `RangeError(...)`, etc. `VmError::Throw(JsValue)` is for already-materialized JS throws; `Interrupted`/`OutOfMemory` must propagate uncatchably. `vm_error_to_thrown_public` converts errors to JS values for manual callback invocation (e.g. Promise combinators).
  - VM dispatch wraps opcode handlers in `try_vm!`, which converts `VmError` into a thrown JS value and invokes `handle_exception` (matching `ExceptionHandler`, closing upvalues, unwinding frames/async promises/generators).
  - Host/CLI code should format VM errors via `Runtime::format_error(&err)` so `VmError::Throw` prints the formatted JS value instead of Debug; `js_test262` has `format_thrown_value` for Test262 error-like objects.
- **Built-ins**:
  - Each family module exposes `pub fn install(rt: &mut Runtime, realm: RealmId)`; register methods with `define_method` / `define_method_atom` (`builtins/mod.rs`). Naming: `install`, `ctor_*`, `proto_*`, `static_*`, `native_*`.
  - Add stateful callbacks via `NativeKind` in `heap.rs`: update `call_native_kind` (or `trace_one_node` for new GC children) and register entries through `Heap::register_native_kind*`; never push directly into `heap.native_fns`. Native fn entries are traced only when reachable from roots/values, so root returned native functions like any other JS value until stored.
  - Ordinary symbols are collected unless reachable through JS values, live object shape keys, well-known symbol roots, or the `Symbol.for` registry. Prefer `Heap::symbol_entry`/liveness accessors instead of assuming every `SymbolId` is live.
  - Install order is centralized in `install_default_builtins` (`builtins/mod.rs`).
- **GC discipline (critical)**:
  - Before allocating or calling back into JS while holding `JsValue`s, root them with `let mark = rt.push_root(v); ... rt.pop_roots(mark);` (pop on error paths too).
  - Call `rt.gc_safepoint()?` before allocations in new built-ins.
  - Use `rt.write_barrier(...)` / `heap.write_barrier(...)` when mutating already-marked containers or host objects during incremental GC. Property helpers (`set_own_property_key`, `set_own_property_with_flags`, `define_accessor`, `set_object_prototype`) and lazy backing-object/prototype allocation apply barriers; direct mutations of arrays/maps/sets/exotics/host objects still require explicit `write_barrier`.
  - `HostObject::trace` must mark every stored `JsValue`/`ObjectId`; `HostFunction::with_trace` receives the same responsibility for callback state. The VM snapshots `trace()` output into roots before invoking host property/call/construct/ownKeys callbacks so reentrant GC cannot collect host-held values while a `RefMut` borrow blocks `try_borrow`; hosts should still apply `rt.write_barrier(...)` when storing new JS values during incremental marking.
- **Value/object semantics**:
  - `JsValue` `PartialEq` is bitwise. Use `Runtime::strict_eq`, `strings_equal`, `abstract_eq` for JS equality; SSO/atom/heap strings can represent equal strings differently.
  - `JsValue::from_number` canonicalizes NaN and preserves `-0.0`; do not hand-build NaN tag bit patterns.
  - Private class names are atoms starting with `"\0#"` (lexer mangles `#x` → `"\0#x"`). Filter atoms starting with `'\0'` in every own-key enumeration/serialization path (`Object.keys`, `getOwnPropertyNames`, `Reflect.ownKeys`, `for...in`, `Object.assign`, `JSON.stringify`, `structuredClone`, etc.). Do not hide all `'\0'` atoms from direct property get/has/descriptor paths: private fields rely on `"\0#..."`, while wrapper internal slots (`"\0primitive"` / `"\0string"`) are hidden explicitly via `Runtime::is_wrapper_internal_atom`.
  - Keep `ObjectRecord` at 12 bytes (compile-time assert); put cold metadata on `Shape` or `ExoticData`.
  - Native function entries (`NativeFnTable`) and symbols (`TypedArena<SymbolEntry>`) are GC-managed and their slots are reused; dead native fn slots are cleared to inert placeholders and dead symbol IDs are never inspected without liveness checks. Shapes, bytecode protos/feedback (`Heap::protos`, `Heap::feedback`), and interned atoms (`AtomTable`) are not GC-managed and still grow monotonically; their IDs are embedded in bytecode, functions, shapes, and values without generation tags, so reclaiming them would require a broader ID-generation/compaction redesign. `JsValue` does not encode arena generations, so using a stale object/array/function/string value after collection is a GC-rooting bug and freed arena IDs panic on access. Symbol-keyed shape transitions are not cached in `ShapeTree` so reused `SymbolId`s cannot alias stale transition edges.
- **Bytecode/compiler/lexer**:
  - Adding an opcode requires updating `OpCode` enum + `from_u8` + `name` (`isa.rs`), `disasm.rs`, and the `run_loop` match arm (`vm.rs`). Keep two-word property instructions (`GetProp`/`SetProp`/`NewRegExp`) in sync across compiler, VM `pc` handling, and disassembler.
  - Register/param limits: `u8` registers (≤255), ~250 params, `u16` constant indices and IC slots; compiler returns `CompileError` when exceeded.
  - Lexer tokenizes whole source first; regex vs division uses stateful `can_start_regex`; templates use `template_braces` stack; ASI uses `Token::had_newline_before` (`eat_semicolon_asi`/`expect_semicolon_asi`); arrow parsing uses speculative backtracking (`try_parse_arrow_function`). AST is flat (`ExprId`/`StmtId` into `AstArena`).
  - `AtomId` constants live in `js_common/src/atom.rs`; keep `WellKnownAtoms::LIST` aligned with IDs.
- **Async/state/DI**:
  - No Rust `async`/`Future` and no global mutable statics. State lives in `Runtime`/`Heap`/`RealmData`/`MicrotaskQueue`; `Runtime` is single-threaded (`Rc`/`RefCell`, not `Send`/`Sync`). Only `InterruptHandle` is cross-thread.
  - Host behavior is injected via `HostHooks`; core `js_vm` does not perform file I/O, timers, or module resolution itself. Embedders drive `drain_microtasks(realm)`, `gc_step`, and (via `schedule_task`/`cancel_task` or `setTimeout`/`clearTimeout`) their own event loop; no internal event loop or threads exist.
  - Callers embedding `js_vm` must call `drain_microtasks(realm)` after `eval_script` when Promises/async are involved; each realm's queue is independent, and destroying a realm drops its queued jobs. Call `gc_step`/`collect_garbage` as needed.

## Important Files

| File | Role |
|---|---|
| `Cargo.toml`, `Cargo.lock` | Workspace members, edition 2021, version 0.1.0, license; zero external crates. |
| `README.md` | Japanese overview, workspace table, embedding example, commands, ECMAScript feature matrix, and known limitations. |
| `CHANGELOG.md` | Release notes, Unreleased changes, and known limitations. |
| `SECURITY.md` | Security model, threat boundaries, resource-limit caveats, and vulnerability reporting. |
| `CONTRIBUTING.md` | Contributor constraints, checks, Test262 case conventions, and benchmark guidance. |
| `AGENTS.md` | This repository guide for coding agents. |
| `LICENSE-MIT`, `LICENSE-APACHE` | MIT OR Apache-2.0 dual-license files. |
| `docs/architecture.md` | Japanese normative design spec (NaN boxing, heap/GC, VM, embedder/C ABI, resource limits, milestones/waves). |
| `include/js_engine.h` | Public C header: opaque handle, version/ABI macros, `JS_ERR_*` codes, ownership/threading contract. |
| `flake.nix`, `flake.lock`, `.envrc` | Nix devshell (`rustc`, `cargo`, `rustfmt`, `clippy`, `rust-analyzer`, rust-src), package (`js_cli`), direnv. |
| `.github/workflows/ci.yml` | CI: multi-OS (`ubuntu-latest`, `macos-latest`) fmt, C header syntax check, workspace tests, `browser_dom`, curated Test262 CLI, clippy; release-check job (`cargo test --release --workspace --all-targets`, `bench quick`, release `js_cli`); Nix flake check/build. |
| `.github/workflows/test262-external.yml` | Informational external Test262 workflow: `workflow_dispatch` + weekly `schedule` only, `continue-on-error: true`; sparse-clones `tc39/test262` at pinned commit `3bdf15a6e251c469fea90cc613486b84272785a7`, runs tiny 100% directories and `--limit 30` smoke sets under `timeout 60s`, writes summaries to `$GITHUB_STEP_SUMMARY`, uploads JSON reports as artifacts. |
| `crates/js_common/src/atom.rs` | `AtomId` constants, `WellKnownAtoms`, `AtomTable` interning. |
| `crates/js_syntax/src/lexer.rs` | Lexer: ASI newline tracking, regex/division state, template brace stack, private-name mangling. |
| `crates/js_syntax/src/parser.rs` | Recursive-descent parser (ES6+/ESM), script/module contexts, directive prologue/strict/redeclaration early-error validation, ASI helpers, arrow backtracking, sloppy `with` and strict/invalid-body checks. |
| `crates/js_syntax/src/unicode_id.rs` | Generated Unicode 18.0.0 `ID_Start`/`ID_Continue` tables used by lexer/parser identifier validation. |
| `crates/js_syntax/src/ast.rs` | Flat `AstArena`, `ExprKind`, `StmtKind`, class/function/module AST. |
| `crates/js_bytecode/src/isa.rs` | `OpCode` and 32-bit `Instruction` encoding/decoding (`prop_extra`). |
| `crates/js_bytecode/src/compiler.rs` | `compile_program`/`compile_module`; scopes, TDZ, upvalues, classes, modules. |
| `crates/js_vm/src/vm.rs` | `Runtime`, compile/eval, `run_loop`, exceptions, GC stepping, async/generators, property access. |
| `crates/js_vm/src/heap.rs` | `Heap`, typed arenas, `NativeFnTable`, `ObjectRecord`, `ExoticData`, `NativeKind`, symbol arena, write barrier, sweep modes. |
| `crates/js_vm/src/shape.rs` | `PropKey`, `PropertyFlags`, `ShapeTree`, 4-way PIC `FeedbackSlot`. |
| `crates/js_vm/src/value.rs` | `JsValue` NaN boxing, SSO, tags. |
| `crates/js_vm/src/gc.rs` | `GcNode`, `TraceSink`, `Tracer`. |
| `crates/js_vm/src/unicode_props.rs` | Generated Unicode 18.0.0 property tables for `\p{...}`/`\P{...}` (General_Category, Script/Script_Extensions, binary properties including `Bidi_Mirrored`). |
| `crates/js_vm/src/embedder.rs` | `VmError`, `InterruptHandle`, `HostHooks`, `HostObject`, `HostFunction`, `HostPropertyDescriptor`, `RealmData` (including `destroyed`), `MicrotaskJob`, `QueuedMicrotask`, `MicrotaskQueue` (realm-tagged FIFO). |
| `crates/js_vm/src/builtins/mod.rs` | `install_default_builtins`, `define_method` helpers, `console.log`. |
| `crates/js_vm/examples/browser_dom.rs` | Reference browser embedding: DOM `HostObject`s with descriptors/ownKeys, events, promises, stateful traced `HostFunction`, GC tracing. |
| `crates/js_vm/examples/bench.rs` | In-process benchmark example (`quick` subset and full mode). |
| `crates/js_vm/tests/stage16_fuzz_smoke.rs` | Deterministic fixed-seed xorshift fuzz-smoke test with bounded fuel. |
| `crates/js_vm/tests/stage20_limits.rs` | Resource-limit integration tests (fuel, heap bytes/objects, depth, RegExp steps, resume depth). |
| `crates/js_vm/tests/stage21_async_generators.rs` | Async generator and `for await` integration tests (prototypes/methods/queues, yield awaits, parser rejections, module top-level for-await, stress GC). |
| `crates/js_vm/tests/stage22_test262_fixes.rs` | Test262-driven regression tests (8 tests): for-await destructuring and iterator close, switch lexical hoisting, Promise combinators, TypedArray accessors/constructor chain, Unicode whitespace/line terminators, async generator own prototype, destructuring close, stress GC. |
| `crates/js_vm/tests/stage23_issues_syntax.rs` | Issue-fix syntax regressions (7 tests): leading/trailing-dot decimals, identifier Unicode escapes, lone surrogate literals, module reserved/string export names, `for..in` destructuring, switch lexical hoisting. |
| `crates/js_vm/tests/stage23_issues_vm.rs` | Issue-fix VM regressions (6 tests): `in`/`Reflect.has` on functions/native functions/host objects, arrow own `prototype`, static setter constructor receivers, Babel private static helper, stress GC, switch lexical reproducer. |
| `crates/js_cli/src/main.rs` | CLI/REPL entry point and `CliHostHooks` module loader. |
| `crates/js_ffi/src/lib.rs` | C ABI boundary (17 exports) and inline ABI tests (only `unsafe`). |
| `crates/js_ffi/tests/c_smoke.c` | C header consumer syntax-checked in CI with `cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude`. |
| `crates/js_test262/src/lib.rs` | Test262 frontmatter parser, assertion prelude, `$262`/`$DONE`, harness resolution, runner/reporting. |
| `crates/js_test262/src/main.rs` | Test262 CLI. |
| `crates/js_test262/tests/compliance_suite.rs` | Curated compliance gate (169 `.js` files, 9 `_FIXTURE.js` excluded → 160 collected; asserts 0 failed/crashed/timed-out, `passed >= 160`). |
| `crates/js_test262/tests/cli_exit_codes.rs` | Test262 CLI exit-code/JSON/help integration tests (8 tests). |

## Runtime/Tooling Preferences

- **Runtime**: Rust only; no Node/Bun/Deno or JS build tooling. Cargo workspace, edition 2021, resolver 2.
- **Toolchain**: no `rust-toolchain.toml` or MSRV pin; CI uses `dtolnay/rust-toolchain@stable` (with clippy/rustfmt). Local dev uses Nix flake from `nixpkgs-unstable` (rustc/cargo/rustfmt/clippy/rust-analyzer + rust-src; `RUST_SRC_PATH`, `RUST_BACKTRACE=1`).
- **Package manager**: Cargo; `Cargo.lock` (v4, requires Cargo ≥1.78) is committed. **Never add external crates** — zero-dependency policy is a core project constraint.
- **Nix**: `flake.nix` supports `aarch64-darwin`, `x86_64-darwin`, `aarch64-linux`, `x86_64-linux`; default package `js-engine` (`mainProgram = "js_cli"`); default app `js_cli`; `.envrc` = `use flake`. `target/`, `result`, `result-*`, `.direnv/` are gitignored.
- **Tooling constraints**: no `rustfmt.toml`/`clippy.toml`/`Makefile`/`justfile`/`scripts/`; `js_ffi` builds `rlib` + `staticlib` + `cdylib`; core crates are `#![forbid(unsafe_code)]`; no Rust async runtime; no coverage tooling.

## Testing & QA

- **Framework**: standard Rust `#[test]` only; no external test crates.
- **Locations**:
  - `crates/js_common/src/{atom.rs,span.rs,string_util.rs}` — inline unit tests (14 tests: atoms incl. UTF-16 lone-surrogate side table, spans/diagnostics incl. UTF-8 boundary clamping, string encoding).
  - `crates/js_syntax/src/{lexer.rs,parser.rs}` — inline unit tests (23 tests: lexer/ASI/templates/regex/private names/Unicode escapes/lone surrogates; parser precedence/ASI/arrows/destructuring/for-in destructuring/reexports/module string names/classes/errors); `crates/js_syntax/tests/parse_validation.rs` (11 tests: strict/redeclaration/scope early errors) and `crates/js_syntax/tests/unicode_identifiers.rs` (8 tests: Unicode 18.0.0 ID_Start/ID_Continue, escapes, reserved words), 42 tests total in `js_syntax`.
  - `crates/js_bytecode/src/{isa.rs,compiler.rs}` — inline unit tests (10 tests: ISA encoding, compiler/upvalues/modules/errors, script lexical redeclaration checks, module `var` locality, disassembler).
  - `crates/js_vm/tests/` — integration tests across `integration.rs` and `stage1.rs` … `stage33_wrappers.rs` (50 files, 287 integration tests; plus 1 inline test in `crates/js_vm/src/vm.rs`, 288 in `js_vm`). `stage3.rs` includes incremental-GC write-barrier tests for property/accessor/lazy-backing/prototype mutations; `stage15_promise_semantics.rs` covers thenables/finally/combinators; `stage16_fuzz_smoke.rs` is the deterministic fuzz smoke test; `stage17_modules_advanced.rs` covers live bindings, re-exports/`export *`, immutable namespaces, cycles/TDZ, top-level await, dynamic imports, source overrides, and stress GC; `stage19_host_api.rs` covers the expanded HostObject/HostFunction/HostHooks/per-realm microtask APIs under stress GC; `stage20_limits.rs` covers fuel/heap/depth/RegExp-step/resume limits; `stage21_async_generators.rs` covers async generator prototypes/methods/queues, yield awaits, for-await iterables/parser rejections/module top-level await, and stress GC; `stage22_test262_fixes.rs` covers Test262-driven parser, Promise combinator, TypedArray, Unicode whitespace, async generator prototype, and destructuring fixes under stress GC; `stage23_issues_syntax.rs`/`stage23_issues_vm.rs` cover issue-fix regressions; `stage24_async_semantics.rs` (7) covers loop-body IteratorClose, yield* forwarding, pending finally, for-let freshness, parameter timing/length, AsyncFromSyncIterator and tick ordering; `stage25_string_surrogates.rs` (9) covers exact UTF-16 across String methods; `stage26_promise_capability.rs` (6) covers capability/subclass/species, tick ordering, open upvalues; `stage26_regexp_protocol.rs` (12) covers Symbol methods, Unicode 18 property escapes, v-mode set ops/case folding, species split; `stage27_issue7_descriptors.rs` (6), `stage27_issue8_array_literal.rs` (6), `stage28_issue9_regex_header.rs` (6) cover issues #7–#9; `stage29_function_prototype.rs` (3), `stage29_proxy_enumeration.rs` (3), `stage29_host_freeze.rs` (3), `stage29_module_namespace.rs` (4), `stage29_heap_accounting.rs` (3) cover metadata/Proxy/HostObject/module/heap fixes; `stage30_string_vm_paths.rs` (5), `stage30_numeric_strings.rs` (1), `stage30_module_specifiers.rs` (2), `stage30_well_known_symbols.rs` (1), `stage30_regexp_utf16.rs` (3), `stage30_regexp_lastindex.rs` (1) cover UTF-16 VM/module/RegExp paths, numeric coercion, GC roots; `stage31_conformance.rs` (9) and `stage31_json_string_edges.rs` (3) cover conformance and JSON/String UTF-16 edges; `stage32_with.rs` (9) and `stage32_small_edges.rs` (2) cover sloppy with, Array.join UTF-16/cycles, RegExp source; `stage33_wrappers.rs` (9) covers Number/Boolean/Symbol wrappers and Node v22 differential coercion.
  - `crates/js_cli/tests/cli.rs` — CLI integration tests (14 tests: eval, errors, exit codes, dump-bc, gc-stats, modules, REPL).
  - `crates/js_ffi/src/lib.rs` — inline C ABI tests (10 tests: ABI version, errors, limits, interrupts, module eval, null/invalid UTF-8 handling); `crates/js_ffi/tests/c_smoke.c` is header-checked via `cc` in CI.
  - `crates/js_test262/src/lib.rs` — inline tests (5 tests: frontmatter, runner, `exit_code`, thrown-error formatting).
  - `crates/js_test262/tests/compliance_suite.rs` — runs `tests/cases/` (160 collected cases from 169 `.js` files; 9 `_FIXTURE.js` helpers excluded) and asserts `failed == 0`, `crashed == 0`, `timed_out == 0`, `passed >= 160`.
  - `crates/js_test262/tests/cli_exit_codes.rs` — CLI exit-code/JSON/help integration tests (8 tests).
  - `crates/js_vm/examples/browser_dom.rs` — executed in CI as an end-to-end embedder smoke test.
  - Total workspace `#[test]` count: 392 (`js_common` 14, `js_syntax` 42 = 23 inline + 11 parse_validation + 8 unicode_identifiers, `js_bytecode` 10, `js_vm` 288 = 287 integration + 1 inline, `js_cli` 14, `js_ffi` 10, `js_test262` 14 = 5 inline + 1 compliance + 8 cli_exit_codes).
- **Test conventions**:
  - Build a runtime with `Runtime::new(Box::new(BufferHostHooks::default()))`; get `rt.default_realm()`; call `rt.eval_script(realm, src, false)`; drain that realm's microtasks with `rt.drain_microtasks(realm)`; assert on `rt.format_value(val)`. For multi-realm tests, create realms with `rt.create_realm()` and drain each realm explicitly.
  - For GC-sensitive changes, run both normal and stress-GC modes (`rt.set_stress_gc(true)` / `--stress-gc`); many stage tests do this.
  - Test262 cases: frontmatter `/*--- ... ---*/` supports `description`, `flags` (`async`, `module`, `onlyStrict`, `raw`), `features`, `includes`, `negative` (`phase`: `parse`/`resolution`/`runtime`). Files ending `_FIXTURE.js` are excluded from collection. If no `harness/` directory exists, the runner injects `BUILTIN_PRELUDE` (`Test262Error`, `assert`, `assert.sameValue`, `assert.notSameValue`, `assert.throws`); tests declaring `includes` without a harness are skipped. `$262` (`gc`, `createRealm`, `global`) and `$DONE` are provided; default per-test fuel is 2,000,000.
  - `js_test262` CLI exits 0 for pass/skip-only/zero/`--help`, 1 when `failed + crashed + timed_out > 0` or when the target path does not exist or the `--json` report cannot be written, and 2 on usage errors; still parse the printed report or `--json` output for details.
- **Coverage**: none configured and no thresholds; do not add coverage tooling.
- **CI / full gate** (`.github/workflows/ci.yml`): the `cargo-check-and-test` matrix runs on `ubuntu-latest` and `macos-latest` with `cargo fmt --all -- --check`, `cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c`, `cargo test --workspace --all-targets`, `cargo run -p js_vm --example browser_dom`, `cargo run -p js_test262 -- crates/js_test262/tests/cases`, and `cargo clippy --workspace --all-targets -- -D warnings`. The `release-check` job runs `cargo test --release --workspace --all-targets`, `cargo run --release -p js_vm --example bench quick`, and `cargo build --release -p js_cli`. `nix-flake-check` runs `nix flake check` and `nix build`. CI enforces both fmt and clippy.
- **External Test262 (informational, non-blocking)** (`.github/workflows/test262-external.yml`): runs only on `workflow_dispatch` and weekly `schedule` (`0 4 * * 1`), never on `pull_request`/`push`, with job-level `continue-on-error: true`. It sparse-clones `https://github.com/tc39/test262.git` at pinned commit `3bdf15a6e251c469fea90cc613486b84272785a7` (harness plus selected directories), builds `js_test262`, and wraps each run in `timeout 60s`: tiny 100% directories (`throw`, `Object/internals`, `this`, `expression`, `empty`) as a smoke check and `--limit 30 --json` smoke sets for `async-generator`, `for-await-of`, `Promise`, `let`, and `addition` (nonzero exits allowed). Summaries go to `$GITHUB_STEP_SUMMARY` and JSON reports are uploaded as artifacts. Known harness limitations include `propertyHelper.js` incompatibility, no dual strict/sloppy execution, minimal `$262`, no wall-clock per-test timeout (panics count as crashes), and simplified frontmatter. Recent local probe results (informational, fixed commit): targeted subsets before `with` were 2441/2448 (99.71%); after `with`, `with` is 181/181, `addition` 48/48, `let` 145/145, `Promise/{all,allSettled,any,race}` all 100%, `for-await-of` 1234/1234, and `async-generator` 628/631 (99.52%). The remaining 3 failures are direct eval lexical/parameter-environment semantics in async-generator tests. Other remaining limitations are documented in README/SECURITY/CHANGELOG (display-lossy string helpers, simple RegExp case folding/generic split fallback, cross-realm Promise tagging, Promise.prototype.then exotic receiver requirement, arrow lexical this capture, Array per-index/frozen/fill-hole model, and HostObject not being a Proxy target). The curated in-repo suite (160 collected from 169 `.js` / 9 fixtures, gate `passed >= 160`) remains the required blocking gate.
- **Recommended full check before finishing**:
  ```sh
  cargo fmt --all -- --check && \
  cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c && \
  cargo test --workspace --all-targets && \
  cargo run -p js_vm --example browser_dom && \
  cargo run -p js_test262 -- crates/js_test262/tests/cases && \
  cargo clippy --workspace --all-targets -- -D warnings
  ```
  For release parity: `cargo test --release --workspace --all-targets && cargo run --release -p js_vm --example bench quick && cargo build --release -p js_cli`.

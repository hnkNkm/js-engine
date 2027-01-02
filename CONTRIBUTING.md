# Contributing to js-engine

Thanks for helping improve `js-engine`, a scratch JavaScript engine for a lightweight
custom browser. Please read [AGENTS.md](AGENTS.md) for the architecture and conventions,
and [docs/architecture.md](docs/architecture.md) for the design specification.

## Core project constraints

- **Zero external crates.** Every crate uses Rust `std` plus other workspace crates only.
  Do not add dependencies to any `Cargo.toml`; `Cargo.lock` must remain free of
  third-party packages. Do not introduce build scripts that fetch or compile external
  code.
- **No `unsafe` in the engine core.** `js_common`, `js_syntax`, `js_bytecode`, `js_vm`,
  `js_cli`, `js_test262`, and the examples carry `#![forbid(unsafe_code)]`. `unsafe` is
  allowed only at the C ABI boundary in `crates/js_ffi/src/lib.rs`, and every `unsafe`
  block/function there must document its contract with `# Safety` comments.
- **No JIT.** The engine is an interpreter; do not introduce executable memory, JIT
  tiers, or `W^X` allocations.
- **Rust 2021, no scripts or Makefiles.** Keep the workspace at edition 2021 and standard
  Cargo. Do not add `scripts/`, `Makefile`, `justfile`, `rustfmt.toml`, or `clippy.toml`.
- **Embedder-oriented core.** The engine core performs no OS I/O, timers, or thread
  management. Host behavior belongs in `HostHooks`/`HostObject`; `Runtime` and `Realm` are
  separate. There is no Rust async runtime: JS async uses the explicit microtask queue,
  and both embedders and tests must call `Runtime::drain_microtasks(realm)`.
- **Single-threaded runtime.** State uses `Rc`/`RefCell` and no global mutable statics.
  Only `InterruptHandle` is cross-thread safe.
- **Keep hot-path invariants.** Preserve the 12-byte `ObjectRecord` layout and the
  compile-time assertion, keep two-word instructions (`GetProp`, `SetProp`, `NewRegExp`)
  synchronized across compiler, VM, and disassembler, and root all live `JsValue`s before
  allocation or JS callbacks. Do not add GC-unaware metadata without documenting it.

## Development setup

Use either the Nix flake devshell (`nix develop`, or `direnv allow`) or a recent stable
Rust toolchain with `cargo`, `rustfmt`, and `clippy`. No Node/Bun/Deno or JS build
tooling is used.

## Checks before submitting

Run the full local gate from the repository root:

```sh
cargo fmt --all -- --check
cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p js_vm --example browser_dom
cargo run -p js_test262 -- crates/js_test262/tests/cases
cargo test -p js_ffi
```

Use `cc` as shown with `-std=c11` (the repository CI invokes `cc` directly; if a Nix cc
wrapper adds unrelated `-L` flags, invoke `/usr/bin/cc` for the syntax-only check).

`include/js_engine.h` is the public C ABI header; keep its declarations, ownership, and
threading documentation in sync with `crates/js_ffi/src/lib.rs` and the C smoke check.
The workspace currently has **464 `#[test]` tests** (`js_common` 14, `js_syntax` 42,
`js_bytecode` 10, `js_vm` 360, `js_cli` 14, `js_ffi` 10, `js_test262` 14), and the curated
Test262 suite collects **205 cases from 214 `.js` files** (9 `_FIXTURE.js` helpers are
excluded).

Quality helpers:

```sh
# Deterministic fuzz-smoke test (bounded fuel, no file I/O)
cargo test -p js_vm --test stage16_fuzz_smoke

# Benchmarks: quick subset for iteration/CI, full locally
cargo run --release -p js_vm --example bench quick
cargo run --release -p js_vm --example bench

# Release parity and Nix packaging
cargo test --release --workspace --all-targets
cargo build --release -p js_cli
nix flake check
nix build
```

Formatting is default `rustfmt` (`cargo fmt --all`); CI enforces both formatting and
Clippy with warnings denied. Do not commit generated artifacts under `target/`, `result`,
or `.direnv/`.

## Tests and Test262 cases

- Use standard Rust `#[test]`; do not add test crates or external test runners.
- Build runtimes with `Runtime::new(Box::new(BufferHostHooks::default()))` for
  deterministic tests. Get `rt.default_realm()`, evaluate with `eval_script`/
  `eval_module`, drain microtasks when Promises/async are involved, and assert on
  `rt.format_value` or typed accessors. For exact lone-surrogate assertions use
  `Runtime::read_string_units` / `js_string_utf16`, not the display-lossy
  `format_value`/`read_string_value`.
- For GC-sensitive work, cover both normal and stress-GC modes
  (`rt.set_stress_gc(true)` or CLI `--stress-gc`), and check that native functions,
  symbols, realms, and weak collections behave correctly under incremental steps.
- Add regression tests for bug fixes and edge cases. Place VM integration tests in
  `crates/js_vm/tests/` using the `stageN_*.rs` naming convention. Current suites include:
  - `stage20_limits.rs` (fuel, heap, depth, RegExp steps, resume depth)
  - `stage21_async_generators.rs` and `stage24_async_semantics.rs` (async generators,
    `for await`, loop-body IteratorClose, `yield*` argument forwarding, pending `finally`,
    `for-let` freshness, parameter timing/length, `AsyncFromSyncIterator`, tick ordering)
  - `stage22_test262_fixes.rs` and `stage31_conformance.rs` (Test262-driven parser,
    Promise, TypedArray, coercion, async generator, and for-await regressions)
  - `stage23_issues_syntax.rs` / `stage23_issues_vm.rs` and
    `stage27_issue7_descriptors.rs` / `stage27_issue8_array_literal.rs` /
    `stage28_issue9_regex_header.rs` (issues #1–#9)
  - `stage25_string_surrogates.rs`, `stage30_string_vm_paths.rs`,
    `stage30_regexp_utf16.rs`, `stage30_regexp_lastindex.rs`,
    `stage31_json_string_edges.rs`, `stage32_small_edges.rs` (UTF-16 strings/JSON/
    RegExp/Array.join/source)
  - `stage26_promise_capability.rs` and `stage26_regexp_protocol.rs` (Promise
    capability/subclass/species; RegExp Symbol methods, Unicode property escapes,
    v-mode, species split)
  - `stage29_function_prototype.rs`, `stage29_proxy_enumeration.rs`,
    `stage29_host_freeze.rs`, `stage29_module_namespace.rs`,
    `stage29_heap_accounting.rs` (metadata, Proxy enumeration, HostObject freeze/seal,
    module namespace descriptors/order, Map/Set accounting)
  - `stage30_numeric_strings.rs`, `stage30_module_specifiers.rs`,
    `stage30_well_known_symbols.rs` (numeric coercion, UTF-16 module hooks, GC roots)
  - `stage32_with.rs` (sloppy `with`, `Symbol.unscopables`, closures, control flow)
  - `stage33_wrappers.rs` (Number/Boolean/Symbol wrapper objects and Symbol ToString)
  - `stage34_arrow_lexical.rs` (arrow lexical this/new.target/super/[[HomeObject]] capture,
    derived-constructor `this` TDZ before `super()`, `super()` single initialization,
    derived return semantics, class field/static block `new.target`, async/generator frames)
  - `stage34_weak_keys.rs` (WeakMap/WeakSet/WeakRef `CanBeHeldWeakly` keys for
    Object/Array/Function/NativeFn/HostObject/non-registered Symbol, registered
    Symbol/primitive rejection, constructor iterator protocol/close, generalized
    ephemeron/WeakRef GC, host tracing, cross-realm, stress GC)
  - `stage35_builtins_issue10.rs` (Issue #10 Date local=UTC methods, escape/unescape,
    String localeCompare/normalize/toLocale*/isWellFormed/toWellFormed, TypedArray
    from/of/lastIndexOf/toReversed/toSorted/with, Array.fromAsync, Object Annex B accessors)
  - `stage36_buffer_finalization.rs` (resizable/transferable ArrayBuffer, TypedArray/DataView
    detached/resizable bounds, SharedArrayBuffer grow/slice/views, structuredClone
    resizable/shared buffers, FinalizationRegistry validation/unregister/GC cleanup)
  - `stage37_issue13_elem.rs` (Issue #13 computed property access on String/Number/Boolean/
    Symbol/BigInt primitives: length/indices/out-of-range/methods/accessors, computed
    Symbol keys, primitive receivers, nullish TypeErrors, dot-access parity, stress GC)
  - `stage37_issue14_try_regs.rs` (Issue #14 sequential try/catch/finally temporary
    register release: 260 try/catch, 260 try/finally, 130 try/catch/finally, nested
    semantics, destructuring/closures, loops, fuel, dump-bc register stability)
  - `stage38_symbol_protocol.rs` (well-known Symbol descriptions, `@@toPrimitive`
    hint-ignoring behavior, explicit `String(Symbol())` vs implicit coercion TypeErrors,
    Node v22 differential expectations)
  - `stage39_issue16_class.rs` (Issue #16 `class extends Array` real Array exotic/
    prototype/species/`Array.of`/`Array.from`/methods/`Reflect.construct`, `class extends
    null` prototype/constructor/`super()` TypeError/derived chains, stress GC)
  - `stage39_issue17_compiler_regs.rs` (Issue #17 260 sequential for-of/for-in/switch
    compile with constant `max_regs`, nested loops/switch/try/finally/destructuring, long
    binary/logical/comma chains, async/generator and fuel semantics)
  - `stage39_issue18_compiler_perf.rs` (Issue #18 constant dedup with float bits/`-0`/
    NaN/atoms/BigInt, local lookup shadowing/scopes/captures, and a >2 MB synthetic
    function with 20k locals/320k references compiling fast and executing correctly)
  - `stage40_issue15_calls.rs` (Issue #15 100/120 nested calls, 150/180 method chains,
    evaluation order/`this`, optional chains, spread, `new`, exceptions, closures/async/
    generators, `arguments`, with-callable, stress GC)
  - `stage40_issue16_eval.rs` (Issue #16 direct eval block let/const/assignment, params/
    nested scopes/arguments/`this`, closures/upvalues/block scope, typeof/TDZ/errors,
    `with`/callable-this, indirect eval global, strict eval, returned functions/nested
    eval, spill path/wide slots, generators/async, stress GC)
  - `stage40_issue16_rest.rs` (Issue #16 computed-key object rest declarations/
    assignments/nesting/symbol/numeric keys, evaluation order/getters/Proxy sources,
    coercion/exception behavior under stress GC)
  Keep tests deterministic, fast, and isolated; do not rely on wall-clock timing or
  shared state.
- The deterministic fuzz-smoke test uses a fixed-seed xorshift generator and bounded fuel.
  If you extend its token pools or curated cases, keep it deterministic and fast (it runs
  under `cargo test --workspace --all-targets`), and avoid inputs that can overflow the
  parser/compiler stack in debug test threads.
- Test262 cases live under `crates/js_test262/tests/cases/` and use the supported
  frontmatter (`description`, `flags` such as `async`/`module`/`onlyStrict`/`raw`,
  `features`, `includes`, `negative` with phase `parse`/`resolution`/`runtime`). Files
  ending `_FIXTURE.js` are excluded from collection. When no `harness/` directory exists,
  the runner injects the built-in assertion prelude (`Test262Error`, `assert.sameValue`,
  `assert.notSameValue`, `assert.throws`) and `$262`/`$DONE`. Use `--filter`,
  `--skip-feature`, and `--limit` for focused runs. Update the `compliance_suite.rs`
  pass-count floor only when adding cases, never to hide a regression. The current floor
  is `passed >= 205` for 205 collected cases (214 `.js` / 9 fixtures).
  `crates/js_test262/tests/cli_exit_codes.rs` covers exit codes, JSON report writing,
  and `--help` behaviour.
- The official `tc39/test262` suite is run only as informational, non-blocking CI via
  `.github/workflows/test262-external.yml` (`workflow_dispatch` or weekly `schedule`,
  pinned commit `3bdf15a6e251c469fea90cc613486b84272785a7`). It sparse-checks out
  `harness` plus a few directories, runs tiny 100% directories and `--limit 30` smoke
  sets under `timeout 60s`, and never gates pull requests. Local probe results on the
  pinned commit (informational): targeted subsets before `with` were 2441/2448 (99.71%);
  after `with`, `with` 181/181, `addition` 48/48, `let` 145/145,
  `Promise/{all,allSettled,any,race}` each 100%, `for-await-of` 1234/1234, and
  `async-generator` **631/631 (100%)** including all 11 eval-filtered cases. Additional
  probes: `arrow-function` 341/348
  (97.99%; remaining syntax/eval/restricted-property pre-existing), `WeakMap` 107/141
  (75.89%; remaining upsert/metadata/newTarget/array accessor), `WeakSet` 77/85 (90.59%),
  `WeakRef` 23/29 (79.31%), and `this` 6/6. To run a subset locally:
  ```sh
  git clone --no-checkout --filter=blob:none --depth 1 https://github.com/tc39/test262.git /tmp/test262
  git -C /tmp/test262 fetch --depth 1 origin 3bdf15a6e251c469fea90cc613486b84272785a7
  git -C /tmp/test262 sparse-checkout init --cone
  git -C /tmp/test262 sparse-checkout set harness test/language/statements/throw
  git -C /tmp/test262 checkout --detach FETCH_HEAD
  timeout 60s cargo run -p js_test262 -- /tmp/test262/test/language/statements/throw --harness-dir /tmp/test262/harness
  ```
  The curated in-repo suite (`cargo run -p js_test262 -- crates/js_test262/tests/cases`)
  remains the required gate; do not add the full external suite to required CI.

## Benchmarks

`crates/js_vm/examples/bench.rs` measures representative workloads in-process with
`std::time::Instant` and validates each result. Keep output compact, avoid noisy logging,
and ensure `bench quick` stays fast enough for the release CI job. If you add a benchmark,
provide a `quick` reduced-iteration variant and keep the full run within a few seconds in
release mode.

## Commits and pull requests

- Use [Conventional Commits](https://www.conventionalcommits.org/) prefixes, for example
  `feat(vm): ...`, `fix(gc): ...`, `test(syntax): ...`, `docs: ...`, `chore(ci): ...`.
  This matches the existing history, which contains both English and Japanese messages;
  keep subjects concise and use English for new code, comments, and commit messages where
  practical.
- Keep each commit focused and reviewable. Do not mix unrelated refactors or formatting
  churn with behavior changes.
- Stage only the files you changed; do not use `git add -A` in a shared worktree.
- Do not commit `target/`, `result*`, `.direnv/`, or editor-specific files.
- In the pull request description, state the motivation, user-visible behavior changes,
  tests/checks run, and any known limitations or follow-up work.
- For security issues, follow [SECURITY.md](SECURITY.md) instead of opening a public
  exploit report.
- Documentation updates: keep `README.md`, `AGENTS.md`, and `docs/architecture.md`
  consistent when you change syntax, built-ins, limits, the C ABI, or GC behavior. Update
  `CHANGELOG.md` for user-facing changes and keep its known-limitations list (and
  `SECURITY.md`'s embedding guidance) in sync with actual gaps; avoid changelog entries
  for pure internal cleanup.

## Licensing

By contributing, you agree that your contributions are licensed under the project's dual
MIT OR Apache-2.0 license (see `LICENSE-MIT` and `LICENSE-APACHE`).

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
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo run -p js_vm --example browser_dom
cargo run -p js_test262 -- crates/js_test262/tests/cases
cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c
```

`include/js_engine.h` is the public C ABI header; keep its declarations, ownership, and
threading documentation in sync with `crates/js_ffi/src/lib.rs` and the C smoke check.
The workspace currently has 260 `#[test]` tests, and the curated Test262 suite collects
106 cases from 114 `.js` files (8 `_FIXTURE.js` helpers are excluded).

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
  `rt.format_value` or typed accessors.
- For GC-sensitive work, cover both normal and stress-GC modes
  (`rt.set_stress_gc(true)` or CLI `--stress-gc`), and check that native functions,
  symbols, realms, and weak collections behave correctly under incremental steps.
- Add regression tests for bug fixes and edge cases. Place VM integration tests in
  `crates/js_vm/tests/` using the `stageN_*.rs` naming convention (for example
  `stage20_limits.rs` covers fuel, heap, depth, and RegExp step limits,
  `stage21_async_generators.rs` covers async generators and `for await`,
  `stage22_test262_fixes.rs` covers Test262-driven fixes, and
  `stage23_issues_syntax.rs`/`stage23_issues_vm.rs` cover issue-fix regressions). Keep tests
  deterministic, fast, and isolated; do not rely on wall-clock timing or shared state.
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
  pass-count floor only when adding cases, never to hide a regression.
  `crates/js_test262/tests/cli_exit_codes.rs` covers exit codes, JSON report writing,
  and `--help` behaviour.
- The official `tc39/test262` suite is run only as informational, non-blocking CI via
  `.github/workflows/test262-external.yml` (`workflow_dispatch` or weekly `schedule`,
  pinned commit `3bdf15a6e251c469fea90cc613486b84272785a7`). It sparse-checks out
  `harness` plus a few directories, runs tiny 100% directories and `--limit 30` smoke
  sets under `timeout 60s`, and never gates pull requests. To run the same way locally:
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

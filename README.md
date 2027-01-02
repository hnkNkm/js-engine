# js-engine

軽量・軽快な自作ブラウザ向けの **完全スクラッチ・外部クレート依存ゼロ（Rust `std` のみ）** JavaScript エンジンです。

- エンジン本体（`js_common`, `js_syntax`, `js_bytecode`, `js_vm`, `js_cli`, `js_test262`）は `#![forbid(unsafe_code)]` を徹底し、`unsafe` は C ABI 層（`js_ffi`）のみに隔離しています。
- 64-bit NaN-boxing `JsValue`（`u32` Arena ID + 6B ASCII SSO）、12バイト `ObjectRecord` + `Shape` 遷移木 + **4-way Polymorphic Inline Cache (PIC)**、Thompson NFA / PikeVM + ステップ上限付きバックトラッカ `RegExp`（通常パターンは ReDoS 耐性、後方参照・後読み対応）、Write Barrier 付き **Incremental Tri-Color Mark & Sweep GC** を備えています。マークだけでなくスイープも `gc_step(work_budget)` で分割実行されます。
- `Promise` の capability / subclass / species、`then`/`finally`、全 static combinator、async generator / `for await...of`、`AsyncFromSyncIterator`、ループ本体の IteratorClose、`yield*` の引数転送、`for-let` の per-iteration binding、`await` をまたぐ open upvalue を実装しています。
- アロー関数の lexical `this`/`new.target`/`super`/`[[HomeObject]]` 捕捉、derived constructor の `this` TDZ（`super()` 前の参照は `ReferenceError`）、`super()` 単一初期化、derived return 意味論（object return 許可、primitive `TypeError`、未初期化 `undefined` `ReferenceError`）、class field/static block の `new.target` を実装しています。
- Issue #10 の不足ビルトイン（`Date` local=UTC の `getTimezoneOffset`/local `set*`/`setYear`/`toGMT*`/`toLocale*`、`escape`/`unescape`、`String` `localeCompare`/`normalize`/`toLocale*`/`isWellFormed`/`toWellFormed`、`TypedArray.from`/`of`/`lastIndexOf`/`toReversed`/`toSorted`/`with`、`Array.fromAsync`、`Object.prototype` Annex B accessors、resizable `ArrayBuffer`/`transfer*`、`SharedArrayBuffer`、`FinalizationRegistry`）と、Issue #12 の `WeakMap`/`WeakSet`/`WeakRef` 全 `CanBeHeldWeakly` キー・汎用 ephemeron/WeakRef GC・constructor iterator protocol を実装しています。
- Issue #13 の計算プロパティアクセス（String の `length`/正規インデックス/範囲外/メソッド・getter・lone サロゲート、Number/Boolean/Symbol/BigInt のプロトタイプメソッド・getter・計算 Symbol/well-known キーをドットアクセスと同等に解決）、Issue #14 の連続 `try`/`catch`/`finally` での一時レジスタ解放、および全13 well-known Symbol の仕様準拠 `description` と `Symbol.prototype[@@toPrimitive]`（hint を無視して symbol を返す）を実装しています。
- Issue #15 の深いネスト呼び出し/メソッドチェーン（wide spill slots + 反復駆動の spill compiler、`new`/spread/optional chain/評価順序/`this`/GC 保持、コンパイラ深さ上限 192・パーサ 128、ネスト呼び出し最大約 126・メソッドチェーン 300/1000）、Issue #16 の `class extends Array`/`extends null`・計算キー付き object rest・direct eval の lexical/parameter/upvalue/arguments/with 環境参照、Issue #17 の ForIn/ForOf/Switch 一時レジスタ解放・長い二項/論理/カンマ式の反復 lowering、Issue #18 の定数/ローカル索引ハッシュ化によるコンパイル O(N²) 解消を実装しています。

- `Number` / `Boolean` / `Symbol` のプリミティブラッパーオブジェクト（`new Number` / `new Boolean` / `Object(Symbol())`、prototype メソッド、`@@toPrimitive`（hint を無視して symbol を返す）、内部スロット隠蔽、JSON/`structuredClone`/GC 対応）を備え、暗黙の Symbol ラッパー ToString は `TypeError` を投げます。
- Unicode 18.0.0 の完全な `ID_Start` / `ID_Continue` テーブル、Unicode プロパティエスケープ（General_Category / Script / Script_Extensions / binary properties）、`v` フラグの集合演算・ネストクラス・`\q{...}`・予約句読点・case folding、`RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]`、species split を実装しています。
- 文字列・JSON・`Array.prototype.join`・RegExp・UTF-16 モジュールローダーフックは lone UTF-16 サロゲートをコード単位で保持します。`Runtime::format_value` / `read_string_value` は表示用の lossy ビューであり、正確な単位が必要な場合は `js_string_utf16` / `Runtime::read_string_units` を使います。
- `Promise` の settler / コンビネータ状態 / `finally` ラッパーや `Function.prototype.bind` の bound 関数などの **native 関数エントリ**、および通常の `Symbol()` は GC 管理対象です（well-known symbol 全てと `Symbol.for` レジストリは永続ルート）。到達可能なオブジェクトのプロパティキーとして使われる symbol も shape 経由でマークされます。
- `Runtime::destroy_realm(realm)` で非デフォルト Realm（タブ / iframe 相当）を破棄できます。グローバルのレキシカル環境・モジュールキャッシュ・Promise 拒否トラッカーをクリアし、その Realm のプロトタイプ / グローバル / native 関数 / symbol を GC ルートから外して回収可能にします。破棄済みスロットは `create_realm()` が再利用し、デフォルト Realm (`RealmId(0)`) は破棄できません。破棄時にその Realm の待機中マイクロタスクは破棄され、予約済みホストタスクは `HostHooks::cancel_task` でキャンセルされます。
- `HostObject` は従来の `get_prop`/`set_prop` に加えて symbol キー・ownKeys・プロパティディスクリプタ（data/accessor、enumerable/writable/configurable）・define/delete/has・拡張性・callable/constructable・`freeze`/`seal`/`is_frozen`/`is_sealed` をデフォルト実装付きで備えています。`HostFunction` で `FnMut` をラップした状態付き呼び出し可能ホストオブジェクトを簡単に作れます（`with_trace` で保持する `JsValue` を GC トレース）。
- `HostHooks` には UTF-16 指定子を保持する `load_module_utf16` / `resolve_module_utf16`（既定では既存の `&str` フックへ lossy 変換して委譲）を追加しました。`MicrotaskQueue` は発生元の `RealmId` でタグ付けされ、`drain_microtasks(realm)` はその Realm のジョブだけを FIFO で実行します。
- 形状 (`ShapeTree`)、コンパイル済み bytecode proto と IC フィードバック、`AtomTable` は依然として単調増加する非 GC メタデータです（詳細は [docs/architecture.md](docs/architecture.md) を参照）。
- リソース制限: fuel（`max_fuel == 0` で無効化、それでも中断フラグ/`check_interrupt` はポーリング）、`max_heap_objects`、近似 `max_heap_bytes`（Map/Set payload を含む）、`max_call_stack_depth`、パーサ/コンパイラ/JSON/clone のネスト上限、単一割り当て 512 MiB 上限を実装しています（詳細は [docs/architecture.md](docs/architecture.md) §6.3 / §7.1）。
- 詳細は [docs/architecture.md](docs/architecture.md) を参照してください。関連ドキュメント: [CHANGELOG.md](CHANGELOG.md), [SECURITY.md](SECURITY.md), [CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md), [include/js_engine.h](include/js_engine.h), [crates/js_vm/examples/bench.rs](crates/js_vm/examples/bench.rs), [crates/js_vm/tests/stage16_fuzz_smoke.rs](crates/js_vm/tests/stage16_fuzz_smoke.rs), [crates/js_test262/tests/cli_exit_codes.rs](crates/js_test262/tests/cli_exit_codes.rs)。

---

## ワークスペース構成

| クレート | 役割 |
| :--- | :--- |
| `js_common` | `Span`, `AtomTable`, Latin-1 / UTF-16 文字列ユーティリティ |
| `js_syntax` | Lexer (ASI / Template / RegExp), `AstArena`, ES6+ / ESM Parser, Unicode 18.0.0 ID テーブル |
| `js_bytecode` | 32bit固定長レジスタ命令セット, スコープ/TDZ/Upvalue/ESMコンパイラ, 逆アセンブラ |
| `js_vm` | VM本体, Heap/GC, Built-ins, Unicode property tables, リソース制限, `Runtime`/`Realm`/`HostObject` Embedder API |
| `js_ffi` | 他言語製ブラウザ向け C ABI (`rlib` / `staticlib` / `cdylib`) |
| `js_cli` | スタンドアロン CLI / REPL (`--module`, `--dump-bc`, `--stress-gc`, `--gc-stats`, `--max-fuel`) |
| `js_test262` | 外部依存ゼロの ECMAScript Test262 互換テストランナー & 同梱準拠スイート (205 collected / 214 `.js` / 9 `_FIXTURE.js`) |

ワークスペースの Rust テストは全 **464 件**（`#[test]`）です。内訳は `js_common` 14、`js_syntax` 42、`js_bytecode` 10、`js_vm` 360、`js_cli` 14、`js_ffi` 10、`js_test262` 14 です。

---

## Rust 製ブラウザへの組み込み方

`js_vm` クレートをブラウザ側の `Cargo.toml` に追加するだけで、`AtomId` や `HostObject` などの必要な型がすべて利用できます。

```toml
[dependencies]
js_vm = { git = "https://github.com/hnkNkm/js-engine.git", branch = "main" }
```

手元でエンジンとブラウザを同時編集する場合は、ブラウザ側の `.cargo/config.toml` または `Cargo.toml` でローカルパスへパッチできます。

```toml
[patch."https://github.com/hnkNkm/js-engine.git"]
js_vm = { path = "../js-engine/crates/js_vm" }
```

### 最小の組み込み例（完全な例は [browser_dom.rs](crates/js_vm/examples/browser_dom.rs)）

```rust
use std::cell::RefCell;
use std::rc::Rc;
use js_vm::{AtomId, HostObject, JsValue, RealmId, Runtime, StdoutHostHooks, TraceSink, VmError};

struct MyElement {
    tag: String,
    onclick: JsValue,
}

impl HostObject for MyElement {
    fn type_name(&self) -> &str { "Element" }

    fn get_prop(&self, rt: &mut Runtime, _realm: RealmId, key: AtomId) -> Result<Option<JsValue>, VmError> {
        match rt.atoms.get(key) {
            "tagName" => Ok(Some(rt.alloc_string_value(&self.tag))),
            "onclick" => Ok(Some(self.onclick)),
            _ => Ok(None),
        }
    }

    fn set_prop(&mut self, rt: &mut Runtime, _realm: RealmId, key: AtomId, value: JsValue) -> Result<bool, VmError> {
        if rt.atoms.get(key) == "onclick" {
            self.onclick = value;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        tracer.mark_value(self.onclick);
    }
}

fn run() -> Result<(), VmError> {
    let mut rt = Runtime::new(Box::new(StdoutHostHooks));
    let realm = rt.default_realm();
    let el = Rc::new(RefCell::new(MyElement { tag: "DIV".into(), onclick: JsValue::UNDEFINED }));
    let el_val = rt.alloc_shared_host_object(Rc::clone(&el));
    rt.set_global_str(realm, "el", el_val);

    rt.eval_script(realm, "el.onclick = () => console.log(el.tagName);", false)?;
    rt.drain_microtasks(realm)?; // Promise / async-await ジョブ消化
    rt.gc_step(16);              // フレーム間のインクリメンタル GC
    Ok(())
}
```

複数タブ / iframe を扱う場合は `let realm = rt.create_realm();` で作成し、不要になったら `rt.destroy_realm(realm)` で破棄します。破棄後は `rt.is_realm_alive(realm)` が `false` を返し、`get_global` は `undefined`、`eval_script` / `eval_module` / `drain_microtasks` はエラーを返します。破棄済みスロットは再利用されるため `Runtime::realms` は増え続けません。

### 拡張 Embedder API（HostObject / HostFunction / HostHooks / マイクロタスク）

- **`HostObject`**: 旧来の `get_prop(AtomId)` / `set_prop(AtomId, JsValue)` は互換のまま残り、既定実装が `get_prop_key(PropKey)` / `set_prop_key(PropKey, JsValue)` に転送します。ホストは `own_keys`、`get_own_property_descriptor`、`define_own_property`、`delete_own_property`、`has_property`、`is_extensible`/`prevent_extensions`、`freeze`/`seal`/`is_frozen`/`is_sealed` を実装できます。`HostPropertyDescriptor::data(value)` / `accessor(get, set)` と `.writable(...)` / `.enumerable(...)` / `.configurable(...)` ビルダーを提供し、既定の data ディスクリプタは writable/enumerable/configurable が `true` です。`own_keys` に含まれる数値文字列キー・symbol キーは `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`Object.assign`/`JSON.stringify`/`for...in`/スプレッドで利用され、`\0` で始まる内部アトムは自動的に隠蔽されます。
- **呼び出し可能ホストオブジェクト**: `is_callable` / `call` と `is_constructor` / `construct` を実装すると `typeof fn === "function"`、`Function.prototype.{call,apply,bind,toString}`、`new`、`Reflect.construct`、`instanceof` が動作します。内部 `[[Prototype]]` を返さない呼び出し可能ホストは Realm の `Function.prototype` を継承します。コンストラクタの `.prototype` は `get_prop_key`/descriptor で公開できます。
- **`HostFunction`**: `HostFunction::new("name", |rt, realm, this, args| ...)` に `with_trace(|sink| ...)` と任意の `with_constructor(...)` / `with_constructor_prototype(proto)` を組み合わせた簡易ラッパーです。状態は `Rc<RefCell<...>>` などでコールバックとトレースフックに共有し、保持する `JsValue` を `sink.mark_value(...)` で必ずマークしてください。
- **`HostHooks`**: `console_log`, `now_millis`, `load_module`, `resolve_module`, `load_module_utf16`, `resolve_module_utf16`, `check_interrupt`, `as_any_mut`, `on_unhandled_rejection(realm, promise, reason, handled)`, `schedule_task(realm, callback) -> Result<u64, VmError>`, `cancel_task(realm, id)` を注入できます。UTF-16 フックの既定実装は既存の `&str` フックへ lossy 変換して委譲します。`on_unhandled_rejection` は既存の JS 拒否トラッカーと併用して呼ばれます。`schedule_task`/`cancel_task` は予約タスクIDを返す/取り消し、`Runtime::schedule_task` / `cancel_task` はコールバックを GC ルートとして保持します。JS 側の `setTimeout(callback, delay)` / `clearTimeout(id)` はこれらのフックへ委譲します（`delay` はエンジンでは解釈しません。タイマー実行はホストの責務です）。
- **Realm ごとのマイクロタスク**: Promise 反応は `PromiseRecord.realm`、async 再開は `SuspendedAsyncFrame.realm`、`queueMicrotask` は呼び出し元 Realm でキューに入ります。`drain_microtasks(realm)` は該当 Realm のジョブだけを FIFO で実行し、他 Realm のジョブは残します。`has_pending_microtasks()` は全体、`has_pending_microtasks_for(realm)` は Realm 単位の判定です。`browser_dom.rs` に callable host object・`own_keys`・`HostFunction` の実例があります。
- **制約**: ホストオブジェクトは `Proxy` の target にはなれず、`structuredClone` はホストオブジェクトを `TypeError` で拒否します。保持する `JsValue` は `HostObject::trace(&self, &mut dyn TraceSink)`（`HostFunction::with_trace` も同様）で必ずマークしてください。`HostObject::freeze`/`seal` の既定実装は own descriptor と `prevent_extensions` に基づいて動作します。

---

## C ABI (`js_ffi` / `include/js_engine.h`)

`js_ffi` は `rlib` / `staticlib` / `cdylib` を提供し、`include/js_engine.h` に C ABI（全17関数）を定義しています。ランタイムはスレッド単位（単一スレッド）で、実行中の割り込みのみ `js_runtime_interrupt` / `js_runtime_clear_interrupt` を別スレッドから呼べます。

- 基本: `js_runtime_new` / `js_runtime_free`（所有権は呼び出し側）、`js_engine_abi_version`、`js_runtime_last_error` / `js_runtime_clear_error`。
- 評価: `js_runtime_eval_int32`、`js_runtime_eval_to_utf8`（結果を UTF-8 バッファへ、マイクロタスク消化込み）、`js_runtime_eval_module_utf8`（インラインソースのみ。デフォルト `StdoutHostHooks` はローダー未設定。評価後にマイクロタスクをドレインしてから module namespace を UTF-8 でフォーマットして返す。top-level `await` はそのドレインで進む範囲まで再開され、残ったジョブは `js_runtime_drain_microtasks` で別途消化できる）。
- 制御・制限: `js_runtime_drain_microtasks`、`js_runtime_has_pending_microtasks`、`js_runtime_gc_step`、`js_runtime_set_max_heap_objects`、`js_runtime_set_max_heap_bytes`、`js_runtime_set_max_call_stack_depth`、`js_runtime_set_max_fuel`、`js_runtime_interrupt`、`js_runtime_clear_interrupt`。
- ステータス: `JS_OK (0)`, `JS_ERR_INVALID_ARG (-1)`, `JS_ERR_JS_ERROR (-2)`, `JS_ERR_NOT_NUMERIC (-3)`, `JS_ERR_BUFFER_TOO_SMALL (-4)`, `JS_ERR_PANIC (-5)`。詳細は `js_runtime_last_error` で取得できます。

C ヘッダの構文チェックは CI で `cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c` を実行して検証します。

---

## 開発・テスト・実行

```sh
# 開発シェル（Nix Flake）
nix develop

# フォーマット・全テスト・Clippy・DOM組み込みサンプル
cargo fmt --all -- --check
cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude crates/js_ffi/tests/c_smoke.c
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p js_vm --example browser_dom
cargo run -p js_test262 -- crates/js_test262/tests/cases

# リリース確認（release-check 相当）とベンチマーク
cargo test --release --workspace --all-targets
cargo run --release -p js_vm --example bench quick
cargo run --release -p js_vm --example bench
cargo build --release -p js_cli

# CLI 実行
nix build
./result/bin/js_cli --gc-stats -e 'console.log([1, 2, 3].map(x => x * 2).join(","))'
./result/bin/js_cli --dump-bc -e 'const add = (a, b) => a + b; add(20, 22)'
./result/bin/js_cli path/to/entry.mjs

# Test262 ランナー実行（リポジトリ同梱の準拠スイート、または tc39/test262 を指定）
cargo test -p js_test262 --test compliance_suite
cargo run -p js_test262 -- crates/js_test262/tests/cases
cargo run -p js_test262 -- /path/to/test262/test/language/statements --limit 500
cargo run -p js_test262 -- /path/to/test262/test --skip-feature BigInt --json report.json
```

終了コード: 0 = 成功（skip・`--help` を含む）、1 = 失敗・クラッシュ・タイムアウト・存在しないパス・JSON 書き込み失敗、2 = 引数エラー。同梱スイートは `.js` 全体214件のうち `_FIXTURE.js` 9件を除いた205件を収集し、`compliance_suite` は `passed >= 205` を要求します。ワークスペースの Rust テストは全464件（`#[test]`）です。

テストファイルは `crates/js_vm/tests/` の `integration.rs` + `stage1.rs`〜`stage38_symbol_protocol.rs` + `stage39_issue16_class.rs`/`stage39_issue17_compiler_regs.rs`/`stage39_issue18_compiler_perf.rs` + `stage40_issue15_calls.rs`/`stage40_issue16_eval.rs`/`stage40_issue16_rest.rs`（63ファイル、359 integration tests + `vm.rs` の1 inline test = `js_vm` 360 tests）に加え、`crates/js_syntax/tests/{parse_validation.rs,unicode_identifiers.rs}`、`crates/js_cli/tests/cli.rs`、`crates/js_ffi/src/lib.rs`、`crates/js_test262/tests/{compliance_suite.rs,cli_exit_codes.rs}` で構成されます。最近の追加分は `stage24_async_semantics.rs`、`stage25_string_surrogates.rs`、`stage26_promise_capability.rs`、`stage26_regexp_protocol.rs`、`stage27_issue7_descriptors.rs`、`stage27_issue8_array_literal.rs`、`stage28_issue9_regex_header.rs`、`stage29_{function_prototype,proxy_enumeration,host_freeze,module_namespace,heap_accounting}.rs`、`stage30_{string_vm_paths,numeric_strings,module_specifiers,well_known_symbols,regexp_utf16,regexp_lastindex}.rs`、`stage31_{conformance,json_string_edges}.rs`、`stage32_{with,small_edges}.rs`、`stage33_wrappers.rs`、`stage34_{arrow_lexical,weak_keys}.rs`、`stage35_builtins_issue10.rs`、`stage36_buffer_finalization.rs`、`stage37_issue13_elem.rs`、`stage37_issue14_try_regs.rs`、`stage38_symbol_protocol.rs`、`stage39_issue16_class.rs`、`stage39_issue17_compiler_regs.rs`、`stage39_issue18_compiler_perf.rs`、`stage40_issue15_calls.rs`、`stage40_issue16_eval.rs`、`stage40_issue16_rest.rs` です。

### 外部 Test262（情報提供・非ブロッキング）

リポジトリ同梱の curated スイート（205 collected）は `.github/workflows/ci.yml` が実行する必須の CI ゲートです。一方、公式 `tc39/test262` 全体の実行は情報提供として別ワークフロー `test262-external`（`.github/workflows/test262-external.yml`）で行います。

- トリガーは手動の `workflow_dispatch` と週次の `schedule`（月曜 04:00 UTC）のみで、`pull_request` / `push` では実行されません。ジョブは `continue-on-error: true` のため通常 CI をブロックしません。
- 固定コミット `3bdf15a6e251c469fea90cc613486b84272785a7` を sparse checkout し、100% 通過する小規模ディレクトリ（`test/language/statements/throw`, `test/built-ins/Object/internals`, `test/language/expressions/this`, `test/language/statements/expression`, `test/language/statements/empty`）と `--limit 30` の限定スモーク（`async-generator`, `for-await-of`, `Promise`, `let`, `addition`）のみを外部 `timeout 60s` 付きで実行します。フルスイートは実行せず、公式 Test262 全体の準拠を主張するものではありません（既知のハーネス非互換・制限は [docs/architecture.md](docs/architecture.md) §9 を参照）。
- ローカルプローブ（参考値、固定コミット）: `with` 追加前の対象サブセットは 2441/2448（99.71%）、`with` 追加後は `with` 181/181、`addition` 48/48、`let` 145/145、`Promise/{all,allSettled,any,race}` 各 100%、`for-await-of` 1234/1234、`async-generator` **631/631（100%）**（eval 関連 11/11 を含む）でした。追加プローブでは `arrow-function` 341/348（97.99%、残りは既存の syntax/eval/restricted-property 制約）、`WeakMap` 107/141（75.89%、残りは upsert proposal/metadata/newTarget/array accessor）、`WeakSet` 77/85（90.59%）、`WeakRef` 23/29（79.31%）、`this` 6/6 でした。公式スイートは情報提供・非ブロッキングであり、完全準拠を主張しません。
- ローカルで同様に実行する例:

```sh
git clone --no-checkout --filter=blob:none --depth 1 https://github.com/tc39/test262.git /tmp/test262
git -C /tmp/test262 fetch --depth 1 origin 3bdf15a6e251c469fea90cc613486b84272785a7
git -C /tmp/test262 sparse-checkout init --cone
git -C /tmp/test262 sparse-checkout set harness test/language/statements/throw
git -C /tmp/test262 checkout --detach FETCH_HEAD

timeout 60s cargo run -p js_test262 -- /tmp/test262/test/language/statements/throw --harness-dir /tmp/test262/harness
timeout 60s cargo run -p js_test262 -- /tmp/test262/test/language/expressions/async-generator --harness-dir /tmp/test262/harness --limit 30
```

---

## ECMAScript 対応状況マトリクス

| カテゴリ | 対応状況 |
| :--- | :--- |
| 非同期ジェネレータ | `async function*` (宣言/式・オブジェクト/クラスの async generator メソッド), Promise を返す `next`/`return`/`throw`, FIFO キューによる並行リクエスト処理, `Symbol.asyncIterator` が自身を返す, `[object AsyncGenerator]` タグ, 本体の `await`/`yield` (yield はオペランド/thenable を await、reject 時は throw を注入), `yield*` の sync/async 委譲と `next`/`throw`/`return` 引数転送, ループ本体 abrupt 終了時の IteratorClose と `finally` 順序, suspended-yield `return(v)` での pending `finally` 実行、呼び出し時の同期パラメータ評価/TDZ/`length`、`AsyncFromSyncIterator` の throw/return 転送と close-on-rejection、`await`/yield をまたぐ open upvalue の保存・復元 |
| `for await...of` | async 関数/generator と module top-level await で利用可能。`Symbol.asyncIterator` を優先し、なければ sync `Symbol.iterator` にフォールバックし `AsyncFromSyncIterator` 経由で await。next 結果オブジェクトと value の await、sync/async ループ本体 abrupt 終了時の IteratorClose、for-let per-iteration freshness、tick 順序を実装。sync 文脈・`for await...in`・classic `for await (;;)` は `SyntaxError` |
| 構文・制御フロー | `let`/`const`/`var` (TDZ), `if`/`switch`/`while`/`do-while`/`for`/`for-in`/`for-of`, ラベル付き文 (`label:`・`break`/`continue` 時の `finally` 実行対応), `try`/`catch`/`finally`, テンプレート / タグ付きテンプレート (`String.raw`・frozen `raw`), `?.`, `??`, 論理代入 (`&&=`/`\|\|=`/`??=`), 分割代入 (宣言・代入式・ホール・デフォルト・Rest; 計算キー付き object rest は `ToPropertyKey` + `CopyProps` 除外キー配列で宣言/代入/ネスト/symbol/numeric/getter/Proxy 意味論を保持), デフォルト/Rest/Spread, `arguments` (アロー関数継承含む), strict mode (`"use strict"`・モジュール/クラス常時 strict・early error・strict `this`/代入/`delete`・script/module パース文脈検証), strict/redeclaration のパース early error とスコープ検証, sloppy-mode `with` (`Symbol.unscopables`・クロージャ・制御フロー対応、strict/不正本体は早期エラー), Unicode 18.0.0 の完全な `ID_Start`/`ID_Continue` と識別子エスケープ, 先頭/末尾ドット小数リテラル (`.5`/`.5624`/`.01`・指数形式・`1.`/`1.e2`・`1..toString()`; `a.5`/`1.toString()` は `SyntaxError`), `if`/`for`/`while` ヘッダ直後の RegExp リテラル (空 `for` ヘッダ含む) と除算の区別, 大規模/ネスト配列リテラルのレジスタ fallback, `for-in` の分割代入 (宣言・代入パターン、per-iteration lexical scope、`var` hoisting), ForIn/ForOf/Switch の一時レジスタ解放、長い二項/論理/カンマ式チェーンの反復 lowering |
| 関数・非同期・ジェネレータ | アロー関数（lexical `this`/`new.target`/`super`/`[[HomeObject]]` を定義フレームから捕捉し、ネスト/エスケープ/class field/static block/async/generator フレームでも保持）, クロージャ (Upvalue), `Function.prototype.{call,apply,bind,toString}`, `Function` コンストラクタ, direct eval（`CallEval*` opcode + `EvalSite` metadata で呼び出し元の lexical/parameter/upvalue/arguments/with 環境を参照し、TDZ/const/strict/closures/GC を保持。indirect eval はグローバル環境）, function kind ごとの `prototype`/constructability/length/name metadata (`new`/`Reflect.construct`/`instanceof`/bound 関数対応), `Promise` (thenable 解決手順・`finally`・`all`/`allSettled`/`any`/`race`/`withResolvers`/`try`・NewPromiseCapability・`Symbol.species`・subclass/custom capability), `async-await` + Realm ごとの `MicrotaskQueue`, `queueMicrotask`, ホスト駆動 `setTimeout`/`clearTimeout`（`HostHooks::schedule_task` 委譲・delay は助言的）, Generators (`function*`, `*method()`, `yield`, `yield*`, `.next(v)`/`.return(v)`/`.throw(e)`, pending `finally`, 同期パラメータ評価/TDZ/`length`), `Array.fromAsync`, 深いネスト呼び出し/メソッドチェーン（wide spill slots + 反復 spill compiler driver、`new`/spread/optional/評価順序/`this`/GC 保持） |
| クラス・モジュール | `class`/`extends`/`super`/`static`, `static { ... }` 初期化ブロック, public / static / `#private` フィールド・メソッド・getter/setter, `#field in obj`, class field/static block の `new.target` (undefined、アローは捕捉), derived constructor の `this` TDZ (`super()` 前の `this`/`super.prop`/アロー参照は `ReferenceError`、`super()` 成功で共有セル更新)、`super()` 単一初期化 (2回目は super 実行後 `ReferenceError`)、derived return 意味論 (object は許可、primitive は `TypeError`、未初期化 `undefined` は `ReferenceError`)、`class extends Array`（実 Array exotic、subclass prototype/species、`Array.of`/`Array.from`/Array メソッド）、`class extends null`（`prototype.__proto__ = null`、constructor の `Function.prototype` チェーン、`super()` は `TypeError`）、`in`/`Reflect.has` の Function/NativeFn 対応 (backing object・own properties・`Function.prototype` チェーン; アロー関数・メソッド・async 非ジェネレータは own `prototype` なし; primitive は `TypeError`), class static setter はコンストラクタ関数を `this` に受け取る (`SetProp`/`SetElem`/`Reflect.set`/`Object.defineProperty`/`super`), ES Modules (`import`/`export`, live bindings, 名前付き再エクスポート/`export *`/`export * as`, 予約語・エスケープ済みキーワード・文字列リテラルの export/import 名, 不変 namespace (`Symbol.toStringTag = "Module"`・非拡張・TDZ対応・UTF-16 コード単位でソートされた own keys・`writable: true`/`enumerable: true`/`configurable: false` descriptor), 循環参照・キャッシュ・循環 re-export/star 解決, 動的 `import()`, `import.meta`, top-level `await`, UTF-16 module loader/resolver hooks `load_module_utf16`/`resolve_module_utf16`) |
| 型・値 | IEEE 754 `Number`, 任意精度 `BigInt` (`+ - * / % ** ~ & \| ^ << >>`, `asIntN`/`asUintN`), 3階層 `String` (6B SSO / Atom / Latin-1 & UTF-16)、lone UTF-16 サロゲートをリテラル/テンプレート/全 String メソッド (search/trim/case/pad/repeat/split/replace/replaceAll/iterator/`String.raw` 等)・VM パス (spread/`Array.from`/indexing/own descriptors/object spread/rest/property keys/ToNumber)・`JSON.parse`/`stringify`・`Array.prototype.join`・RegExp 入力/キャプチャ/`source`・UTF-16 module specifier hooks で正確に保持, 計算プロパティアクセス (`expr[key]`) は String の `length`/正規インデックス/範囲外/メソッド・getter・lone サロゲート、Number/Boolean/Symbol/BigInt のプロトタイプメソッド・getter、計算 Symbol/well-known キーをドットアクセスと同等に解決 (プリミティブ receiver 保持、nullish は `TypeError`), `Object(primitive)` と `Number`/`Boolean`/`Symbol` ラッパーオブジェクト (call/construct の区別、prototype メソッド、receiver 検証、`@@toPrimitive`、内部スロット隠蔽、JSON/`structuredClone`/GC 対応、暗黙 Symbol ToString の `TypeError`), 数値文字列 coercion (`"2"*3` 等の算術/ビット/単項演算), `Symbol` (全13 well-known symbol の仕様準拠 `description`/`toString`/`String()`/wrapper accessor、`@@iterator`, `@@asyncIterator`, `@@toStringTag`, `@@toPrimitive` (hint を無視して symbol を返す), `@@hasInstance`, `@@isConcatSpreadable`, `Symbol.for`/`Symbol.keyFor`) |
| 標準組み込み | `Object` (`keys`/`values`/`entries`/`fromEntries`/`groupBy`/`assign`/`defineProperty`/`defineProperties`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`seal`/`freeze`/`preventExtensions`/`hasOwn`; Annex B `__defineGetter__`/`__defineSetter__`/`__lookupGetter__`/`__lookupSetter__`; Array/String の own descriptor と canonical index、HostObject freeze/seal 対応), `Array` (ES2023 非破壊メソッド・`flatMap`・`findLast`/`findLastIndex`・`copyWithin`・iterator・`toLocaleString`・array-like 汎用呼び出し・UTF-16 exact `join`・名前付きプロパティ/`freeze`; `Array.fromAsync` は async/sync iterable・array-like・mapfn・iterator close 対応; `Array[Symbol.species]`/subclass species、`Array.of`/`Array.from` の receiver constructor、`Reflect.construct(Array, ..., newTarget)`、real Array exotic を継承する subclass), `String` (`raw`/`fromCodePoint`/`matchAll`/関数 replacer/ラッパー receiver 検証/UTF-16 保持、`localeCompare`、`normalize` (identity)、`toLocaleLowerCase`/`toLocaleUpperCase`、`isWellFormed`/`toWellFormed`), `Number` (`isSafeInteger`/`toExponential`/`toPrecision`/`toLocaleString`/定数群/ラッパー), `Boolean` (ラッパー), `Math`, `Date` (UTC/local=UTC、`getTimezoneOffset` は有効日付で 0、local `set*`/`setYear`、`toGMTString`、`toLocaleDateString`/`toLocaleTimeString`), `encodeURI`/`decodeURI` 系と Annex B `escape`/`unescape`, `JSON` (UTF-16 exact stringify/parse・replacer property list・toJSON・gap clamp・wrapper unboxing), `RegExp` (PikeVM・ステップ上限付きバックトラッカ・先/後読み・数値/名前付き後方参照・名前付きキャプチャ/`groups`・`d` `indices`・`g`/`i`/`m`/`s`/`y`/`d`/`u`/`v`・UTF-16 code-unit 入力/キャプチャ・`RegExp.source` の生コンストラクタソース保持・Unicode 18.0.0 完全 property escapes (General_Category/Script/Script_Extensions/binary incl. `Bidi_Mirrored`)・`v` mode の集合演算/ネストクラス/`\q{...}`/予約句読点/case folding・`RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]`・species split) |
| コレクション・メタ・バイナリ・Web基盤 | `Map` (`groupBy` 含む)/`Set` (ES2025 set メソッド)・Map/Set payload の heap accounting、`WeakMap`/`WeakSet`/`WeakRef` (`CanBeHeldWeakly`: Object/Array/Function/NativeFn/HostObject/非登録 Symbol、`Symbol.for`/primitive は `TypeError`、get/has/delete 非キー挙動、constructor iterator protocol/close、全アリーナ対応 ephemeron/WeakRef GC)、`FinalizationRegistry` (`register`/`unregister`、`CanBeHeldWeakly` target/token、GC 駆動 cleanup をマイクロタスクで実行)、`Proxy` (`revocable` 含む・全trapと不変条件検証・`Reflect` 転送・`Object.keys`/`values`/`entries`/`getOwnProperty*`/`assign`/`JSON.stringify`/`for...in`/オブジェクトスプレッドの Proxy trap 対応) / `Reflect`, resizable `ArrayBuffer` (`maxByteLength`/`resizable`/`detached`/`resize`/`transfer`/`transferToFixedLength`), growable/fixed `SharedArrayBuffer` (`grow`/`slice`/views、単一ランタイム、Atomics/cross-thread なし), 全11種 `TypedArray` (`from`/`of`/`lastIndexOf`/`toReversed`/`toSorted`/`with`、detached/resizable bounds), `DataView` (BE/LE、detached/resizable bounds), `structuredClone` (循環参照・resizable/shared buffer 対応・`transfer` は ArrayBuffer のみで元バッファ切断・SharedArrayBuffer はコピー・Errorの`stack`/`cause`保持・Number/Boolean/String/BigInt/Symbol wrapper 対応、関数/symbol/WeakMap/WeakSet/WeakRef/FinalizationRegistry/Promise/Generator/Proxy/HtmlDda/ホストオブジェクトを拒否) |

### 既知の制約

- **Direct eval**: direct eval は呼び出し元の lexical/parameter/upvalue/arguments/with 環境を参照し、TDZ/const/strict/closures/GC を保持します（indirect eval はグローバル環境のまま）。残るギャップは、non-strict direct eval の `var`/function 宣言が呼び出し元の var/parameter 環境へ漏れず/更新せず eval ローカルに留まることと、eval ソース内の文脈依存 `new.target`/`super` が未対応（`SyntaxError`）であることです。
- **表示用文字列と lossy ビュー**: `Runtime::format_value` / `read_string_value` は表示用の lossy UTF-8 ビューであり、lone サロゲートは置換され得ます。正確なコード単位が必要な場合は `js_string_utf16` / `Runtime::read_string_units` を使用します。`Array.prototype.sort` のデフォルト文字列比較など一部の内部比較もこの表示ビューを経由します。
- **Array の属性モデル**: 配列要素は compact な `elements` ベクタと単一の `frozen` フラグで管理され、per-index の writable/enumerable/configurable 属性を独立には保持しません。1つのインデックスを非 writable/非 configurable に定義すると配列全体が frozen 扱いになります。また `new Array(n).fill(undefined)` は穴を present プロパティに変換せず hole のまま残ります（`fill(0)` など non-undefined 値は dense になります）。
- **RegExp の残差**: 大文字小文字の無視は Rust の `to_lowercase` による simple case folding で、Unicode の完全な CaseFolding（multi-character folding や全例外）ではありません。`RegExp.prototype[Symbol.split]` の非組み込み regexp-like オブジェクト向け generic fallback は `exec` を呼びますが、コード単位ステッピング/フラグ処理が簡略化されています。`new RegExp(lone).source` の raw ソース保持は修正済みです。
- **Promise / 関数**: native ビルトイン関数は個別に Realm タグを持たず、cross-realm の Promise コンストラクタ呼び出しは呼び出し元 Realm をタグに使います。`Promise.prototype.then` は実際の engine Promise exotic を要求し、任意の thenable/オブジェクト receiver では動作しません。
- **Date / String / Intl**: エンジンのローカルタイムは UTC 固定で、`Date.prototype.getTimezoneOffset()` は有効日付で 0 を返し、local `set*`/`setYear` は UTC 基準で計算します。`toLocaleDateString`/`toLocaleTimeString` は `toDateString`/`toTimeString` の別名で、タイムゾーン/ロケール/Intl はありません。`String.prototype.normalize` は NFC/NFD/NFKC/NFKD を検証しますが正規化テーブルを持たないため identity です。`localeCompare` は locale/options を無視して UTF-16 コード単位比較を行い、`toLocaleLowerCase`/`toLocaleUpperCase` は locale を無視して通常の case 変換と同一です。
- **SharedArrayBuffer / Weak collections / FinalizationRegistry**: `SharedArrayBuffer` は単一 `Runtime` 内の固定/growable バッファ・views・`slice`/`grow` のみで、`Atomics` や cross-thread 共有メモリはありません。`structuredClone` は `SharedArrayBuffer` をコピーし、transfer は `TypeError` です。`WeakMap`/`WeakSet` は proposal の upsert メソッド（`getOrInsert`/`getOrInsertComputed` 等）や一部 metadata/newTarget/array-accessor 挙動が未実装です。`FinalizationRegistry` の cleanup は GC の weak pruning 時に登録を除去してマイクロタスクへ積む近似実装で、実行タイミングは保証されず、held value は cleanup 実行まで保持されます。
- **Buffer view の detached 契約**: `ArrayBuffer.transfer*`/detach 後、TypedArray の length/byteLength/byteOffset は 0、DataView の `byteLength`/`byteOffset` getter は既存契約として 0 を返しますが、TypedArray/DataView のメソッドは `TypeError` を投げます。
- **Proxy / HostObject**: `for...in` とオブジェクトスプレッドの Proxy trap 対応は修正済みですが、ホストオブジェクトは引き続き `Proxy` の target になれず、`structuredClone` はホストオブジェクトを拒否します。ホストは `HostObject::trace` / `HostFunction::with_trace` で保持する `JsValue` を全てマークする必要があります。
- **モジュール**: namespace の own-key は UTF-16 コード単位でソートされ、descriptor は `writable: true`/`enumerable: true`/`configurable: false` を再現します。複雑な循環 re-export/star グラフはテスト済みケース以外ではベストエフォートです。`load_module_utf16`/`resolve_module_utf16` の既定実装は既存 `&str` フックへ lossy 変換して委譲します。
- **コンパイラ/パーサの深さとハード上限**: パーサ深さ 128 のためネスト呼び出しは約 126 段まで（127 段以上は `SyntaxError`）、メソッドチェーンは CLI の広いスタックで 1000 段まで確認できますが、2MB のテストスレッドでは 300 段程度が安全上限です。コンパイラ深さ上限は 192 です。定数プールは 65,536 エントリ、IC スロットは 65,535、ジャンプは i16 ±32,767 の範囲がハード上限で、長距離ジャンプのフォールバックはありません。定数/ローカル索引はハッシュ化され、20k 定数/ローカル・320k 参照の約 2.45MB synthetic 関数を debug で約 0.5 秒でコンパイルできます。
- **リソース制限とメタデータ**: `max_heap_bytes` は固定係数とバッファ/配列/文字列/BigInt limbs/プロパティスロット/Map/Set payload 等からの近似です。builtin の work checkpoint は 1024 反復ごと、RegExp は 4096 ステップごとに中断/fuel を確認します。`ShapeTree`・`protos`・`feedback`・`AtomTable`（lone サロゲート用 UTF-16 サイドテーブルを含む）は非 GC で単調増加します。JIT はなく、エンジンコアは OS I/O・タイマー・イベントループを持ちません。
- **Test262**: 同梱 curated スイートは 214 `.js` / 9 `_FIXTURE.js` / 205 collected（`compliance_suite` gate は `passed >= 205`）で必須 CI ゲートです。公式 `tc39/test262` は情報提供・非ブロッキングで、固定コミットに対するローカルプローブでは `async-generator` 631/631（eval 関連 11/11）まで到達していますが、`arrow-function` 341/348、`WeakMap` 107/141、`WeakSet` 77/85、`WeakRef` 23/29 などの残課題があり、完全準拠を主張しません。上記の既知制約以外の公式ハーネス非互換（限定 `$262`、strict/sloppy 二重実行なし、簡略 frontmatter、per-test wall-clock timeout なし等）は [docs/architecture.md](docs/architecture.md) §9 を参照してください。

---

## ライセンス

本プロジェクトは MIT OR Apache-2.0 のデュアルライセンスです。いずれかを選択して利用できます。

- [LICENSE-MIT](LICENSE-MIT) (MIT License)
- [LICENSE-APACHE](LICENSE-APACHE) (Apache License 2.0)

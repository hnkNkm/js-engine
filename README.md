# js-engine

軽量・軽快な自作ブラウザ向けの **完全スクラッチ・外部クレート依存ゼロ（Rust `std` のみ）** JavaScript エンジンです。

- エンジン本体（`js_common`, `js_syntax`, `js_bytecode`, `js_vm`, `js_cli`, `js_test262`）は `#![forbid(unsafe_code)]` を徹底し、`unsafe` は C ABI 層（`js_ffi`）のみに隔離しています。
- 64-bit NaN-boxing `JsValue`（`u32` Arena ID + 6B ASCII SSO）、12バイト `ObjectRecord` + `Shape` 遷移木 + **4-way Polymorphic Inline Cache (PIC)**、Thompson NFA / PikeVM + ステップ上限付きバックトラッカ `RegExp`（通常パターンは ReDoS 耐性、後方参照・後読み対応）、Write Barrier 付き **Incremental Tri-Color Mark & Sweep GC** を備えています。マークだけでなくスイープも `gc_step(work_budget)` で分割実行されます。
- `Promise` の settler / コンビネータ状態 / `finally` ラッパーや `Function.prototype.bind` の bound 関数などの **native 関数エントリ**、および通常の `Symbol()` は GC 管理対象です（well-known symbol と `Symbol.for` レジストリは永続ルート）。到達可能なオブジェクトのプロパティキーとして使われる symbol も shape 経由でマークされます。
- `Runtime::destroy_realm(realm)` で非デフォルト Realm（タブ / iframe 相当）を破棄できます。グローバルのレキシカル環境・モジュールキャッシュ・Promise 拒否トラッカーをクリアし、その Realm のプロトタイプ / グローバル / native 関数 / symbol を GC ルートから外して回収可能にします。破棄済みスロットは `create_realm()` が再利用し、デフォルト Realm (`RealmId(0)`) は破棄できません。破棄時にその Realm の待機中マイクロタスクは破棄され、予約済みホストタスクは `HostHooks::cancel_task` でキャンセルされます。
- `HostObject` は従来の `get_prop`/`set_prop` に加えて symbol キー・ownKeys・プロパティディスクリプタ（data/accessor、enumerable/writable/configurable）・define/delete/has・拡張性・callable/constructable をデフォルト実装付きで拡張しました。`HostFunction` で `FnMut` をラップした状態付き呼び出し可能ホストオブジェクトを簡単に作れます（`with_trace` で保持する `JsValue` を GC トレース）。
- マイクロタスクキューは発生元の `RealmId` でタグ付けされ、`Runtime::drain_microtasks(realm)` はその Realm のジョブだけを FIFO で実行します。`has_pending_microtasks_for(realm)` で Realm ごとの残数を確認できます。`HostHooks` には `on_unhandled_rejection`、`schedule_task`/`cancel_task`（ホスト駆動の `setTimeout`/`clearTimeout` から利用、内部イベントループやタイマースレッドは持ちません）を追加しました。
- 形状 (`ShapeTree`)、コンパイル済み bytecode proto と IC フィードバック、`AtomTable` は依然として単調増加する非 GC メタデータです（詳細は [docs/architecture.md](docs/architecture.md) を参照）。
- リソース制限: fuel（`max_fuel == 0` で無効化、それでも中断フラグ/`check_interrupt` はポーリング）、`max_heap_objects`、近似 `max_heap_bytes`、`max_call_stack_depth`、パーサ/コンパイラ/JSON/clone のネスト上限、単一割り当て 512 MiB 上限を実装しています（詳細は [docs/architecture.md](docs/architecture.md) §6.3 / §7.1）。
- 詳細は [docs/architecture.md](docs/architecture.md) を参照してください。関連ドキュメント: [CHANGELOG.md](CHANGELOG.md), [SECURITY.md](SECURITY.md), [CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md), [include/js_engine.h](include/js_engine.h), [crates/js_vm/examples/bench.rs](crates/js_vm/examples/bench.rs), [crates/js_vm/tests/stage16_fuzz_smoke.rs](crates/js_vm/tests/stage16_fuzz_smoke.rs), [crates/js_test262/tests/cli_exit_codes.rs](crates/js_test262/tests/cli_exit_codes.rs)。

---

## ワークスペース構成

| クレート | 役割 |
| :--- | :--- |
| `js_common` | `Span`, `AtomTable`, Latin-1 / UTF-16 文字列ユーティリティ |
| `js_syntax` | Lexer (ASI / Template / RegExp), `AstArena`, ES6+ / ESM Parser |
| `js_bytecode` | 32bit固定長レジスタ命令セット, スコープ/TDZ/Upvalue/ESMコンパイラ, 逆アセンブラ |
| `js_vm` | VM本体, Heap/GC, Built-ins, リソース制限, `Runtime`/`Realm`/`HostObject` Embedder API |
| `js_ffi` | 他言語製ブラウザ向け C ABI (`rlib` / `staticlib` / `cdylib`) |
| `js_cli` | スタンドアロン CLI / REPL (`--module`, `--dump-bc`, `--stress-gc`, `--gc-stats`, `--max-fuel`) |
| `js_test262` | 外部依存ゼロの ECMAScript Test262 互換テストランナー & 同梱準拠スイート (106 collected / 114 `.js`) |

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

- **`HostObject`**: 旧来の `get_prop(AtomId)` / `set_prop(AtomId, JsValue)` は互換のまま残り、既定実装が `get_prop_key(PropKey)` / `set_prop_key(PropKey, JsValue)` に転送します。ホストは `own_keys`、`get_own_property_descriptor`、`define_own_property`、`delete_own_property`、`has_property`、`is_extensible`/`prevent_extensions` を実装できます。`HostPropertyDescriptor::data(value)` / `accessor(get, set)` と `.writable(...)` / `.enumerable(...)` / `.configurable(...)` ビルダーを提供し、既定の data ディスクリプタは writable/enumerable/configurable が `true` です。`own_keys` に含まれる数値文字列キー・symbol キーは `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`Object.assign`/`JSON.stringify`/`for...in`/スプレッドで利用され、`\0` で始まる内部アトムは自動的に隠蔽されます。
- **呼び出し可能ホストオブジェクト**: `is_callable` / `call` と `is_constructor` / `construct` を実装すると `typeof fn === "function"`、`Function.prototype.{call,apply,bind,toString}`、`new`、`Reflect.construct`、`instanceof` が動作します。内部 `[[Prototype]]` を返さない呼び出し可能ホストは Realm の `Function.prototype` を継承します。コンストラクタの `.prototype` は `get_prop_key`/descriptor で公開できます。
- **`HostFunction`**: `HostFunction::new("name", |rt, realm, this, args| ...)` に `with_trace(|sink| ...)` と任意の `with_constructor(...)` / `with_constructor_prototype(proto)` を組み合わせた簡易ラッパーです。状態は `Rc<RefCell<...>>` などでコールバックとトレースフックに共有し、保持する `JsValue` を `sink.mark_value(...)` で必ずマークしてください。
- **`HostHooks`**: `console_log`, `now_millis`, `load_module`, `resolve_module`, `check_interrupt`, `as_any_mut`, `on_unhandled_rejection(realm, promise, reason, handled)`, `schedule_task(realm, callback) -> Result<u64, VmError>`, `cancel_task(realm, id)` を注入できます。`on_unhandled_rejection` は既存の JS 拒否トラッカーと併用して呼ばれます。`schedule_task`/`cancel_task` は予約タスクIDを返す/取り消し、`Runtime::schedule_task` / `cancel_task` はコールバックを GC ルートとして保持します。JS 側の `setTimeout(callback, delay)` / `clearTimeout(id)` はこれらのフックへ委譲します（`delay` はエンジンでは解釈しません。タイマー実行はホストの責務です）。
- **Realm ごとのマイクロタスク**: Promise 反応は `PromiseRecord.realm`、async 再開は `SuspendedAsyncFrame.realm`、`queueMicrotask` は呼び出し元 Realm でキューに入ります。`drain_microtasks(realm)` は該当 Realm のジョブだけを FIFO で実行し、他 Realm のジョブは残します。`has_pending_microtasks()` は全体、`has_pending_microtasks_for(realm)` は Realm 単位の判定です。`browser_dom.rs` に callable host object・`own_keys`・`HostFunction` の実例があります。
- **制約**: `HostObject` に `Object.freeze`/`seal` 用の専用フックはなく（`is_extensible`/`prevent_extensions` のみ）、ホストオブジェクトは `Proxy` の target にはなれず、`structuredClone` はホストオブジェクトを `TypeError` で拒否します。保持する `JsValue` は `HostObject::trace(&self, &mut dyn TraceSink)`（`HostFunction::with_trace` も同様）で必ずマークしてください。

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

終了コード: 0 = 成功（skip・`--help` を含む）、1 = 失敗・クラッシュ・タイムアウト・存在しないパス・JSON 書き込み失敗、2 = 引数エラー。同梱スイートは `.js` 全体114件のうち `_FIXTURE.js` 8件を除いた106件を収集し、`compliance_suite` は `passed >= 106` を要求します。ワークスペースの Rust テストは全260件（`#[test]`）です。

### 外部 Test262（情報提供・非ブロッキング）

リポジトリ同梱の curated スイート（106 collected）は `.github/workflows/ci.yml` が実行する必須の CI ゲートです。一方、公式 `tc39/test262` 全体の実行は情報提供として別ワークフロー `test262-external`（`.github/workflows/test262-external.yml`）で行います。

- トリガーは手動の `workflow_dispatch` と週次の `schedule`（月曜 04:00 UTC）のみで、`pull_request` / `push` では実行されません。ジョブは `continue-on-error: true` のため通常 CI をブロックしません。
- 固定コミット `3bdf15a6e251c469fea90cc613486b84272785a7` を sparse checkout し、100% 通過する小規模ディレクトリ（`test/language/statements/throw`, `test/built-ins/Object/internals`, `test/language/expressions/this`, `test/language/statements/expression`, `test/language/statements/empty`）と `--limit 30` の限定スモーク（`async-generator`, `for-await-of`, `Promise`, `let`, `addition`）のみを外部 `timeout 60s` 付きで実行します。フルスイートは実行せず、公式 Test262 全体の準拠を主張するものではありません（既知のハーネス非互換・制限は [docs/architecture.md](docs/architecture.md) §9 を参照）。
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
| 非同期ジェネレータ | `async function*` (宣言/式・オブジェクト/クラスの async generator メソッド), Promise を返す `next`/`return`/`throw`, FIFO キューによる並行リクエスト処理, `Symbol.asyncIterator` が自身を返す, `[object AsyncGenerator]` タグ, 本体の `await`/`yield` (yield はオペランド/thenable を await、reject 時は throw を注入), async `yield*` は sync/async iterable を反復 |
| `for await...of` | async 関数/generator と module top-level await で利用可能。`Symbol.asyncIterator` を優先し、なければ sync `Symbol.iterator` にフォールバック。next 結果オブジェクトと value を await。sync 文脈・`for await...in`・classic `for await (;;)` は `SyntaxError` |
| 構文・制御フロー | `let`/`const`/`var` (TDZ), `if`/`switch`/`while`/`do-while`/`for`/`for-in`/`for-of`, ラベル付き文 (`label:`・`break`/`continue` 時の `finally` 実行対応), `try`/`catch`/`finally`, テンプレート / タグ付きテンプレート (`String.raw`・frozen `raw`), `?.`, `??`, 論理代入 (`&&=`/`\|\|=`/`??=`), 分割代入 (宣言・代入式・ホール・デフォルト・Rest), デフォルト/Rest/Spread, `arguments` (アロー関数継承含む), strict mode (`"use strict"`・モジュール/クラス常時 strict・early error・strict `this`/代入/`delete`・script/module パース文脈検証), 先頭/末尾ドット小数リテラル (`.5`/`.5624`/`.01`・指数形式・`1.`/`1.e2`・`1..toString()`; `a.5`/`1.toString()` は `SyntaxError`), 識別子・プロパティ名・ラベル・private 名の Unicode エスケープ (`\uXXXX`/`\u{...}`、エスケープされた予約語は識別子位置で拒否), `for-in` の分割代入 (宣言・代入パターン、per-iteration lexical scope、`var` hoisting) |
| 関数・非同期・ジェネレータ | アロー関数, クロージャ (Upvalue), `Function.prototype.{call,apply,bind,toString}`, `Function` コンストラクタ, `eval`, `Promise` (thenable 解決手順・`finally`・`all`/`allSettled`/`any`/`race`/`withResolvers`/`try`) / `async-await` + Realm ごとの `MicrotaskQueue`, `queueMicrotask`, ホスト駆動 `setTimeout`/`clearTimeout`（`HostHooks::schedule_task` 委譲・delay は助言的）, Generators (`function*`, `*method()`, `yield`, `yield*`, `.next(v)`/`.return(v)`/`.throw(e)`) |
| クラス・モジュール | `class`/`extends`/`super`/`static`, `static { ... }` 初期化ブロック, public / static / `#private` フィールド・メソッド・getter/setter, `#field in obj`, `in`/`Reflect.has` の Function/NativeFn 対応 (backing object・own properties・`Function.prototype` チェーン; アロー関数は own `prototype` なし; primitive は `TypeError`), class static setter はコンストラクタ関数を `this` に受け取る (`SetProp`/`SetElem`/`Reflect.set`/`Object.defineProperty`/`super`), ES Modules (`import`/`export`, live bindings, 名前付き再エクスポート/`export *`/`export * as`, 予約語・エスケープ済みキーワード・文字列リテラルの export/import 名 (`export { x as default }`・`export { x as "foo-bar" }`・文字列 import/再エクスポート・`export * as "..."`), 不変 namespace (`Symbol.toStringTag = "Module"`・非拡張・TDZ対応), 循環参照・キャッシュ, 動的 `import()`, `import.meta`, top-level `await`)（namespace の制約は下記参照） |
| 型・値 | IEEE 754 `Number`, 任意精度 `BigInt` (`+ - * / % ** ~ & \| ^ << >>`, `asIntN`/`asUintN`), 3階層 `String` (6B SSO / Atom / Latin-1 & UTF-16)、lone UTF-16 サロゲートエスケープをリテラル/テンプレートで保持 (`length`/`charCodeAt`/`codePointAt`/`charAt`/`slice`/`substring`/`substr`/`at`/`concat`・`String`/`fromCharCode`/`fromCodePoint`・`+`/ToString・`JSON.parse`/`stringify`・計算プロパティキー; 一部 String メソッドは下記参照), `Symbol` (`@@iterator`, `@@asyncIterator`, `@@toStringTag`, `@@toPrimitive`, `@@hasInstance`, `@@isConcatSpreadable`, `Symbol.for`/`Symbol.keyFor`) |
| グローバル・埋め込み・制限 | `globalThis`（グローバルオブジェクトと統一、script トップレベル `let`/`const`/`class` は現れない）, strict mode, `HostObject`（symbol キー・ownKeys・descriptor・callable/constructable・`trace`）, `HostFunction`, `HostHooks`, Realm ごとの `drain_microtasks(realm)`, fuel / 近似ヒープ上限 / 呼び出し深さ / ネスト上限（下記「既知の制約」参照） |
| 標準組み込み | `Object` (`keys`/`values`/`entries`/`fromEntries`/`groupBy`/`assign`/`defineProperty`/`defineProperties`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`seal`/`freeze`/`preventExtensions`), `Array` (ES2023 非破壊 `toReversed`/`toSorted`/`toSpliced`/`with`・`flatMap`・`findLast`/`findLastIndex`・`copyWithin`・`keys`/`values`/`entries`・`toLocaleString`・array-like オブジェクトへの汎用呼び出し・名前付きプロパティ/`freeze`), `String` (`raw`/`fromCodePoint`/`matchAll`/関数replacer), `Number` (`isSafeInteger`/`toExponential`/`toPrecision`/定数群), `Math` (逆三角/双曲線関数・`expm1`/`log1p`/`fround`・定数群), `Date` (UTC/ISO/Local・RFC 形式文字列・UTC setter 群), `encodeURI`/`decodeURI` 系, `JSON`, `RegExp` (PikeVM・ステップ上限付きバックトラッカ・先/後読み・数値/名前付き後方参照・名前付きキャプチャ/`groups`・`d` の `indices`・`g`/`i`/`m`/`s`/`y`/`d`/`u`/`v` フラグ・限定 `\p{...}`・`.index`/`.input`/`compile`), `Error` 系 (`TypeError`/`ReferenceError`/`SyntaxError`/`RangeError`/`URIError`/`EvalError`/`AggregateError`・`cause`) |
| コレクション・メタ・バイナリ・Web基盤 | `Map` (`groupBy` 含む)/`Set` (ES2025 `union`/`intersection`/`difference`/`symmetricDifference`/`isSubsetOf`/`isSupersetOf`/`isDisjointFrom`), `WeakMap`/`WeakSet`/`WeakRef` (Ephemeron GC), `Proxy` (`revocable` 含む・全trapと不変条件検証・`Reflect` 転送・`Object.keys`/`values`/`entries`/`getOwnProperty*`/`assign` と `JSON.stringify` のProxy対応。`for...in`/スプレッドはtrap非対応) / `Reflect`, `ArrayBuffer`, 全11種 `TypedArray` (`Int8`〜`Float64`, `Uint8Clamped`, `BigInt64`/`BigUint64`), `DataView` (BE/LE), `structuredClone` (循環参照・`transfer` はArrayBufferのみ・元バッファ切断・Errorの`stack`/`cause`保持・関数/symbol/WeakMap/WeakSet/WeakRef/Promise/Generator/Proxy/HtmlDda/ホストオブジェクトを拒否) |

### 既知の制約

- **非同期ジェネレータ / `for await`**: async/sync `yield*` は委譲先へ受け取った `next`/`throw`/`return` 引数を転送しない。sync/async `for-of`/`for await` のループ本体からの abrupt な `break`/`continue`/`throw`/`return` で iterator の `return()` を呼ぶ IteratorClose は未実装（分割代入時の IteratorClose は対応）。suspended-yield の async generator への `return(v)` は sync と同様に pending `finally` を実行せず即完了する。`await` をまたぐ open upvalue は既存の async-frame 制約を引き継ぎ、closure が変更した outer local は再開後のフレームへ同期されない。sync fallback 用の完全な `AsyncFromSyncIterator` オブジェクト/プロトタイプ（throw/return 転送）は持たず sync iterator を直接使う。async generator の開始は `next()` 内で最初の await/yield まで同期実行され得る（microtask timing は近似）。
- **Test262 準拠の残課題**: async generator のパラメータ評価順序/デフォルト TDZ/`length`、for-of/for-await のループ本体 abrupt 時の iterator close、async-from-sync の tick 順序の一部、sloppy arguments/eval バインディング、strict/再宣言のパース検証、Unicode ID 判定の近似 (完全な Unicode テーブルなし)、for-let の per-iteration freshness、Promise capability/subclass constructors。公式 Test262 全体の完全準拠は主張しない。
- **文字列 / サロゲート**: lone UTF-16 サロゲートは `AtomTable` の UTF-16 サイドテーブルと heap `Utf16` 文字列で保持し、`length`/`charCodeAt`/`codePointAt`/`charAt`/`slice`/`substring`/`substr`/`at`/`concat`、`String` コンストラクタ/`fromCharCode`/`fromCodePoint`、`+`、ToString、テンプレート/タグ付きテンプレート、`JSON.parse`/`stringify`、計算プロパティキーで正確なコード単位を維持する。一方 `Runtime::format_value`/`read_string_value` は lossy で、その他の String メソッド (`split`/`replace`/`indexOf`/`includes`/`startsWith`/`endsWith`、trim/case/pad/repeat、文字列イテレータ、`String.raw`) は lone サロゲートを U+FFFD に置換する場合がある。lone サロゲートを含むモジュール指定子は lossy なアトムビューを使う。
- **識別子エスケープ**: Unicode エスケープ識別子の文字判定は `char::is_alphabetic`/`is_alphanumeric` と結合文字範囲・ZWNJ/ZWJ による近似で、完全な Unicode `ID_Start`/`ID_Continue` テーブルは持たない。エスケープされた予約語は識別子位置で拒否し、プロパティ名・ラベル・private 名では許可する。
- **関数の `prototype`**: アロー関数は own `prototype` を持たないが、class/object メソッドと async 非ジェネレータ関数は `FunctionProto` にメソッド判定メタデータがないため `in`/`hasOwnProperty`/`getOwnPropertyDescriptor`/get/set/delete で own `prototype` を報告する。

- **RegExp**: 通常パターンは PikeVM（`MAX_PIKE_STEPS = 50_000_000`）、後方参照/後読みはバックトラッカ（`MAX_BACKTRACK_STEPS = 500_000`）で、上限超過は catchable な `RangeError`。`\p{...}` は限定サブセット（General_Category の `L`/`Lu`/`Ll`/`N`/`Nd`/`Z`・`ASCII`・`White_Space`・`Script=Latin/Greek/Cyrillic`）のみ。`v` は集合演算 (`--`/`&&`)・ネストクラス・`\q{...}` を `SyntaxError` で拒否。`RegExp.prototype[Symbol.match/replace/search/split]` は未実装で、`String.prototype` 側が組み込み RegExp を直接処理する。
- **Proxy**: `for...in` とオブジェクトスプレッド (`CopyProps`) は VM オペコード側のため Proxy trap を経由しない。ホストオブジェクトは Proxy target にできない。
- **structuredClone / Modules / HostObject**: 上記の拒否型と `transfer` 制約に加え、namespace の own-key 順は定義順（local export 優先）で規格のソート順ではなく、descriptor の `writable: true` は再現しない。未解決の循環再エクスポート/`export *` はベストエフォート。`HostObject` に `Object.freeze`/`seal` フックはない。
- **リソース制限とメタデータ**: `max_heap_bytes` は固定係数とバッファ/配列/文字列/BigInt limbs/プロパティスロット等からの近似で、Map/Set payload は別途計上しない。builtin の work checkpoint は 1024 反復ごと、RegExp は 4096 ステップごとに中断/fuel を確認する。`ShapeTree`・`protos`・`feedback`・`AtomTable` (lone サロゲート用 UTF-16 サイドテーブルを含む) は非 GC で単調増加する。JIT はなく、エンジンコアは OS I/O・タイマー・イベントループを持たない。

---

## ライセンス

本プロジェクトは MIT OR Apache-2.0 のデュアルライセンスです。いずれかを選択して利用できます。

- [LICENSE-MIT](LICENSE-MIT) (MIT License)
- [LICENSE-APACHE](LICENSE-APACHE) (Apache License 2.0)

# js-engine

軽量・軽快な自作ブラウザ向けの **完全スクラッチ・外部クレート依存ゼロ（Rust `std` のみ）** JavaScript エンジンです。

- エンジン本体（`js_common`, `js_syntax`, `js_bytecode`, `js_vm`, `js_cli`, `js_test262`）は `#![forbid(unsafe_code)]` を徹底し、`unsafe` は C ABI 層（`js_ffi`）のみに隔離しています。
- 64-bit NaN-boxing `JsValue`（`u32` Arena ID + 6B ASCII SSO）、12バイト `ObjectRecord` + `Shape` 遷移木 + **4-way Polymorphic Inline Cache (PIC)**、Thompson NFA / PikeVM + ステップ上限付きバックトラッカ `RegExp`（通常パターンは ReDoS 耐性、後方参照・後読み対応）、Write Barrier 付き **Incremental Tri-Color Mark & Sweep GC** を備えています。マークだけでなくスイープも `gc_step(work_budget)` で分割実行されます。
- `Promise` の settler / コンビネータ状態 / `finally` ラッパーや `Function.prototype.bind` の bound 関数などの **native 関数エントリ**、および通常の `Symbol()` は GC 管理対象です（well-known symbol と `Symbol.for` レジストリは永続ルート）。到達可能なオブジェクトのプロパティキーとして使われる symbol も shape 経由でマークされます。
- `Runtime::destroy_realm(realm)` で非デフォルト Realm（タブ / iframe 相当）を破棄できます。グローバルのレキシカル環境・モジュールキャッシュ・Promise 拒否トラッカーをクリアし、その Realm のプロトタイプ / グローバル / native 関数 / symbol を GC ルートから外して回収可能にします。破棄済みスロットは `create_realm()` が再利用し、デフォルト Realm (`RealmId(0)`) は破棄できません。破棄時にその Realm の待機中マイクロタスクは破棄され、予約済みホストタスクは `HostHooks::cancel_task` でキャンセルされます。
- `HostObject` は従来の `get_prop`/`set_prop` に加えて symbol キー・ownKeys・プロパティディスクリプタ（data/accessor、enumerable/writable/configurable）・define/delete/has・拡張性・callable/constructable をデフォルト実装付きで拡張しました。`HostFunction` で `FnMut` をラップした状態付き呼び出し可能ホストオブジェクトを簡単に作れます（`with_trace` で保持する `JsValue` を GC トレース）。
- マイクロタスクキューは発生元の `RealmId` でタグ付けされ、`Runtime::drain_microtasks(realm)` はその Realm のジョブだけを FIFO で実行します。`has_pending_microtasks_for(realm)` で Realm ごとの残数を確認できます。`HostHooks` には `on_unhandled_rejection`、`schedule_task`/`cancel_task`（ホスト駆動の `setTimeout`/`clearTimeout` から利用、内部イベントループやタイマースレッドは持ちません）を追加しました。
- 形状 (`ShapeTree`)、コンパイル済み bytecode proto と IC フィードバック、`AtomTable` は依然として単調増加する非 GC メタデータです（詳細は [docs/architecture.md](docs/architecture.md) を参照）。
- 詳細は [docs/architecture.md](docs/architecture.md) を参照してください。

---

## ワークスペース構成

| クレート | 役割 |
| :--- | :--- |
| `js_common` | `Span`, `AtomTable`, Latin-1 / UTF-16 文字列ユーティリティ |
| `js_syntax` | Lexer (ASI / Template / RegExp), `AstArena`, ES6+ / ESM Parser |
| `js_bytecode` | 32bit固定長レジスタ命令セット, スコープ/TDZ/Upvalue/ESMコンパイラ, 逆アセンブラ |
| `js_vm` | VM本体, Heap/GC, Built-ins, `Runtime`/`Realm`/`HostObject` Embedder API |
| `js_ffi` | 他言語製ブラウザ向け C ABI (`staticlib` / `cdylib`) |
| `js_cli` | スタンドアロン CLI / REPL (`--module`, `--dump-bc`, `--stress-gc`, `--gc-stats`, `--max-fuel`) |
| `js_test262` | 外部依存ゼロの ECMAScript Test262 互換テストランナー |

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
- **`HostHooks`**: `on_unhandled_rejection(realm, promise, reason, handled)` は既存の JS 拒否トラッカーと併用して呼ばれます。`schedule_task(realm, callback) -> Result<u64, VmError>` / `cancel_task(realm, id)` は予約タスクIDを返す/取り消します。`Runtime::schedule_task` / `cancel_task` はコールバックを GC ルートとして保持し、JS 側の `setTimeout(callback, delay)` / `clearTimeout(id)` はこれらのフックへ委譲します（`delay` はエンジンでは解釈しません。タイマー実行はホストの責務です）。
- **Realm ごとのマイクロタスク**: Promise 反応は `PromiseRecord.realm`、async 再開は `SuspendedAsyncFrame.realm`、`queueMicrotask` は呼び出し元 Realm でキューに入ります。`drain_microtasks(realm)` は該当 Realm のジョブだけを FIFO で実行し、他 Realm のジョブは残します。`has_pending_microtasks()` は全体、`has_pending_microtasks_for(realm)` は Realm 単位の判定です。`browser_dom.rs` に callable host object・`own_keys`・`HostFunction` の実例があります。

---

## C ABI (`js_ffi` / `include/js_engine.h`)

`js_ffi` は `rlib` / `staticlib` / `cdylib` を提供し、`include/js_engine.h` に C ABI を定義しています。ランタイムはスレッド単位（単一スレッド）で、実行中の割り込みのみ `js_runtime_interrupt` / `js_runtime_clear_interrupt` を別スレッドから呼べます。

- 基本: `js_runtime_new` / `js_runtime_free`（所有権は呼び出し側）、`js_engine_abi_version`、`js_runtime_last_error` / `js_runtime_clear_error`。
- 評価: `js_runtime_eval_int32`、`js_runtime_eval_to_utf8`（結果を UTF-8 バッファへ、マイクロタスク消化込み）、`js_runtime_eval_module_utf8`（インラインソースのみ。デフォルト `StdoutHostHooks` はローダー未設定。module namespace を同期返却し、top-level `await` は `js_runtime_drain_microtasks` で再開）。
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

# CLI 実行
nix build
./result/bin/js_cli --gc-stats -e 'console.log([1, 2, 3].map(x => x * 2).join(","))'
./result/bin/js_cli --dump-bc -e 'const add = (a, b) => a + b; add(20, 22)'
./result/bin/js_cli path/to/entry.mjs

# Test262 ランナー実行（リポジトリ同梱の準拠スイート、または tc39/test262 を指定）
cargo test -p js_test262 --test compliance_suite
cargo run -p js_test262 -- /path/to/test262/test/language/statements --limit 500
cargo run -p js_test262 -- /path/to/test262/test --skip-feature BigInt --json report.json
```

終了コード: 0 = 成功（skip を含む）、1 = 失敗・クラッシュ・タイムアウト、2 = 引数エラー。

---

## ECMAScript 対応状況マトリクス

| カテゴリ | 対応状況 |
| :--- | :--- |
| 構文・制御フロー | `let`/`const`/`var` (TDZ), `if`/`switch`/`while`/`do-while`/`for`/`for-in`/`for-of`, ラベル付き文 (`label:`・`break`/`continue` 時の `finally` 実行対応), `try`/`catch`/`finally`, テンプレート / タグ付きテンプレート (`String.raw`・frozen `raw`), `?.`, `??`, 論理代入 (`&&=`/`\|\|=`/`??=`), 分割代入 (宣言・代入式・ホール・デフォルト・Rest), デフォルト/Rest/Spread, `arguments` (アロー関数継承含む), strict mode (`"use strict"`・モジュール/クラス常時 strict・early error・strict `this`/代入/`delete`・script/module パース文脈検証) |
| 関数・非同期・ジェネレータ | アロー関数, クロージャ (Upvalue), `Function.prototype.{call,apply,bind,toString}`, `Function` コンストラクタ, `eval`, `Promise` (`all`/`allSettled`/`any`/`race`/`withResolvers`/`try`) / `async-await` + Realm ごとの `MicrotaskQueue`, `queueMicrotask`, ホスト駆動 `setTimeout`/`clearTimeout`（`HostHooks::schedule_task` 委譲）, Generators (`function*`, `*method()`, `yield`, `yield*`, `.next(v)`/`.return(v)`/`.throw(e)`) |
| クラス・モジュール | `class`/`extends`/`super`/`static`, `static { ... }` 初期化ブロック, public / static / `#private` フィールド・メソッド・getter/setter, `#field in obj`, ES Modules (`import`/`export`, live bindings, 名前付き再エクスポート/`export *`/`export * as`, 不変 namespace (`Symbol.toStringTag = "Module"`・非拡張・TDZ対応), 循環参照・キャッシュ, 動的 `import()`, `import.meta`, top-level `await`) |
| 型・値 | IEEE 754 `Number`, 任意精度 `BigInt` (`+ - * / % ** ~ & \| ^ << >>`, `asIntN`/`asUintN`), 3階層 `String` (6B SSO / Atom / Latin-1 & UTF-16), `Symbol` (`@@iterator`, `@@toStringTag`, `@@toPrimitive`, `@@hasInstance`, `@@isConcatSpreadable`) |
| 標準組み込み | `Object` (`keys`/`values`/`entries`/`fromEntries`/`groupBy`/`assign`/`defineProperty`/`defineProperties`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`seal`/`freeze`/`preventExtensions`), `Array` (ES2023 非破壊 `toReversed`/`toSorted`/`toSpliced`/`with`・`flatMap`・`findLast`/`findLastIndex`・`copyWithin`・`keys`/`values`/`entries`・`toLocaleString`・array-like オブジェクトへの汎用呼び出し・名前付きプロパティ/`freeze`), `String` (`raw`/`fromCodePoint`/`matchAll`/関数replacer), `Number` (`isSafeInteger`/`toExponential`/`toPrecision`/定数群), `Math` (逆三角/双曲線関数・`expm1`/`log1p`/`fround`・定数群), `Date` (UTC/ISO/Local・RFC 形式文字列・UTC setter 群), `encodeURI`/`decodeURI` 系, `JSON`, `RegExp` (PikeVM・ステップ上限付きバックトラッカ・先/後読み・数値/名前付き後方参照・名前付きキャプチャ/`groups`・`d` の `indices`・`g`/`i`/`m`/`s`/`y`/`d`/`u`/`v` フラグ・限定 `\p{...}`・`.index`/`.input`/`compile`), `Error` 系 (`TypeError`/`ReferenceError`/`SyntaxError`/`RangeError`/`URIError`/`EvalError`/`AggregateError`・`cause`) |
| コレクション・メタ・バイナリ・Web基盤 | `Map` (`groupBy` 含む)/`Set` (ES2025 `union`/`intersection`/`difference`/`symmetricDifference`/`isSubsetOf`/`isSupersetOf`/`isDisjointFrom`), `WeakMap`/`WeakSet`/`WeakRef` (Ephemeron GC), `Proxy` (`revocable` 含む・全trapと不変条件検証・`Reflect` 転送・`Object.keys`/`values`/`entries`/`getOwnProperty*`/`assign` と `JSON.stringify` のProxy対応) / `Reflect`, `ArrayBuffer`, 全11種 `TypedArray` (`Int8`〜`Float64`, `Uint8Clamped`, `BigInt64`/`BigUint64`), `DataView` (BE/LE), `structuredClone` (循環参照・`transfer` によるArrayBuffer移動と元バッファ切断・Errorの`stack`/`cause`保持・未複製可能値の拒否) |

---

## ライセンス

本プロジェクトは MIT OR Apache-2.0 のデュアルライセンスです。いずれかを選択して利用できます。

- [LICENSE-MIT](LICENSE-MIT) (MIT License)
- [LICENSE-APACHE](LICENSE-APACHE) (Apache License 2.0)

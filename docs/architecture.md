# JSエンジン アーキテクチャ設計仕様書

## 1. 設計原則

本エンジンは、軽量・軽快な自作ブラウザへ組み込むことを目的とした **完全スクラッチ・外部クレート依存ゼロ（Rust `std` のみ）** の JavaScript エンジンです。

1. **ライセンス完全自由（ゼロ依存）**
   - `crates.io` の外部クレートを一切使用せず、全サブシステムをクリーンルーム実装する。
   - `js_common` / `js_syntax` / `js_bytecode` / `js_vm` / `js_cli` は `#![forbid(unsafe_code)]` を徹底し、`unsafe` は C ABI ラッパー層である `js_ffi` のみに閉じ込める。
2. **コールドスタート最優先・省メモリ**
   - 巨大JITを持たず、32bit固定長レジスタVM + `Shape` + **4-way Polymorphic Inline Cache（PIC）** で高速起動・低メモリ消費・高いセキュリティ（`W^X` 不要）・CPU非依存を実現する。
3. **グローバル状態ゼロ（ブラウザ統合前提）**
   - CLIは「最初のホスト（Embedder）」として位置づけ、エンジンコアは OS I/O・標準出力・タイマーを直接呼ばない。
   - `Runtime`（スレッド単位）と `Realm`（タブ / `iframe` 単位）を分離し、DOM連携・Microtask駆動・ES Moduleローダ・無限ループ強制中断フックを内蔵する。

---

## 2. 後発いいとこ取りマトリクス

先行エンジンの実績ある設計要素のみを抽出し、歴史的負債を避けて融合します。

| 参考元 | 採用する強み | 回避する歴史的負債 |
| :--- | :--- | :--- |
| **Nova** | 型別連続配列Arena + 32bitインデックス参照（データ指向設計） | 初期段階からオブジェクト種別を過度に細分化する複雑さ |
| **V8 (Ignition) / Lua 5.4** | 32bit固定長レジスタ命令、および `Shape` 側への `prototype` 集約 | 数十MBを消費する多段JIT、仮想メモリ4GB予約 |
| **LibJS (Ladybird)** | ブラウザ前提の `Realm` / EventLoop 分離、命令直結の PIC | C++生ポインタGCによる Use-After-Free リスク |
| **QuickJS** | 統合 `AtomTable`（文字列インターン）、Latin-1 / UTF-16 二重文字列 | IC無し探索、DOM循環参照に弱い参照カウントGC |
| **Oxc / Biome** | Bump/Flat Arena上のAST（バイトコード生成直後に `O(1)` 一括解放） | ASTノードごとの個別ヒープ確保 |
| **RE2 / Rust regex** | Thompson NFA / PikeVM による `O(pattern * input)` 線形時間正規表現 | バックトラック方式の ReDoS 脆弱性 |

---

## 3. ワークスペース構成

```text
js-engine/
├── Cargo.toml                 # 外部依存ゼロ Workspace root
├── flake.nix                  # 再現可能な Nix Flake 開発・ビルド環境
├── README.md / AGENTS.md      # 概要・機能マトリクス / 開発ガイド
├── CHANGELOG.md / SECURITY.md / CONTRIBUTING.md
├── docs/
│   └── architecture.md        # 本設計仕様書
├── include/
│   └── js_engine.h            # C ABI 公開ヘッダ (17関数)
└── crates/
    ├── js_common/             # Span, SourceFile, AtomTable, Latin-1/UTF-16変換
    ├── js_syntax/             # Lexer (ASI/RegExp対応), Flat Arena AST, Parser (ES6+/ESM)
    ├── js_bytecode/           # 32bit固定長命令ISA, スコープ/TDZ/Upvalue/ESMコンパイラ, 逆アセンブラ
    ├── js_vm/                 # JsValue(NaN-boxing), 型別Arena Heap, Shape/4-way PIC,
    │                          # Incremental Tri-color Mark & Sweep GC (Mark/Sweep分割・
    │                          # Ephemeron・native fn/Symbol GC・Realm破棄・write barrier),
    │                          # RegExp (PikeVM + bounded backtracking),
    │                          # Register VM (Generators/async generators/async-await/for-await/arguments/dynamic import),
    │                          # Built-ins (Object/Function/Array/String/Number/BigInt/Math/Date/
    │                          #            URI/Error/Symbol/JSON/Promise/RegExp/Map/Set/
    │                          #            WeakMap/WeakSet/WeakRef/FinalizationRegistry/Proxy/Reflect/Generator/
    │                          #            ArrayBuffer/SharedArrayBuffer/TypedArray(全11種)/DataView), Embedder API
    ├── js_ffi/                # 他言語製ブラウザ向け C ABI (`extern "C"`) ラッパー
    ├── js_cli/                # 最初のホスト (REPL, ファイル実行, --module, --dump-bc,
    │                          #              --stress-gc, --gc-stats, --max-fuel)
    └── js_test262/            # Test262互換テストランナー & 同梱準拠テストスイート (214 `.js` / 9 `_FIXTURE.js` 除外で205 collected)
```

補足: 現在のワークスペースは7クレート（`js_common` / `js_syntax` / `js_bytecode` / `js_vm` / `js_ffi` / `js_cli` / `js_test262`）。テストは `crates/js_vm/tests/`（`integration.rs` + `stage1`〜`stage36_buffer_finalization` + `stage37_issue13_elem`/`stage37_issue14_try_regs`/`stage38_symbol_protocol` + `stage39_issue16_class`/`stage39_issue17_compiler_regs`/`stage39_issue18_compiler_perf` + `stage40_issue15_calls`/`stage40_issue16_eval`/`stage40_issue16_rest`、63ファイル・359 integration tests + `vm.rs` の1 inline test = `js_vm` 360 tests）、`crates/js_syntax/tests/{parse_validation,unicode_identifiers}.rs`、`crates/js_vm/examples/bench.rs`、`crates/js_vm/tests/stage16_fuzz_smoke.rs`、`crates/js_test262/tests/{compliance_suite,cli_exit_codes}.rs` を参照。ワークスペース全体の Rust `#[test]` は464件。関連ドキュメントは [README.md](../README.md), [AGENTS.md](../AGENTS.md), [CHANGELOG.md](../CHANGELOG.md), [SECURITY.md](../SECURITY.md), [CONTRIBUTING.md](../CONTRIBUTING.md), [include/js_engine.h](../include/js_engine.h)。

---

## 4. `JsValue` 64-bit NaN-Boxing レイアウト

すべてのJS値は `#[repr(transparent)] pub struct JsValue(u64);`（8バイト固定）で表現します。
ヒープ参照に生ポインタ（48bit）ではなく **32bit Arenaインデックス (`u32`)** を採用するため、上位19bitがリッチなタグ・インライン領域として利用できます。

```text
通常 f64        : [ IEEE 754 Double (64 bits) ]
Canonical NaN   : 0x7FF8_0000_0000_0000  (※全NaNをこれへ正規化し負のNaN衝突を防ぐ)
Tagged プレフィックス: 0xFFF8_0000_0000_0000  (上位13bitがすべて1)

1) インライン短文字列 (SSO: 1..=6バイト ASCII)
   [1111111111111][ len: 3bit (1..=6) ][ bytes[0..6]: 48bit (未使用領域は0) ]

2) タグ付き値 (bits 50..=48 == 0)
   [1111111111111][ 000 ][ sub_tag: 16bit (bits 47..=32) ][ payload: 32bit (bits 31..=0) ]
```

### 主な `sub_tag` 一覧

| `sub_tag` | 意味 | `payload (u32)` |
| :--- | :--- | :--- |
| `0x0001` | `Undefined` | `0` |
| `0x0002` | `Null` | `0` |
| `0x0003` | `Boolean` | `0` (`false`) / `1` (`true`) |
| `0x0004` | `UninitializedTDZ` | `0`（`let`/`const` 初期化前検知用） |
| `0x0005` | `EmptyString` | `0`（空文字 `""` をアロケーションゼロ化） |
| `0x0010` | `Int32` | `i32`（`u32` ビット列として格納） |
| `0x0020` | `AtomString` | `AtomId(u32)` |
| `0x0021` | `HeapString` | `StringId(u32)` |
| `0x0030` | `Object` | `ObjectId(u32)` |
| `0x0031` | `Array` | `ArrayId(u32)` |
| `0x0032` | `Function` | `FunctionId(u32)` |
| `0x0033` | `NativeFn` | `NativeFnId(u32)` |
| `0x0034` | `HostObject` | `HostObjectId(u32)` |
| `0x0035` | `Symbol` | `SymbolId(u32)` |
| `0x0036` | `Accessor` | `AccessorId(u32)` |
| `0x0037` | `BigInt` | `BigIntId(u32)` |

---

## 5. データ指向ヒープ & オブジェクトモデル

### 5.1 型別ジェネレーショナル Arena (`TypedArena<T>`)
`objects`, `prop_slots`, `accessors`, `exotics`, `async_frames`, `buffers`, `arrays`, `functions`, `upvalues`, `strings`, `bigints`, `host_objects`, `symbols` の各種別ごとに連続配列 `Vec<ArenaSlot<T>>` を持ち、空きスロットは free-list で再利用します。`native_fns` は `NativeFnTable`（`Vec<NativeFunctionEntry>` + live/color/free-list）で管理します。各アリーナはインクリメンタルスイープ用のカーソルと、スイープ中に新規確保されたスロットを現在サイクルで回収しないためのスイープモードを持ちます。

### 5.2 12バイト Hot `ObjectRecord` + `Shape` 遷移木
アクセス頻度の低い `prototype` や `extensible` フラグ、`PropertyFlags`（`writable` / `enumerable` / `configurable` / `accessor`）は共有 `Shape` 側へ集約し、オブジェクト本体を **12バイト** に圧縮します（コンパイル時 `assert!` で保証）。

```rust
pub struct ObjectRecord {
    pub shape: ShapeId,        // 4 bytes: 構造定義・__proto__・属性への参照
    pub slots: PropStorageId,  // 4 bytes: プロパティ値配列スロットのID
    pub exotic: u32,           // 4 bytes: ExoticData ID (未使用時 u32::MAX)
}
```

- `ExoticData` により `Error`, `Date`, `Promise`, `Generator`, `RegExp`, `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`, `Proxy`, `ArrayBuffer`, `SharedArrayBuffer`, `TypedArray`, `DataView` の拡張データをホットパスから分離。
- `Shape` のキーは `PropKey::{Atom(AtomId), Symbol(SymbolId)}` をサポート。クラス `#private` フィールド/メソッドはレキサ段階で先頭 `'\0'` 付き内部アトム (`"\0#name"`) として管理し、`Object.keys` / `getOwnPropertyNames` / `Reflect.ownKeys` / `for...in` / `Object.assign` / `CopyProps` / `JSON.stringify` から自動隠蔽。プリミティブラッパー（String/Number/Boolean/Symbol/BigInt）の内部スロットは `"\0string"` / `"\0primitive"` アトムに格納し、own-key 列挙・descriptor・直接 get/has からは `Runtime::is_wrapper_internal_atom` で明示的に隠蔽する（private `"\0#..."` は直接 get/has/descriptor で隠蔽しない）。
- `SymbolId` は GC 管理（通常の `Symbol()` は到達不能なら回収、well-known symbol と `Symbol.for` レジストリは永続ルート）。生存オブジェクトの `Shape` の symbol キーはマーク時にトレースされる。`SymbolId` 再利用時に古い遷移エッジが新シンボルへ誤一致しないよう、`ShapeTree` は symbol キーの遷移をキャッシュしない。

### 5.3 4-way Polymorphic Inline Cache (PIC)
各関数の `FeedbackVector` は、`GetProp` / `SetProp` の各命令サイトごとに `ic_slot: u16` を持ち、最大4種類の `Shape` とオフセットをインラインキャッシュします。

- **Read (`GetProp`) / Write (`SetProp`)**: キャッシュヒット時は `slots[offset]` を `O(1)` で直接参照・更新。インクリメンタルGC中は書き込み時に Write Barrier を発火。

### 5.4 文字列の3階層表現
1. **Empty / 6-byte Inline ASCII (SSO)**: ヒープ確保ゼロ。
2. **`AtomString`**: `AtomTable` 内のインターン文字列（識別子・プロパティ名・短いリテラル）。lone UTF-16 サロゲートを含む文字列は `AtomTable` の UTF-16 サイドテーブルに正確なコード単位を保持し、`&str` ビューは lossy になる。`Runtime::format_value` / `read_string_value` は表示用の lossy UTF-8 ビューであり、正確なコード単位が必要な場合は `js_string_utf16` / `Runtime::read_string_units` を使う。
3. **`HeapString`**: 動的生成文字列。全文字 `<= U+00FF` なら **`Latin1(Box<[u8]>)`**、絵文字や日本語を含む場合のみ **`Utf16(Box<[u16]>)`** に格納。lone サロゲートも `Utf16` のコード単位として保持できる。

---

## 6. フロントエンド & 32bit固定長レジスタVM

### 6.1 Flat Arena AST (`AstArena`)
- `ExprId(u32)` / `StmtId(u32)` でフラットな `Vec<Expr>` / `Vec<Stmt>` をインデックス参照。
- `Runtime::compile` / `Runtime::compile_module` 内でバイトコード生成直後に `AstArena::clear()` を呼び出し、`O(1)` で一括解放。

### 6.2 32bit固定長命令フォーマット (`Instruction(u32)`)
```text
ABC  : [ op: 8bit ][ A: 8bit ][ B: 8bit ][ C: 8bit ]
ABx  : [ op: 8bit ][ A: 8bit ][ Bx: 16bit (unsigned) ]
AsBx : [ op: 8bit ][ A: 8bit ][ sBx: 16bit (signed) ]
```

- ゼロコスト例外テーブル (`ExceptionHandler`) による `try / catch / finally` 実装。
- Lua方式の **Open / Closed Upvalue** クロージャ、`SuspendedAsyncFrame` による `async / await`。
- **非同期ジェネレータ / `for await...of`**: `async function*` (宣言/式・オブジェクト/クラスの async generator メソッド) は Promise を返す `next`/`return`/`throw` を持つ async generator オブジェクトを生成する。複数呼び出しは FIFO キュー (`AsyncGeneratorRequest`) で処理され、`Symbol.asyncIterator` は自身を返し、`Object.prototype.toString` は `[object AsyncGenerator]` になる。本体では `await` と `yield` が使え、`yield` はオペランドを Promise 解決して待機し (thenable 含む)、reject 時は yield 位置に throw を注入する。sync/async `yield*` は委譲先へ `next`/`throw`/`return` 引数を転送し、missing throw/return プロトコルを処理する。sync/async `for-of`/`for await` のループ本体 abrupt 終了時は iterator close と `finally` 順序を実行し、suspended-yield async generator への `return(v)` は pending `finally` (と await) を実行する。generator/async generator のパラメータは呼び出し時に同期評価され、TDZ/rest/`length` を処理する。`for-let` は per-iteration binding を持ち、`await`/yield をまたぐ open upvalue は保存・復元される。`for await (... of ...)` は async 関数/generator と module top-level await で利用でき、`Symbol.asyncIterator` を優先し sync iterable は完全な `AsyncFromSyncIterator` オブジェクト/プロトタイプ (throw/return 転送、value await、close-on-rejection) 経由でフォールバックする。next 結果オブジェクトと value を tick 順序で await する。`GetAsyncIterator` / `CallIteratorNext` / `RequireObject` オペコードを追加し、`RealmData` は `async_iterator_proto` / `async_generator_proto` を保持する。パーサは sync 文脈の `for await`、`for await...in`、classic `for await (;;)` を拒否する。
- **アロー関数の字句捕捉 / derived constructor**: アロー関数は定義フレームの `this`/`new.target`/`super`/`[[HomeObject]]` を `JsFunction` の lexical フィールド（共有 `this_cell`、`super_init_cell`、`this_placeholder_cell`、`lexical_new_target`、`lexical_super_owner`）へ捕捉し、ネスト/エスケープ/class field/static block/async/generator フレームでも保持する。derived constructor は `this` セルを `JsValue::TDZ` で開始し、super constructor 呼び出し用の pre-allocated placeholder を別の共有セルに保持する。`LoadThis`/`GetSuperProp` は TDZ 読み出しで `ReferenceError` を投げ、`super()` 成功後に共有 `this` セルを実オブジェクトへ更新する（pre-super アローも同じセルを参照）。`super()` は単一初期化で、2回目は super constructor 実行後に `ReferenceError`。derived return は object を許可、primitive は `TypeError`、未初期化 `undefined` は `ReferenceError`。`super()` 前の `super.prop`/`this` 参照も `ReferenceError`。class field/static block の `new.target` は `undefined` として有効。
- **既知の残存制限**: direct eval は呼び出し元のレキシカル/パラメータ/upvalue/`arguments`/`with` 環境を参照し、TDZ/const/strict/closure/GC と非 strict eval の var 競合検査に対応するが、非 strict direct eval の `var`/関数宣言は eval ローカルに留まり呼び出し元の var/パラメータ環境へリーク・更新せず、eval ソース内のパーサ文脈依存 `new.target`/`super` は未対応（`SyntaxError`）。indirect eval はグローバル環境で評価する。パーサ深さ 128 によりネスト呼び出しは約126段まで、メソッドチェーンはテストスレッド（2 MB）で約300段・CLI の main スタックでは1000段まで検証済み。コンパイラ深さは192。定数プール 65,536・IC スロット 65,535・i16 ジャンプ ±32,767 は long-jump フォールバックなしのハード上限。その他の残存制限は [README.md](../README.md)/[SECURITY.md](../SECURITY.md)/[CHANGELOG.md](../CHANGELOG.md) を参照（表示用 `format_value`/`read_string_value` の lossy 性、Promise の cross-realm タグ/then の exotic 要件、Array の compact elements + 単一 frozen flag、`String.prototype.normalize` の identity と locale 無視、Date local=UTC、単一 Runtime `SharedArrayBuffer`、`FinalizationRegistry` のマイクロタスク近似、WeakMap/WeakSet の upsert/metadata ギャップ、detached DataView getter の 0 契約）。
- **バッファ / weak collection / FinalizationRegistry**: resizable `ArrayBuffer` は `maxByteLength`/`resizable`/`detached`/`resize`/`transfer`/`transferToFixedLength` を実装し、grow は zero-fill、transfer は旧バッファを detach して固定長/可変長の新バッファを返す。TypedArray は auto-length/fixed-length の tracking/shrink/out-of-bounds/detached bounds を持ち、DataView も resizable/detached を扱う。growable/fixed `SharedArrayBuffer` は `grow`/`slice`/views/独立 prototype を持ち、structuredClone は resizable/shared buffer を保持してコピーする。`WeakMap`/`WeakSet`/`WeakRef`/`FinalizationRegistry` は Object/Array/Function/NativeFn/HostObject/非登録 Symbol を `CanBeHeldWeakly` として受け入れ、`Symbol.for`/primitive を `TypeError` で拒否する。WeakMap/WeakSet constructor は iterator protocol に従い、エラー時に iterator を close する。
- レキシカルに隔離された **ES Modules** (`compile_module` + cell ベース live binding (`NewCell` / `GetCell` / `SetCell` / `InitCell`) + `ImportModule` / `ImportBinding` / `ExportBinding` / `RegisterReExport` / `RegisterStarExport` / `FinalizeModule` + `module_cache` / `module_records` による循環参照対応)。名前付き再エクスポート・`export *` / `export * as`・不変 namespace (`Symbol.toStringTag = "Module"`・非拡張・データプロパティを cell から同期) を実装し、export/import 名は予約語・エスケープ済みキーワード・文字列リテラル (`export { x as default }`・`export { x as "foo-bar" }`・文字列 import/再エクスポート・`export * as "..."`) を受け付ける。top-level `await` は `SuspendedAsyncFrame` と `MicrotaskQueue` で中断・再開する。module 評価 Promise は namespace で解決され、静的 importer は未完了の非同期依存を待機し、動的 `import()` は評価 Promise に連鎖する。循環参照では実行中スタック上の module を待機せず、未初期化 lexical export の読み出しは TDZ `ReferenceError` を返す。
- **正規表現エンジン** (`crates/js_vm/src/regexp.rs`): 通常パターンは AST からの前方ワンパスコンパイル + 入力位置ごとの定数世代重複排除 + 非アンカー検索の開始位置同時シードにより `O(pattern_len * input_len)` 最悪計算量を実現し、ReDoS を回避。後方参照 (`\1`…, `\k<name>`) と後読み (`(?<=...)`/`(?<!...)`) を含むパターンはステップ上限付きバックトラッカで実行し、上限超過時は `RangeError` を返す。入力とキャプチャは UTF-16 コード単位で処理し、`u` なしではサロゲートコード単位、`u`/`v` ではコードポイント単位で照合する。`RegExp.source` は生コンストラクタソースを保持し、`escape_regexp_source` で `/`・改行・行終端をエスケープする。`RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]` と species split を実装し、`String.prototype` の各メソッドはカスタム Symbol メソッドへディスパッチする。
- **RegExp の残存制限**: `MAX_PIKE_STEPS = 50_000_000`、`MAX_BACKTRACK_STEPS = 500_000` で、いずれも超過時は catch 可能な `RangeError`（"RegExp execution step limit exceeded"）を返す。Unicode 18.0.0 の完全な property escapes（General_Category / Script / Script_Extensions / binary properties、`Bidi_Mirrored` を含む）を `unicode_props.rs` の生成テーブルで提供し、`v` mode は集合演算 (`--`/`&&`)、ネストクラス、`\q{...}`、予約句読点、string disjunction の case folding を実装する。大文字小文字の無視は Rust `to_lowercase` による simple case folding で、完全な Unicode CaseFolding（multi-character folding 等）ではない。非組み込み regexp-like オブジェクト向け `RegExp.prototype[Symbol.split]` の generic `exec` fallback はコード単位ステッピング/フラグ処理が簡略化されている。`index`/`indices`/`lastIndex` は UTF-16 コード単位へ変換する。

### 6.3 リソース制限（Fuel / Work Checkpoint / 深さ / ヒープ）
- **Fuel**: `DEFAULT_MAX_FUEL = 10_000_000`。`tick_fuel` が関数呼び出し/コンストラクト/後方ジャンプで `fuel: u64` を消費する。`max_fuel == 0` で fuel は無制限だが、`InterruptHandle` (`AtomicBool`) と `HostHooks::check_interrupt` は引き続きポーリングされる（`tick_fuel` 内の `check_interrupt` は 1024 回ごと、`tick_work` は直接呼び出し）。fuel はフレームスタックが空のトップレベル `execute_chunk`/`execute_module_chunk` と、トップレベルの `drain_microtasks` 1 回につき 1 回リセットされる。
- **Work checkpoint**: `tick_work` は `work_step`/`alloc_work_step` 経由で 1024 反復ごとに呼ばれ、Array/String/TypedArray/Map/Set/Promise/WeakMap/WeakSet/JSON/clone などの組み込みループで中断と fuel を確認する。`alloc_work_step` は同じタイミングで `gc_safepoint` も実行する。RegExp は `StepLimiter` が 4096 ステップごとに `tick_work` をポーリングする。`VmError::Interrupted` は catch 不能。
- **呼び出し深さ**: `DEFAULT_MAX_CALL_STACK_DEPTH = 1024`。通常呼び出しに加え `execute_chunk`、module エントリ、generator/async 再開でも `max_call_stack_depth` を確認し、超過は catch 可能な `RangeError`。
- **パーサ/コンパイラ/JSON/clone 深さ**: パーサ 128（超過は `SyntaxError`）、コンパイラ 192（コンパイルエラー）、`JSON.parse` 128（`SyntaxError`）、`JSON.stringify` 128（`RangeError`）、`structuredClone` 128（`RangeError`）。ネスト呼び出しはパーサ深さにより約126段まで、メソッドチェーンはテストスレッドで約300段・CLI の main スタックで1000段まで検証済み。コンパイル時のハード上限は定数プール 65,536、IC スロット 65,535、i16 ジャンプオフセット ±32,767（long-jump フォールバックなし）。定数/ローカル参照はハッシュ索引化され、20k 定数+ローカル・320k 参照（約2.45 MB の合成関数）を debug で約0.5秒でコンパイルできる。
- **ヒープ上限と単一割り当て**: `max_heap_objects` は全 Arena の live allocation 数、`max_heap_bytes` は近似値 `approx_heap_bytes` で判定する（`gc_safepoint` と `ensure_heap_bytes` が GC を 1 回試行した後に catch 不能な `OutOfMemory` を返す）。`approx_heap_bytes` は objects×64 / prop_slots×96（+ values の `JsValue` 分）/ accessors×32 / exotics×64 / functions×80 / upvalues×24 / bigints×48+limbs / host_objects×64 / async_frames×256 / native_fns×size / symbols×24、buffers 実長、arrays (`len×8+32`)、strings (`len_utf16×2+24`)、protos×128、shapes×64、Map/Set の entry/value storage と table overhead を加算する。`Map.set`/`Set.add` は payload 増分を事前チェックし、`structuredClone` も Map/Set payload を clone 前に検証する。単一割り当ては `MAX_SINGLE_ALLOC_BYTES = 512 * 1024 * 1024` で制限し、配列/バッファ/文字列/JSON/clone/typed array/Promise combinator で事前チェックする。BigInt は `MAX_BIGINT_BITS = 1_000_000` と文字列/パース/累乗の追加上限を持つ。

---

## 7. Incremental Tri-Color Mark & Sweep GC

### 7.1 インクリメンタル動作と Write Barrier
- `Runtime::gc_step(work_budget)` により `Idle` → `Marking(Tracer)` → `Sweeping(SweepState)` → `Idle` を分割実行可能。マーキングは gray stack のノード数、スイープはアリーナごとのスロットカーソルで `work_budget` を消費し、スイープもインクリメンタルに進捗する。
- `incremental_active` 中のヒープ書き込み（`Object` / `PIC` / `Array` / `Map` / `Set` / `Upvalue` / `Promise` の状態・reaction / microtask queue / native fn backing / symbol プロパティキー等）で `Heap::write_barrier` が `barrier_buffer` へ記録し、次ステップおよびルート再走査時に回収漏れを防止。
- スイープ中に JS 実行や埋め込み側から新規確保されたスロットは、未処理のアリーナではスイープモードにより Black 扱い（現在サイクルで回収しない）となり、処理済みアリーナでは White のまま次サイクルへ送られる。これにより `gc_step` 間の割り当てや変更があっても到達可能オブジェクトを誤って回収しない。
- 閾値自動起動 (`gc_threshold`)、`max_heap_objects` / 近似 `max_heap_bytes` による `OutOfMemory` ガード、`--stress-gc` モードを完備。バイト上限は safepoint と大きな確保前の `ensure_heap_bytes` で確認し、単一確保は 512 MiB 上限（詳細は §6.3）。
- 残存制約: `ShapeTree`（形状・遷移）、`Heap::protos` / `Heap::feedback`（コンパイル済み bytecode proto と IC）、`Runtime::atoms` (`AtomTable`、lone サロゲート用 UTF-16 サイドテーブルを含む) は非 GC メタデータであり単調増加する。これらの ID はバイトコード・関数・shape・値に generation 無しで埋め込まれているため、回収には ID 生成・コンパクションを含む広範な再設計が必要である。Realm 破棄でオブジェクト・native 関数・symbol は回収されるが、これらメタデータは解放されない。

### 7.2 Native 関数・Symbol・Realm の GC ルート
- `NativeFn(NativeFnId)` と `Symbol(SymbolId)` を `GcNode` / `TraceSink` / `Tracer` に追加し、`Tracer::mark_value` が native 関数値・symbol 値をマークする。
- `NativeKind` の子（`PromiseSettler` の promise/guard、`PromiseAllStep` / `PromiseAllSettledStep` の配列・remaining・target、`PromiseAnyRejectStep` の配列・remaining・reject、`PromiseFinally` の callback/target、`PromiseFinallyPass` の target/value、`Bound` の target/this/args）と `backing_object` は native 関数エントリのマーク時にトレースされる。`call_native` は実行中の native 関数値を root する。
- Native 関数エントリは未マークならスイープされ、dead スロットは不活性プレースホルダへクリアしたうえで free-list 再利用される。呼び出し・プロパティ参照・`format_value` は dead/freed ID を安全に扱う（`TypeError` / `undefined` / `[Function]`）。
- 通常の symbol は値・microtask・オブジェクトのプロパティスロット・生存オブジェクトの `Shape` の symbol キーからマークされ、到達不能なら回収される。well-known symbol（`match`/`replace`/`search`/`split`/`matchAll` を含む全13 SymbolId。`description`/`toString`/`String()`/wrapper accessor は仕様準拠の `Symbol.*` 名を返す）と `Symbol.for` レジストリは `scan_roots` で常にマークされる。
- `WeakKey` は Object/Array/Function/NativeFn/HostObject/非登録 Symbol を表現し、`WeakMap`/`WeakSet`/`WeakRef`/`FinalizationRegistry` のキー/ターゲット/トークンに使う。`mark_ephemerons` は live key を持つ WeakMap value を fixpoint でマークし、`prune_weak_containers` は死んだ WeakMap/WeakSet キーを除去し WeakRef を clear する。live な FinalizationRegistry は dead target の登録を除去し、held value と cleanup callback をマイクロタスク (`MicrotaskJob::FinalizationRegistryCleanup`) に積んで `drain_microtasks` で呼び出す。`JsFunction.lexical_this_placeholder`、`CallFrame.this_placeholder_cell`、`SuspendedAsyncFrame.this_placeholder_cell` も GC トレース対象。
- `RealmData.destroyed` が立った Realm は `scan_roots` から除外され、`global_lexicals` / `module_cache` / `module_records` / `cell_exports` / `promise_rejection_tracker` はクリアされる。モジュールの binding cell・namespace・import_meta・評価 Promise、`cell_exports` の逆引き参照、`SuspendedAsyncFrame` / `CallFrame` の `module_ns` は GC ルートとしてトレースされる。`NativeKind::ModuleImportFulfill` は対象 import Promise をトレースする。`Runtime::destroy_realm(realm)` はデフォルト Realm (`RealmId(0)`)・不明・破棄済み Realm に対して `false` を返し、破棄済み Realm は `create_realm()` がスロット再利用する。`MicrotaskQueue` のジョブは発生元 Realm を保持しており、破棄時に該当 Realm のジョブは除去される。

- マイクロタスクジョブは `QueuedMicrotask { realm, job }` として発生元 `RealmId` を保持し、`Runtime::drain_microtasks(realm)` はその Realm のジョブだけを FIFO で実行して他 Realm のジョブを残す。Promise reaction は `PromiseRecord.realm`、async 再開は `SuspendedAsyncFrame.realm`、`queueMicrotask` は呼び出し元 Realm を使用する。`Runtime::destroy_realm` は破棄 Realm の待機ジョブを削除し、予約済みホストタスクは `HostHooks::cancel_task` でキャンセルして `scheduled_tasks` から除去する。`Runtime::schedule_task` のコールバックは `scheduled_tasks` に保持され GC ルートとしてトレースされる。
- Host プロパティの getter/setter 呼び出し・`call`/`construct`・`own_keys` 等のホストコールバック実行前には `HostObject::trace` の結果を一時ルートへスナップショットし、`RefMut` ボロー中に再入 GC が発生しても `RefCell` の `try_borrow` 失敗でホスト保持値が回収されないようにする。新たに symbol キーや JS 値をホストへ保存する変更には write barrier を適用する。

- async generator の `GeneratorState.requests` / `current_request`、`SuspendedAsyncFrame.generator_id` / `raw_args`、`RealmData.async_iterator_proto` / `async_generator_proto` は GC ルート/トレース対象。Realm 破棄時は async generator の待機リクエストも回収対象になる。

### 7.3 ブラウザ DOM 循環参照の回収 (`HostObject::trace`)
`HostObject` トレイトの `fn trace(&self, tracer: &mut dyn TraceSink)` により、`DOM Element -> JS Closure -> Outer Scope -> DOM Element` の言語境界をまたぐ循環参照も確実に回収する。

---

## 8. Embedder API・C ABI とマイルストーン進捗

### 8.1 Embedder 境界 (`js_vm::embedder` / `js_ffi`)
- **`Runtime` / `Realm`**: スレッド単位のランタイムと独立したグローバル/プロトタイプ/モジュールキャッシュ空間。`create_realm()` / `destroy_realm(realm)` / `is_realm_alive(realm)` を提供し、破棄済み Realm のスロットは再利用される（`RealmId` インデックスは詰めない）。破棄後は `get_global` が `undefined`、`eval_script` / `eval_module` / `drain_microtasks` がエラーを返す。
- **`HostHooks`**: `console_log`, `now_millis`, `load_module`, `resolve_module`, `load_module_utf16`, `resolve_module_utf16`, `check_interrupt`, `as_any_mut`, `on_unhandled_rejection(realm, promise, reason, handled)`, `schedule_task(realm, callback) -> Result<u64, VmError>`, `cancel_task(realm, id) -> bool` を注入可能（新規フックはデフォルト実装付き）。`load_module_utf16`/`resolve_module_utf16` は既定で既存 `&str` フックへ lossy 変換して委譲し、lone サロゲートを含む指定子は override 側で正確に扱える。`on_unhandled_rejection` は既存の JS 拒否トラッカーと併用して呼ばれる。`Runtime::schedule_task`/`cancel_task` はコールバックを GC トレースし、JS の `setTimeout(callback, delay)`/`clearTimeout(id)` はホストスケジューラへ委譲する（エンジンは delay を解釈せず、内部イベントループ/スレッドを持たない）。
- **`HostObject` / `HostFunction` / `TraceSink`**: 外部オブジェクト連携と GC トレース。`HostObject` は旧 `get_prop`/`set_prop` に加え `get_prop_key`/`set_prop_key` (symbol 対応)、`own_keys`、`HostPropertyDescriptor` を用いた `get_own_property_descriptor`/`define_own_property` (data/accessor・writable/enumerable/configurable)、`delete_own_property`、`has_property`、`is_extensible`/`prevent_extensions`、`freeze`/`seal`/`is_frozen`/`is_sealed`、`prototype`、`is_callable`/`call`、`is_constructor`/`construct`、`trace(&self, &mut dyn TraceSink)` を提供する。`HostFunction` は `FnMut` 状態付きコールバックに `with_trace`/`with_constructor`/`with_constructor_prototype` を組み合わせた呼び出し可能ホストの簡易ラッパー。ホスト列挙は `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`assign`/`JSON.stringify`/`for...in`/スプレッドへ反映され、`\0` 内部アトムは隠蔽される。呼び出し可能ホストは `typeof === "function"`、`Function.prototype` 継承（`prototype()` 未指定時）、`call`/`apply`/`bind`、`new`、`Reflect.construct`、`instanceof` に対応する。制約: ホストオブジェクトは `Proxy` target にできず、`structuredClone` は拒否する。`Object.freeze`/`seal`/`isFrozen`/`isSealed` はデフォルトフックで own descriptor と `prevent_extensions` に基づいて動作する。
- **`MicrotaskQueue`**: `QueuedMicrotask { realm, job }` として `RealmId` でタグ付けし、`drain_microtasks(realm)` は対象 Realm の FIFO のみを実行する。`has_pending_microtasks()` は全体、`has_pending_microtasks_for(realm)` は Realm 単位。Promise は `PromiseRecord.realm`、async 再開は `SuspendedAsyncFrame.realm`、`queueMicrotask` は呼び出し元 Realm に積む。破棄済み Realm のジョブは別 Realm で実行されず削除される。
- **`js_ffi` C ABI**: `include/js_engine.h` が公開ヘッダ（opaque `js_runtime_t`/`JsRuntimeHandle`、バージョン/ABI マクロ、`JS_ERR_*` ステータス、所有権・スレッド規約）。エクスポート関数 (17): `js_engine_abi_version`, `js_runtime_new`, `js_runtime_free`, `js_runtime_last_error`, `js_runtime_clear_error`, `js_runtime_eval_int32`, `js_runtime_eval_to_utf8`, `js_runtime_eval_module_utf8`, `js_runtime_drain_microtasks`, `js_runtime_has_pending_microtasks`, `js_runtime_gc_step`, `js_runtime_set_max_heap_objects`, `js_runtime_set_max_heap_bytes`, `js_runtime_set_max_call_stack_depth`, `js_runtime_set_max_fuel`, `js_runtime_interrupt`, `js_runtime_clear_interrupt`。全エントリは `catch_unwind` でパニックを `JS_ERR_PANIC` に変換し、`Runtime::format_error` によるエラー詳細を保持する。モジュール評価はインラインソースオーバーライド（デフォルト `StdoutHostHooks`、ローダー未設定）に対応し、`js_runtime_eval_module_utf8` は評価後にマイクロタスクをドレインしてから namespace をフォーマットする（top-level `await` はそのドレインで進む範囲まで再開され、残りは `js_runtime_drain_microtasks` で消化できる）。`js_ffi` は `rlib`/`staticlib`/`cdylib` をビルドし、`crates/js_ffi/tests/c_smoke.c` を `cc -std=c11 -Wall -Wextra -Werror -fsyntax-only -Iinclude` で検証する。

### 8.2 マイルストーン・Wave 実装状況
1. **Milestone 1（完了・当時6クレート基盤）**: `JsValue`(NaN-boxing + 6B SSO)、`AstArena`、Lexer/Parser、32bitレジスタBytecode + Disassembler、クロージャ/Upvalue、`Shape` + IC、Tri-color GC + `HostObject::trace`/`TraceSink` + `--stress-gc`、`InterruptHandle`、`js_ffi`、`js_cli`（現在は7クレート構成）。
2. **Milestone 2（完了）**: `try/catch/finally`、コンストラクタ、Property Attributes / Accessors、`Object`/`Array`/`String`/`Number`/`Math`/`Error` 組み込み拡充、4-way PIC、閾値自動GCと `OutOfMemory` ガード。
3. **Milestone 3（完了）**: テンプレートリテラル、`?.`、分割代入、デフォルト/Rest/Spread、`for...of`、`class`/`extends`/`super`/`static`、`Symbol`、スクラッチ `JSON`、`Promise` / `async-await` + `MicrotaskQueue` 実稼働。
4. **Milestone 4（完了）**: 自前 PikeVM `RegExp` (ReDoS耐性)、レキシカル隔離 ES Modules (`import`/`export`・循環参照・キャッシュ対応)、`Map`/`Set` (SameValueZero)、`ArrayBuffer`/`Uint8Array`/`Int32Array`/`Float64Array`、Write Barrier 付きインクリメンタル GC (`gc_step`)、C ABI 拡張、CLI `--module` / `--gc-stats`。
5. **ECMAScript 規格準拠拡張 Waves 1–4（完了）**:
   - **Wave 1**: `Function.prototype.{call,apply,bind,toString}`, `Function` コンストラクタ, `eval`, `Date` (Hinnant Gregorian / UTC / Local / ISO), `encodeURI`/`decodeURI`/`encodeURIComponent`/`decodeURIComponent`, `URIError`/`EvalError`。
   - **Wave 2**: `ToPrimitive` と Well-known Symbol (`@@toPrimitive`, `@@hasInstance`, `@@isConcatSpreadable`), `Object` 規格メソッド群 (`fromEntries`/`defineProperties`/`seal`/`preventExtensions`/`getOwnPropertyNames`/`getOwnPropertySymbols`), `WeakMap`/`WeakSet` (Ephemeron GC), `Proxy`/`Proxy.revocable`/`Reflect`。
   - **Wave 3**: 任意精度 `BigInt` (`JsValue` `TAG_BIGINT = 0x0037`, 全演算・`asIntN`/`asUintN`), 全11種 `TypedArray` (`Uint8Clamped` / `BigInt64` / `BigUint64` 含む), `DataView` (BE/LE 全20メソッド)。
   - **Wave 4**: Generators (`function*`, `*method()`, `yield`, `yield*`, `.next(v)`/`.return(v)`/`.throw(e)`), 論理代入 (`&&=`/`||=`/`??=`), クラス public / static / `#private` フィールド・メソッド + `#field in obj`, `arguments` (アロー関数継承含む), 動的 `import()`, 同梱 Test262 準拠スイート（28ケース）。
6. **ECMAScript 規格準拠拡張 Waves 5–7（完了）**:
   - **Wave 5**: ラベル付き文 (`label:`・`break`/`continue` 時の `finally` 実行), 分割代入式 (配列/オブジェクト/ホール/デフォルト/Rest/メンバーターゲット), タグ付きテンプレートリテラル (`InitTemplateObject`・frozen `cooked`/`raw`・`String.raw`・`\x`/`\u` エスケープ), クラス `static { ... }` 初期化ブロック + `#private` getter/setter, `Array` 名前付きプロパティ/`length`切詰め/`freeze`, `RegExp.exec`/非global `match` の `.index`/`.input`。
   - **Wave 6**: 汎用 `collect_iterable` 対応, `AggregateError`, `Promise.{allSettled, any, withResolvers, try}`, ES2023 `Array.prototype.{flatMap, findLast, findLastIndex, toReversed, toSorted, toSpliced, with}`, `Object.groupBy`, `Map.groupBy`, ES2025 `Set.prototype.{union, intersection, difference, symmetricDifference, isSubsetOf, isSupersetOf, isDisjointFrom}`, `String.{fromCodePoint, matchAll}` & 関数 replacer, `Number.{isSafeInteger, toExponential, toPrecision}` & 定数群。
   - **Wave 7**: `WeakRef` (`deref` & GC自動クリア), `queueMicrotask`, 循環参照/バッファ共有対応 `structuredClone`, 同梱 Test262 準拠スイート拡充。
7. **Strict mode / parser context validation（完了）**:
   - Script/function 先頭の `"use strict"` / `'use strict'` ディレクティブプロローグ、モジュール・クラス本体の常時 strict、ネスト関数への継承を AST/`FunctionProto`/VM フレームまで伝播。
   - Script/module パース文脈を分離し、`import`/`export` 宣言の文脈検証、トップレベル `return`、非 async の `await`、非 generator の `yield` を早期エラー化。strict モードの `eval`/`arguments` 代入・束縛、未修飾識別子の `delete`、重複仮引数、strict 予約語、legacy octal リテラル/エスケープを検証。
   - 実行時は strict 関数の `this`（undefined/null を保持）、未宣言代入の `ReferenceError`、読み取り専用/getter-only プロパティ代入と非設定可能プロパティ削除の `TypeError`、呼び出し元 strict を継承する直接 `eval` を実装。同梱 Test262 準拠スイートを67ケースへ拡充。
8. **GC retention & Realm lifecycle（完了）**:
   - native 関数エントリ（Promise settler / combinator step / finally wrapper / `bind` bound 関数）と通常の `Symbol` を GC 管理化し、`NativeKind` の子と `Symbol.for` / well-known symbol / 生存 shape の symbol キーをトレース。未到達エントリはスイープしてスロットを再利用。
   - `Runtime::destroy_realm` による Realm 破棄（レキシカル・モジュールキャッシュ・拒否トラッカー・GC ルートの解放）と `create_realm` の破棄スロット再利用。デフォルト Realm の破棄は拒否。
   - `gc_step(work_budget)` のスイープをアリーナカーソル方式で分割実行し、スイープ中の新規確保をスイープモードで保護。Promise 状態/reaction と microtask queue の write barrier を追加。
   - `stage14_gc_retention.rs` で Promise/bind/Symbol のソーク回収、Realm 破棄・再利用、インクリメンタルスイープ、Promise reaction の stress GC を検証。`ShapeTree` / `protos` / `feedback` / `AtomTable` の単調増加は既知の残存制約として文書化。
9. **高度な RegExp 機能（完了）**:
   - 先読み/後読み (`(?=...)`/`(?!...)`/`(?<=...)`/`(?<!...)`)、数値/名前付き後方参照 (`\1`…/`\k<name>`)、名前付きキャプチャグループと `match.groups`、`d` フラグの `match.indices`/`indices.groups`、`RegExp.prototype.compile`、`source`/`flags`/`global`/`ignoreCase`/`multiline`/`dotAll`/`sticky`/`unicode`/`unicodeSets`/`hasIndices`/`lastIndex` の自前プロパティを実装。
  - `u` はコードポイント単位、`u` なしは UTF-16 コード単位で照合し、`\u{...}` とサロゲートペアエスケープ、Unicode 18.0.0 の完全な `\p{...}`/`\P{...}`（General_Category / Script / Script_Extensions / binary properties、`Bidi_Mirrored` を含む）を提供する。`v` は集合演算 (`--`/`&&`)、ネストクラス、`\q{...}`、予約句読点、string disjunction の case folding をサポートする。未対応の Unicode プロパティは SyntaxError とする。
  - `String.prototype.{match,matchAll,replace,replaceAll,search,split}` は名前付きグループ・`indices`・キャプチャ付き `split`・置換パターン (`$1`/`$&`/`$<name>`) を処理し、カスタム `Symbol.*` メソッドへディスパッチする。`RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]` と species split を実装し、`RegExp.source` は生コンストラクタソースを保持する。入力・キャプチャ・`index`/`indices`/`lastIndex` は UTF-16 コード単位で扱う。
  - `stage15_regexp_advanced.rs`、`stage26_regexp_protocol.rs` (12 tests)、`stage30_regexp_utf16.rs`、`stage30_regexp_lastindex.rs`、`stage32_small_edges.rs` と Test262 ケースで検証。
10. **Promise 解決手順と finally / thenable 対応（完了）**:
   - `resolve_promise` は ES の Promise Resolution Procedure を実装し、同一 promise への自己解決を `TypeError` で拒否、object/function の `then` を Get（getter の throw は reject に変換）、呼び出し可能な `then` は `MicrotaskJob::PromiseThenable` で非同期に 1 回だけ呼び出す。thenable 内の resolve/reject は共有 guard オブジェクトで冪等化し、Throw は reject に伝播する。
   - `Promise.resolve` は同一 Realm の Promise をそのまま返しつつ thenable を解決手順で変換する。`Promise.reject` は解釈せず即時 reject。`new Promise` は `new` 必須（native コンストラクタ呼び出し種別を `Runtime` で追跡し、`extends Promise` の `super` は construct 扱い）、executor の throw は guard 経由で reject。
   - `then`/`catch` は非 callable ハンドラを pass-through し、ハンドラの戻り値・throw を解決手順経由で派生 Promise に反映する。`finally` はコールバックを引数なしで呼び、戻り値の Promise/thenable を待って元の値/理由を透過し、コールバックの throw/戻り Promise の reject は派生 Promise を reject する (`PromiseFinally` / `PromiseFinallyPass`)。
   - `all`/`allSettled`/`any`/`race` は `PromiseResolve` 相当で入力 thenable を吸収し、順序・空 iterable・最初の reject/resolve (`Promise.any` の AggregateError と guard 付き reject) を維持する。
   - `stage15_promise_semantics.rs` と Test262 ケース (`built-ins/Promise/{thenable,finally,combinators-thenables}.js`) で thenable 解決、finally、コンビネータ、rejection tracker、stress GC を検証。
11. **Proxy 不変条件と structuredClone 強化（完了）**:
   - `Proxy` の全13 trap (`get`/`set`/`has`/`deleteProperty`/`ownKeys`/`getOwnPropertyDescriptor`/`defineProperty`/`getPrototypeOf`/`setPrototypeOf`/`isExtensible`/`preventExtensions`/`apply`/`construct`) を実装し、receiver 引数と `null`/`undefined` trap の target フォールバック、非設定可能/非拡張 target に対する仕様の不変条件（`ownKeys` の重複・欠落・余分、`getOwnPropertyDescriptor` の互換性、`apply`/`construct` の呼び出し可能性・コンストラクタ性など）を `TypeError` で強制。`Reflect.*` は Proxy trap を経由し、`revoke` 済み Proxy では全操作が `TypeError`。
   - `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`defineProperty`/`assign`/`isExtensible`/`preventExtensions`/`getPrototypeOf`/`setPrototypeOf` と `JSON.stringify` が Proxy の `ownKeys`/`getOwnPropertyDescriptor`/`get`/`set`/`defineProperty` 等を尊重。
   - `structuredClone` は `transfer` で ArrayBuffer をコピーせず移動し元バッファと参照ビューを切断（`byteLength`/`length` を0化）、Error の `name`/`message`/`stack`/`cause`/独自列挙プロパティ（および AggregateError の `errors`）を保持、Map/Set/Date/RegExp/TypedArray/DataView/ArrayBuffer/配列/プレーンオブジェクト/循環を複製し、関数/シンボル/WeakMap/WeakSet/WeakRef/FinalizationRegistry/Promise/Proxy/HtmlDda/ホストオブジェクトを `TypeError` で拒否する（resizable/shared buffer 対応は項目26で追加）。
   - `stage18_proxy_clone.rs` と Test262 ケース (`built-ins/Proxy/{traps-and-invariants,enumeration-and-json}.js`, `built-ins/structuredClone/{transfer,types-and-errors}.js`) で検証。`for...in` とオブジェクトスプレッド (`CopyProps`) の Proxy trap 対応は stage29_proxy_enumeration.rs で追加検証済み。同梱 Test262 準拠スイートは現在 214 `.js` / 9 `_FIXTURE.js` / 205 collected。
12. **Embedder / Host API 拡張と Realm 別マイクロタスク（完了）**:
   - `HostObject` に symbol キー、ownKeys、`HostPropertyDescriptor` (data/accessor と writable/enumerable/configurable)、define/delete/has、拡張性、callable/constructable をデフォルト実装付きで追加し、VM のプロパティ読み書き・`typeof`・`instanceof`・`Function.prototype.{call,apply,bind,toString}`・`Object.*` 列挙・`JSON.stringify`・`for...in`・スプレッドへ統合した。HostFunction で状態付きコールバックと GC トレースを提供し、`browser_dom.rs` で独自 descriptor/ownKeys と呼び出し可能ホストを実演。
   - `HostHooks` に `on_unhandled_rejection` とホスト駆動タスクスケジューラ (`schedule_task`/`cancel_task`、`setTimeout`/`clearTimeout`) を追加。`Runtime::scheduled_tasks` はコールバックを GC ルートとしてトレースする。
   - `MicrotaskQueue` を Realm タグ付きにし、`drain_microtasks(realm)`/`has_pending_microtasks_for(realm)` を Realm 単位化。Promise reaction / thenable / async 再開 / `queueMicrotask` の全エンキュー箇所で適切な Realm を記録し、Realm 破棄時は待機ジョブと予約タスクを破棄する。
   - `stage19_host_api.rs` で host プロパティ列挙/descriptor/define/delete/has/extensibility、アクセサ、呼び出し可能/構築可能ホスト、`HostFunction` の GC トレース、Realm 別マイクロタスク分離と破棄、未処理拒否/タスクフック、stress GC を検証。
13. **高度な ES Modules 機能（完了）**:
   - module トップレベル宣言を cell ベース binding (`NewCell` / `GetCell` / `SetCell` / `InitCell`) にし、named / default / namespace import を live binding 化。`export default function/class` の名前付き binding も live。`export *` (default 除外・曖昧名除外・local export 優先)、`export * as ns`、名前付き再エクスポート (`export { a as b } from`) と imported binding の再エクスポートを実装。
   - namespace は null prototype・非拡張・`Symbol.toStringTag = "Module"` で、export ごとの列挙可能・`writable: true`・`configurable: false` データプロパティを cell 更新と同期する (直接 `heap.get_property` からも最新値; own-key は UTF-16 コード単位でソート)。未初期化 lexical export の参照は TDZ `ReferenceError`。ローカル export は依存評価前に部分 finalize して TDZ を維持し、import 解決後に star / re-export を追加して完全 finalize する。
   - module entry proto を async 対応にし、top-level `await` を既存の `SuspendedAsyncFrame` / `MicrotaskQueue` で再開。`eval_module` / `compile_module` の公開シグネチャは維持し、`eval_module` は namespace を同期返却 (再開は `drain_microtasks`)。module 評価 Promise は namespace で resolve され、静的 importer は pending な依存 Promise を待機、循環中スタック上の module は待機せず、動的 `import()` は評価 Promise に連鎖する。async module の reject は cache 参照・importer・dynamic import に伝播する。
   - module 早期エラー (module 常時 strict、script での `import`/`export`/top-level `await`、非 async 関数内 `await`、top-level `new.target`、重複 export 名、import binding への代入、未定義 local export) を検証。`stage17_modules_advanced.rs` と Test262 モジュールケース (live bindings / re-exports / namespace / top-level await / dynamic import / negative) で検証。namespace の own-key は UTF-16 コード単位でソートされ、descriptor は `writable: true`/`enumerable: true`/`configurable: false` を再現し、`Object.freeze`/代入/defineProperty を Module Namespace exotic として拒否する (`stage29_module_namespace.rs`)。複雑な循環 re-export/star グラフはテスト済みケース以外ではベストエフォート。
14. **リソース制限とランタイム硬化（完了）**:
   - builtin ループに 1024 回ごとの work checkpoint (`work_step`/`alloc_work_step`) を追加し、`tick_work` で fuel/中断フラグ/`HostHooks::check_interrupt` を確認。`max_fuel == 0` でも中断ポーリングは継続する。
   - RegExp に `StepLimiter`（4096 ステップごとのポーリング）と `MAX_PIKE_STEPS`/`MAX_BACKTRACK_STEPS` を導入し、超過を `RangeError` 化。`drain_microtasks` の燃料リセットと generator/async 再開の呼び出し深さチェックを追加。
   - パーサ 128 / コンパイラ 192 / JSON 128 / clone 128 のネスト上限、`ensure_heap_bytes` と 512 MiB 単一割り当て上限、法外な配列/文字列/BigInt/Promise 結果長のチェックを追加。`approx_heap_bytes` に BigInt limbs・プロパティスロット値・protos/shapes を反映。
   - `stage20_limits.rs` で検証。ワークスペースのテストは全464件（`#[test]`）、同梱 Test262 は 214 `.js` / 9 `_FIXTURE.js` / 205 collected、`compliance_suite` は `passed >= 205` を要求する。
15. **グローバル環境統一とブラウザ埋め込み（完了）**:
   - グローバルオブジェクトを単一の真実の源とし、`globalThis` を追加。script トップレベル `let`/`const`/`class` は `global_lexicals` に置き、TDZ・const 代入・再宣言を検査。未宣言識別子の読み出しは `ReferenceError`、`typeof` は `GetGlobalOrUndef` で未宣言名を `"undefined"` にする。
   - `Runtime::new` / `HostObject` / `HostHooks` によるブラウザ埋め込み API（`stage11_browser_embed.rs`）、strict mode（`stage13_strict_mode.rs`）、拡張組み込み（`stage14_builtins.rs`）を検証。
16. **非同期ジェネレータと `for await...of`（完了）**:
   - `async function*` (宣言/式・オブジェクト/クラスの async generator メソッド)、Promise を返す `next`/`return`/`throw`、FIFO 同時リクエストキュー、`Symbol.asyncIterator`/`[object AsyncGenerator]`、`await`/`yield` (yield オペランドの await、reject 時の throw 注入)、async `yield*` を実装。
   - `GetAsyncIterator`/`CallIteratorNext`/`RequireObject` を追加し、`for await...of` を async 関数/generator と module top-level await でサポート。async iterable 優先・sync iterable フォールバック、next 結果と value の await、sync 文脈/`for await...in`/`for await (;;)` のパースエラーを実装。
   - `RealmData.async_iterator_proto`/`async_generator_proto` と GC トレース (リクエストキュー/`current_request`/async frame の `generator_id`/`raw_args`) を追加。`stage21_async_generators.rs` (7 tests) と Test262 の async-generator/for-await-of ケースで検証。
   - 制約: 上記の初期制約は milestone 20/21 で解消済み（loop-body IteratorClose、`yield*` 引数転送、pending `finally`、parameter timing/TDZ/`length`、`AsyncFromSyncIterator`、open upvalue、for-let freshness、tick ordering）。direct eval のレキシカル/パラメータ環境は milestone 30 で実装済み（公式 async-generator は 631/631）。残る制約は非 strict direct eval の var/関数宣言リークと eval 内の `new.target`/`super`、表示用 lossy string view など。
17. **Test262 修正（完了）**:
   - `for await` の分割代入パターン（配列/オブジェクトの宣言・代入・デフォルト・Rest）と分割代入時の IteratorClose、`switch` 内 lexical 宣言の hoisting と単文宣言エラー、`Promise.all`/`allSettled`/`any`/`race` のストリーミング反復とエラー時の iterator close、TypedArray 共有 prototype accessor と constructor chain、Unicode 空白/行終端、async generator 自身の `prototype` オブジェクトと `SetFunctionName` を修正。`stage22_test262_fixes.rs` (8 tests) で検証。
   - 残課題: direct eval のレキシカル/パラメータ環境は milestone 30 で修正済み（公式 async-generator 631/631、eval 11/11）。公式プローブでは `arrow-function` 341/348（syntax/eval/restricted-property の既存制約）、`WeakMap` 107/141（upsert proposal/metadata/newTarget/array accessor）、`WeakSet` 77/85、`WeakRef` 23/29 が残る。以前のパラメータ評価順序/TDZ/`length`、loop-body IteratorClose、async-from-sync tick、for-let freshness、Promise capability/subclass は stage24/stage26/stage31 と commit 9d6f67b/1567eb8/d517748/50431ba で修正済み。
18. **Issue 修正バッチ（完了）**:
   - 先頭/末尾ドット小数リテラル (`.5`/`.5624`/`.01`・指数形式・`1.`/`1.e2`・`1..toString()`) を追加し、`a.5`/`a?.5`/`1.toString()` は `SyntaxError` のまま維持。ASI も保持。`stage23_issues_syntax.rs` と `language/expressions/leading-dot-decimals.js` で検証。
   - 識別子・プロパティ名・ラベル・private 名で `\uXXXX`/`\u{...}` エスケープをサポートし、コードポイント/識別子文字を検証してエスケープされた予約語を識別子位置で拒否する。文字判定は `unicode_id.rs` の Unicode 18.0.0 `ID_Start`/`ID_Continue` テーブルで行う（commit dccd5f5、`js_syntax/tests/unicode_identifiers.rs` 8 tests）。strict/redeclaration/scope early errors は `js_syntax/tests/parse_validation.rs` 11 tests で検証する（commit 923c752）。
   - lone UTF-16 サロゲートエスケープを `AtomTable` の UTF-16 サイドテーブルと heap `Utf16` 文字列で保持し、`length`/`charCodeAt`/`codePointAt`/`charAt`/`slice`/`substring`/`substr`/`at`/`concat`、全 String メソッド (search/trim/case/repeat/pad/split/replace/replaceAll/iterator/`String.raw`)、`String` コンストラクタ/`fromCharCode`/`fromCodePoint`、`+`、ToString、テンプレート/タグ付きテンプレート、`JSON.parse`/`stringify`、`Array.prototype.join`、RegExp 入力/キャプチャ/`source`、計算プロパティキー、UTF-16 module specifier hooks で正確なコード単位を維持する（stage25/stage30/stage31/stage32）。`Runtime::format_value`/`read_string_value` は表示用 lossy ビューであり、正確な単位には `js_string_utf16`/`read_string_units` を使う。
   - `in`/`Reflect.has` を Function/NativeFn (backing object・関数 own プロパティ・`Function.prototype` チェーン) で動作させ、アロー関数は own `prototype` を報告しないようにした。primitive は引き続き `TypeError`。class static setter は `SetProp`/`SetElem`/`Reflect.set`/`Object.defineProperty`/`super` 経由でコンストラクタ関数を `this` に受け取る (Babel private static field ヘルパー対応)。class/object メソッドと async 非ジェネレータ関数の constructability/prototype metadata は stage29_function_prototype.rs と commit 6f8b8bc で修正済み。
   - module export/import 名で予約語・エスケープ済みキーワード・文字列リテラルをサポートし、live binding・動的 `import()`・namespace アクセスを維持する。`for..in` は分割代入の宣言/代入パターンを per-iteration lexical scope と `var` hoisting 付きでサポートする。`switch` 内 lexical hoisting は `fa5eb2e` で修正済みで、本バッチは回帰テストを追加した。
   - 検証: `stage23_issues_syntax.rs` (7 tests)、`stage23_issues_vm.rs` (6 tests)、curated Test262 は現在 214 `.js` / 9 `_FIXTURE.js` / 205 collected（gate `passed >= 205`）。
19. **Unicode 18.0.0 と strict/redeclaration parse early errors（完了）**:
   - `crates/js_syntax/src/unicode_id.rs` に Unicode 18.0.0 の完全な `ID_Start`/`ID_Continue` テーブルを生成し、識別子・エスケープ・予約語判定を近似から置換。`crates/js_syntax/tests/unicode_identifiers.rs` (8 tests) で多言語スクリプト、Other_ID_Start/Continue、ZWNJ/ZWJ、エスケープを検証。
   - strict mode/再宣言/スコープ early error を parser で強化し、script lexical/var/function 衝突、block/catch/for/switch、module import/export 衝突、strict 予約語/legacy octal/重複仮引数等を検証。`crates/js_syntax/tests/parse_validation.rs` (11 tests)。
20. **Async iterator / loop / async generator / Promise capability 完了**:
   - loop-body IteratorClose と finally 順序、sync/async `yield*` の next/throw/return 引数転送、generator/async generator の pending finally 実行と同期パラメータ評価/TDZ/`length`、for-let per-iteration freshness、`AsyncFromSyncIterator` の完全な wrapper/prototype/close-on-rejection、await/yield をまたぐ open upvalue 保存・復元を実装（commit 9d6f67b, 1567eb8, d517748）。
   - NewPromiseCapability、`Symbol.species`、Promise subclass/custom capability、capability-based reactions を `then`/`catch`/`finally` と全 static combinator に実装し、for-await tick 順序を仕様に合わせた（commit 50431ba）。
   - 検証: `stage24_async_semantics.rs` (7 tests)、`stage26_promise_capability.rs` (6 tests)、`stage31_conformance.rs` (9 tests)、curated async-generator/for-await-of/Promise ケース。
21. **String / JSON / Array.join / RegExp / Modules の UTF-16 完全化（完了）**:
   - 全 String メソッドの lone surrogate 保持（stage25_string_surrogates.rs, 9 tests）、VM パス (spread/Array.from/indexing/own descriptors/object spread/rest/property keys/ToNumber)、JSON UTF-16 stringify/parse/replacer/gap clamp（stage30_string_vm_paths.rs, stage31_json_string_edges.rs）、`Array.prototype.join` の UTF-16 exact/cycle detection（stage32_small_edges.rs）、RegExp UTF-16 入力/キャプチャ/lastIndex/source（stage30_regexp_utf16.rs, stage30_regexp_lastindex.rs, stage32_small_edges.rs）、UTF-16 module loader/resolver hooks（stage30_module_specifiers.rs）を実装。
   - `Runtime::format_value`/`read_string_value` は表示用 lossy のまま（`read_string_units`/`js_string_utf16` が exact）。
22. **RegExp protocol / Unicode property escapes / v-mode / species / GC（完了）**:
   - `RegExp.prototype[Symbol.{match,matchAll,replace,search,split}]`、species split、generic exec fallback、Unicode 18.0.0 完全 property escapes（`unicode_props.rs`, `Bidi_Mirrored` 含む）、`v` mode の集合演算/ネストクラス/`\q{...}`/予約句読点/string disjunction case folding、`RegExp.source` raw ソース保持を実装（commit 211030e, 1ec71ab, b77a14c）。
   - well-known symbol 全 SymbolId（matchAll を含む）を GC root 化（commit a61aa26, stage30_well_known_symbols.rs）。`stage26_regexp_protocol.rs` (12 tests) で検証。
   - 残差: ignore-case は Rust simple `to_lowercase`、非組み込み Symbol.split generic fallback は簡略化。
23. **Function metadata / Proxy enumeration / HostObject freeze/seal / module namespace / Map-Set accounting（完了）**:
   - FunctionData/FunctionProto/JsFunction に method/constructability/prototype metadata を追加し、arrow/method/async non-generator は non-constructable & own prototype なし、sync/async generator は own prototype あり non-constructable、bound 関数は target の constructability を保持（commit 6f8b8bc, stage29_function_prototype.rs）。
   - `for...in` と object spread/rest を Proxy ownKeys/getOwnPropertyDescriptor/getPrototypeOf trap 経由に統一（commit 6f16818, stage29_proxy_enumeration.rs）。
   - HostObject に `freeze`/`seal`/`is_frozen`/`is_sealed` default hooks を追加（commit eae4b4e, stage29_host_freeze.rs）。
   - Module namespace の own-key を UTF-16 ソートし、descriptor を writable:true/enumerable:true/configurable:false に修正、namespace [[Set]]/[[DefineOwnProperty]]/freeze を仕様化（commit 488d8bc, stage29_module_namespace.rs）。
   - Map/Set payload/table を `approx_heap_bytes` に計上し、Map.set/Set.add/structuredClone の事前チェックを追加（commit 7e900f6, stage29_heap_accounting.rs）。
24. **Issue #7 / #8 / #9 修正（完了）**:
   - #7 Array/String/wrapper own descriptors: Array length/present canonical indices/sparse holes/frozen flags、String primitive/wrapper length/index descriptors、Object.getOwnPropertyDescriptor(s)/Reflect/hasOwn/keys/Proxy invariants/defineProperty を共通化（commit b67b98c, stage27_issue7_descriptors.rs 6 tests）。
   - #8 register-heavy array literals: 連続レジスタ fast path を speculative に compile し、register 上限時は code/constants/IC/exception handlers/nested protos/upvalues/captured-local flags を rollback して NewArray(0)+SpreadPush low-register path に retry（commit 6d650d6, stage27_issue8_array_literal.rs 6 tests）。
   - #9 regex after control headers: `if`/`for`/`while` ヘッダ直後（空 for ヘッダ含む）で RegExp literal を認識し、grouping/call/statement 後の division を維持（commit 15e3bd7, stage28_issue9_regex_header.rs 6 tests）。
25. **Sloppy `with` / wrappers / numeric coercion / Symbol ToString（完了）**:
   - sloppy-mode `with` 文を AST/parser/compiler/VM に実装: strict/invalid-body early errors、object environment lookup + `Symbol.unscopables`、binding recheck、assignment/delete/typeof、closures、control flow/finally/labels、async/generator suspension、primitive/nullish error、script completion 値をサポート（commit 19479eb, stage32_with.rs 9 tests）。
   - Number/Boolean/Symbol wrapper objects: callable/constructable の区別、prototype methods/receiver 検証、`Symbol.prototype[@@toPrimitive]`（hint を無視して symbol を返す）/description/constructor/tag、hidden `"\0primitive"`/`"\0string"` slots、JSON/structuredClone/GC/proxy/descriptor 対応、`Number.prototype.toLocaleString` を実装（commit 021eaba, stage33_wrappers.rs 9 tests）。
   - 数値文字列 coercion (`"2"*3` 等) を stage30_numeric_strings.rs で検証。暗黙の Symbol wrapper ToString（String()/new String()/template literal/array join/value-to-string helper）は `TypeError` を投げ、明示 `String(Symbol())` は descriptive string を返す（commit 34ab339, stage33_wrappers.rs の Node v22 differential tests）。
   - curated Test262 に wrapper/with/UTF-16 等 4+12+38 ケースを追加し、現在 214 `.js` / 9 `_FIXTURE.js` / 205 collected（gate `passed >= 205`）。
26. **Issue #10 標準ビルトイン・バッファ・FinalizationRegistry（完了）**:
   - Date の local=UTC 動作（`getTimezoneOffset` は有効日付で 0、local `set*`、Annex B `setYear`、`toGMTString`、`toLocaleDateString`/`toLocaleTimeString`）、グローバル Annex B `escape`/`unescape`、String `localeCompare`（locale 無視の UTF-16 コード単位比較）/`normalize`（形式検証 + identity）/`toLocaleLowerCase`/`toLocaleUpperCase`/`isWellFormed`/`toWellFormed`、全11種 TypedArray の `from`/`of`/`lastIndexOf`/`toReversed`/`toSorted`/`with`、`Array.fromAsync`、Object.prototype Annex B `__defineGetter__`/`__defineSetter__`/`__lookupGetter__`/`__lookupSetter__` を実装（commit ddc69da, 4b9b75d, stage35_builtins_issue10.rs 6 tests）。
   - resizable `ArrayBuffer` (`maxByteLength`/`resizable`/`detached`/`resize`/`transfer`/`transferToFixedLength`)、TypedArray/DataView の detached/resizable bounds、`SharedArrayBuffer` (fixed/growable、`grow`/`slice`/views、独立 prototype、structuredClone copy、Atomics/cross-thread なし)、`FinalizationRegistry` (`register`/`unregister`、CanBeHeldWeakly target/token、heldValue != target、GC cleanup microtask)、structuredClone の resizable/shared buffer 対応を実装（commit 27c3065, c2b1df7, stage36_buffer_finalization.rs 7 tests）。
27. **Issue #11 アロー字句捕捉と derived constructor TDZ（完了）**:
   - アロー関数の lexical `this`/`new.target`/`super`/`[[HomeObject]]` 捕捉、nested/escaped/class field/static block/methods/getters/setters/async/generator フレーム対応、derived constructor の共有 `this` セルと pre-allocated placeholder セル、`super()` 前の `this`/`super.prop`/pre-super アロー参照で `ReferenceError`、`super()` 単一初期化、derived return 意味論（object 許可/primitive `TypeError`/未初期化 `undefined` `ReferenceError`）、class field/static block の `new.target` を実装（commit d9dca7d, 5e33854, 050936a, dda1d3d, stage34_arrow_lexical.rs 8 tests、curated arrow/derived cases）。
28. **Issue #12 WeakMap/WeakSet/WeakRef CanBeHeldWeakly と汎用 ephemeron GC（完了）**:
   - `WeakKey` を Object/Array/Function/NativeFn/HostObject/非登録 Symbol に拡張し、`Symbol.for`/primitive は `TypeError`、get/has/delete は非キーを安全に扱う。WeakMap/WeakSet constructor は iterator protocol に従いエラー時に iterator を close する。`mark_ephemerons`/`prune_weak_containers` を全アリーナ対応にし、WeakRef clear・FinalizationRegistry cleanup microtask を統合（commit 97a900f, ec223c1, 917e270, stage34_weak_keys.rs 5 tests、curated weak cases）。
29. **Issue #13 / #14 修正と Symbol protocol フォローアップ（完了）**:
   - Issue #13 計算プロパティアクセス: `eval_get_elem` の primitive/string 経路を `value_to_prop_key` + `get_value_prop_with_getter_key` に統一し、String の `length`/正規インデックス/範囲外/メソッド・getter・lone サロゲート、Number/Boolean/Symbol/BigInt のプロトタイプメソッド・getter、計算 Symbol/well-known キーをドットアクセスと同等に解決（プリミティブ receiver 保持、nullish は `TypeError`、Proxy/object/array/function/host 経路は不変）。commit 95dc235、`stage37_issue13_elem.rs` (3 tests)、curated 3 ケース（`built-ins/String/computed-property-access.js`, `language/expressions/computed-property-primitives.js`, `language/expressions/computed-property-symbol-keys.js`）。commit 8d66925 で追加された curated 5 ケースのうち 3 ケースが #13、残り 2 ケースが #14。
   - Issue #14 try レジスタ解放: `StmtKind::Try` の catch/finally で `exc_reg`/`rethrow_reg` を `alloc_temp` する前後で `next_reg` を保存・復元し、連続 `try`/`catch`/`finally` がレジスタを漏らして 255 上限に達しないよう修正。handler metadata/catch destructuring/closures/loops/finally 意味論を維持。commit 65bc758, e660e10、`stage37_issue14_try_regs.rs` (8 tests)、curated 2 ケース（`language/statements/try-catch-finally-semantics.js`, `language/statements/try-register-release.js`）。
   - Symbol protocol フォローアップ: 全13 well-known symbol に仕様準拠の説明的名前（`Symbol.iterator` 等）を設定し、`description`/`toString`/`String()`/wrapper accessor に反映。`Symbol.prototype[@@toPrimitive]` は ECMA-262/Node v22 同様に hint を無視して symbol を返し（明示 `String(Symbol())` は説明的文字列、暗黙の coercion は `TypeError`）、Node differential tests を追加。commit 97685a9, e1d5060、`stage38_symbol_protocol.rs` (1 test)、curated 1 ケース（`built-ins/Symbol/well-known-descriptions-and-to-primitive.js`）。
30. **Issues #15–#18 修正（完了）**:
   - Issue #15 深いネスト呼び出し/メソッドチェーン: wide spill slots（`GetLocalWide`/`SetLocalWide`）と反復駆動の spill compiler ドライバを導入し、callee/receiver を引数評価前に退避して評価順序・`this`・optional chain・spread・`new`・例外・closures/async/generators/GC を維持。コンパイラ深さ 192、パーサ 128（ネスト呼び出し約126段、メソッドチェーンはテストスレッド300段・CLI 1000段）。commit 0a0eb2b、`stage40_issue15_calls.rs` (8 tests)、curated `language/expressions/deep-nested-calls.js`/`long-method-chains.js`。
   - Issue #16: `class extends Array` は実 Array exotic（subclass prototype/species/`Array.of`/`Array.from`/Array methods/`Reflect.construct`）を構築し、`class extends null` は `prototype.__proto__ = null`、constructor の `Function.prototype` チェーン、`super()` `TypeError` を実装（commits 5e246e8, edfb867、`stage39_issue16_class.rs` 4 tests、curated `language/classes/extends-array-and-null.js`）。計算キー付き object rest は `ToPropertyKey` opcode と `CopyProps` の除外キー配列で宣言/代入/ネスト/symbol/numeric/getter/Proxy 順序を扱う（commit c96ca5d、`stage40_issue16_rest.rs` 3 tests、curated `language/statements/object-rest-computed-keys.js`）。direct eval は `CallEval*` opcode と per-site `EvalSite` で呼び出し元 lexical/parameter/upvalue/`arguments`/`with` を参照し TDZ/const/strict/closure/GC と非 strict var 競合検査を実装、indirect eval は global（commit 5845c35、`stage40_issue16_eval.rs` 11 tests、curated `language/statements/direct-eval-lexical.js`）。残課題は非 strict direct eval の var/関数宣言が eval ローカルに留まる点と eval ソース内の `new.target`/`super`。
   - Issue #17: ForIn/ForOf/Switch の `next_reg` 保存/復元で一時レジスタを解放し、長い二項/論理/カンマ式チェーンの左スパイン lowering と parser の RedeclarationValidator/Validator を反復化。260 連続 loop/switch と 1000 項チェーンを検証（commit 2082729、`stage39_issue17_compiler_regs.rs` 5 tests、curated `language/statements/for-in-of-switch-many.js`/`language/expressions/long-operator-chains.js`）。
   - Issue #18: コンパイラの `ConstantKey` ハッシュ重複排除（float bits/`-0`/NaN 含む）と active-local の名前/スロット索引化で O(N²) を解消。20k 定数+ローカル・320k 参照（約2.45 MB）を debug で約0.5秒でコンパイル（commit d93c5e3、`stage39_issue18_compiler_perf.rs` 3 tests、curated `language/statements/large-function-constants-locals.js`）。ハード上限は定数プール 65,536、IC 65,535、i16 ジャンプ ±32,767。curated 8 ケースを commit 494e84c で追加し、214 `.js` / 9 fixtures / 205 collected（gate `passed >= 205`）。

## 9. Test262 準拠テスト

- **必須ゲート（同梱 curated スイート）**: `crates/js_test262/tests/cases/` の 214 `.js` ファイルから `_FIXTURE.js` 9件を除いた 205 collected ケースを `cargo run -p js_test262 -- crates/js_test262/tests/cases` および `cargo test -p js_test262 --test compliance_suite`（`passed >= 205`、failed/crashed/timed_out 0）で検証する。`.github/workflows/ci.yml` の `cargo-check-and-test` が必須ゲートとして実行する。内訳は `built-ins/` と `language/` 配下（Array/ArrayBuffer/Date/FinalizationRegistry/Function/JSON/Number/Object/Promise/Proxy/RegExp/SharedArrayBuffer/String/Symbol/TypedArray/WeakMap/WeakRef/WeakSet/structuredClone 等、および arrow-function/classes/async-generator/for-await-of/with/modules/strict-mode 等）。
- **公式 `tc39/test262`（情報提供・非ブロッキング）**: `.github/workflows/test262-external.yml`（ワークフロー名 `test262-external`、`workflow_dispatch` と週次 `schedule` のみ）が固定コミット `3bdf15a6e251c469fea90cc613486b84272785a7` を sparse checkout し、100% 通過する小規模ディレクトリ（`test/language/statements/throw`, `test/built-ins/Object/internals`, `test/language/expressions/this`, `test/language/statements/expression`, `test/language/statements/empty`）と `--limit 30` の限定スモーク（`async-generator`, `for-await-of`, `Promise`, `let`, `addition`）のみを外部 `timeout 60s` 付きで実行する。`continue-on-error: true` で通常の `pull_request`/`push` CI はブロックせず、JSON レポートは artifact、結果は `$GITHUB_STEP_SUMMARY` に出力する。フルスイートは実行しない。
- **ローカルプローブ結果（情報提供・固定コミット）**: `with` 追加前の対象サブセットは **2441/2448 (99.71%)**。`with` 追加後は `with` **181/181**、`addition` **48/48**、`let` **145/145**、`Promise/{all,allSettled,any,race}` **各 100%**、`for-await-of` **1234/1234**、`async-generator` **631/631 (100%)**（eval フィルタ 11/11 を含む）。追加プローブでは `arrow-function` **341/348 (97.99%)**（残りは既存の syntax/eval/restricted-property 制約）、`WeakMap` **107/141 (75.89%)**（残りは upsert proposal/metadata/newTarget/array accessor）、`WeakSet` **77/85 (90.59%)**、`WeakRef` **23/29 (79.31%)**、`this` **6/6**。公式スイートは情報提供・非ブロッキングであり、完全準拠を主張しない。
- **プローブ時のランナー/ハーネス制約（参考）**: 公式スイートで 100% 通過するのはごく小規模なディレクトリのみで、`Promise`/`Object` 全体はハングすることがあるため `--limit` と外部 `timeout` が必要。ハーネス側の制約には `propertyHelper.js` の非互換（TypedArray prototype descriptor）、strict/sloppy 二重実行なし、最小限の `$262`、テストごとの wall-clock タイムアウトなし（パニックはクラッシュ扱い）、簡略化された frontmatter がある（Unicode 空白/行終端は修正済み）。これらは公式ワークフローを情報提供・非ブロッキングに保つ理由である。

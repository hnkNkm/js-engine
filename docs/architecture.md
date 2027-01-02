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
    │                          #            WeakMap/WeakSet/Proxy/Reflect/Generator/
    │                          #            ArrayBuffer/TypedArray(全11種)/DataView), Embedder API
    ├── js_ffi/                # 他言語製ブラウザ向け C ABI (`extern "C"`) ラッパー
    ├── js_cli/                # 最初のホスト (REPL, ファイル実行, --module, --dump-bc,
    │                          #              --stress-gc, --gc-stats, --max-fuel)
    └── js_test262/            # Test262互換テストランナー & 同梱準拠テストスイート (114 `.js` / 8 `_FIXTURE.js` 除外で106 collected)
```

補足: 現在のワークスペースは7クレート（`js_common` / `js_syntax` / `js_bytecode` / `js_vm` / `js_ffi` / `js_cli` / `js_test262`）。テストは `crates/js_vm/tests/`（`integration.rs` + `stage1`〜`stage23`）、`crates/js_vm/examples/bench.rs`、`crates/js_vm/tests/stage16_fuzz_smoke.rs`、`crates/js_test262/tests/cli_exit_codes.rs` を参照。関連ドキュメントは [README.md](../README.md), [AGENTS.md](../AGENTS.md), [CHANGELOG.md](../CHANGELOG.md), [SECURITY.md](../SECURITY.md), [CONTRIBUTING.md](../CONTRIBUTING.md), [include/js_engine.h](../include/js_engine.h)。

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

- `ExoticData` により `Error`, `Date`, `Promise`, `Generator`, `RegExp`, `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `Proxy`, `ArrayBuffer`, `TypedArray`, `DataView` の拡張データをホットパスから分離。
- `Shape` のキーは `PropKey::{Atom(AtomId), Symbol(SymbolId)}` をサポート。クラス `#private` フィールド/メソッドはレキサ段階で先頭 `'\0'` 付き内部アトム (`"\0#name"`) として管理し、`Object.keys` / `getOwnPropertyNames` / `Reflect.ownKeys` / `for...in` / `Object.assign` / `CopyProps` / `JSON.stringify` から自動隠蔽。
- `SymbolId` は GC 管理（通常の `Symbol()` は到達不能なら回収、well-known symbol と `Symbol.for` レジストリは永続ルート）。生存オブジェクトの `Shape` の symbol キーはマーク時にトレースされる。`SymbolId` 再利用時に古い遷移エッジが新シンボルへ誤一致しないよう、`ShapeTree` は symbol キーの遷移をキャッシュしない。

### 5.3 4-way Polymorphic Inline Cache (PIC)
各関数の `FeedbackVector` は、`GetProp` / `SetProp` の各命令サイトごとに `ic_slot: u16` を持ち、最大4種類の `Shape` とオフセットをインラインキャッシュします。

- **Read (`GetProp`) / Write (`SetProp`)**: キャッシュヒット時は `slots[offset]` を `O(1)` で直接参照・更新。インクリメンタルGC中は書き込み時に Write Barrier を発火。

### 5.4 文字列の3階層表現
1. **Empty / 6-byte Inline ASCII (SSO)**: ヒープ確保ゼロ。
2. **`AtomString`**: `AtomTable` 内のインターン文字列（識別子・プロパティ名・短いリテラル）。lone UTF-16 サロゲートを含む文字列は `AtomTable` の UTF-16 サイドテーブルに正確なコード単位を保持し、`&str` ビューは lossy になる。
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
- **非同期ジェネレータ / `for await...of`**: `async function*` (宣言/式・オブジェクト/クラスの async generator メソッド) は Promise を返す `next`/`return`/`throw` を持つ async generator オブジェクトを生成する。複数呼び出しは FIFO キュー (`AsyncGeneratorRequest`) で処理され、`Symbol.asyncIterator` は自身を返し、`Object.prototype.toString` は `[object AsyncGenerator]` になる。本体では `await` と `yield` が使え、`yield` はオペランドを Promise 解決して待機し (thenable 含む)、reject 時は yield 位置に throw を注入する。async `yield*` は sync/async iterable を反復する。`for await (... of ...)` は async 関数/generator と module の top-level await で利用でき、`Symbol.asyncIterator` を優先して `Symbol.iterator` にフォールバックし、next 結果オブジェクトと value を await する。`GetAsyncIterator` / `CallIteratorNext` / `RequireObject` オペコードを追加し、`RealmData` は `async_iterator_proto` / `async_generator_proto` を保持する。パーサは sync 文脈の `for await`、`for await...in`、classic `for await (;;)` を拒否する。
- **非同期反復の制限**: sync/async `yield*` は委譲先へ受け取った `next`/`throw`/`return` 引数を転送しない。sync/async `for-of` の abrupt な `break`/`continue`/`throw`/`return` での iterator close (`return()`) は未実装。suspended-yield の async generator への `return(v)` は sync と同様に pending `finally` を実行せず即完了する。`await` をまたぐ open upvalue は既存 async-frame 制約を引き継ぎ、closure が変更した outer local は再開後に同期されない。sync fallback は完全な `AsyncFromSyncIterator` オブジェクト/プロトタイプ (throw/return 転送) を持たず sync iterator を直接使う。async generator の開始は `next()` 内で最初の await/yield まで同期実行され得る (microtask timing の近似)。
- レキシカルに隔離された **ES Modules** (`compile_module` + cell ベース live binding (`NewCell` / `GetCell` / `SetCell` / `InitCell`) + `ImportModule` / `ImportBinding` / `ExportBinding` / `RegisterReExport` / `RegisterStarExport` / `FinalizeModule` + `module_cache` / `module_records` による循環参照対応)。名前付き再エクスポート・`export *` / `export * as`・不変 namespace (`Symbol.toStringTag = "Module"`・非拡張・データプロパティを cell から同期) を実装し、export/import 名は予約語・エスケープ済みキーワード・文字列リテラル (`export { x as default }`・`export { x as "foo-bar" }`・文字列 import/再エクスポート・`export * as "..."`) を受け付ける。top-level `await` は `SuspendedAsyncFrame` と `MicrotaskQueue` で中断・再開する。module 評価 Promise は namespace で解決され、静的 importer は未完了の非同期依存を待機し、動的 `import()` は評価 Promise に連鎖する。循環参照では実行中スタック上の module を待機せず、未初期化 lexical export の読み出しは TDZ `ReferenceError` を返す。
- **正規表現エンジン** (`crates/js_vm/src/regexp.rs`): 通常パターンは AST からの前方ワンパスコンパイル + 入力位置ごとの定数世代重複排除 + 非アンカー検索の開始位置同時シードにより `O(pattern_len * input_len)` 最悪計算量を実現し、ReDoS を回避。後方参照 (`\1`…, `\k<name>`) と後読み (`(?<=...)`/`(?<!...)`) を含むパターンはステップ上限付きバックトラッカで実行し、上限超過時は `RangeError` を返す。
- **RegExp の制限**: `MAX_PIKE_STEPS = 50_000_000`、`MAX_BACKTRACK_STEPS = 500_000` で、いずれも超過時は catch 可能な `RangeError`（"RegExp execution step limit exceeded"）を返す。`\p{...}`/`\P{...}` は限定サブセット（General_Category の `L`/`Lu`/`Ll`/`N`/`Nd`/`Z`、`ASCII`、`White_Space`、`Script=Latin/Greek/Cyrillic`）のみ。`v` は `u` 相当の基本動作と `unicodeSets` プロパティのみで、集合演算 (`--`/`&&`)、ネストクラス、`\q{...}` は `SyntaxError`。`RegExp.prototype[Symbol.match/replace/search/split]` は未実装で、`String.prototype.{match,matchAll,replace,replaceAll,search,split}` が組み込み RegExp を直接処理する。`index`/`indices`/`lastIndex` は UTF-16 コード単位へ変換する。

### 6.3 リソース制限（Fuel / Work Checkpoint / 深さ / ヒープ）
- **Fuel**: `DEFAULT_MAX_FUEL = 10_000_000`。`tick_fuel` が関数呼び出し/コンストラクト/後方ジャンプで `fuel: u64` を消費する。`max_fuel == 0` で fuel は無制限だが、`InterruptHandle` (`AtomicBool`) と `HostHooks::check_interrupt` は引き続きポーリングされる（`tick_fuel` 内の `check_interrupt` は 1024 回ごと、`tick_work` は直接呼び出し）。fuel はフレームスタックが空のトップレベル `execute_chunk`/`execute_module_chunk` と、トップレベルの `drain_microtasks` 1 回につき 1 回リセットされる。
- **Work checkpoint**: `tick_work` は `work_step`/`alloc_work_step` 経由で 1024 反復ごとに呼ばれ、Array/String/TypedArray/Map/Set/Promise/WeakMap/WeakSet/JSON/clone などの組み込みループで中断と fuel を確認する。`alloc_work_step` は同じタイミングで `gc_safepoint` も実行する。RegExp は `StepLimiter` が 4096 ステップごとに `tick_work` をポーリングする。`VmError::Interrupted` は catch 不能。
- **呼び出し深さ**: `DEFAULT_MAX_CALL_STACK_DEPTH = 1024`。通常呼び出しに加え `execute_chunk`、module エントリ、generator/async 再開でも `max_call_stack_depth` を確認し、超過は catch 可能な `RangeError`。
- **パーサ/コンパイラ/JSON/clone 深さ**: パーサ 128（超過は `SyntaxError`）、コンパイラ 70（コンパイルエラー）、`JSON.parse` 128（`SyntaxError`）、`JSON.stringify` 128（`RangeError`）、`structuredClone` 128（`RangeError`）。
- **ヒープ上限と単一割り当て**: `max_heap_objects` は全 Arena の live allocation 数、`max_heap_bytes` は近似値 `approx_heap_bytes` で判定する（`gc_safepoint` と `ensure_heap_bytes` が GC を 1 回試行した後に catch 不能な `OutOfMemory` を返す）。`approx_heap_bytes` は objects×64 / prop_slots×96（+ values の `JsValue` 分）/ accessors×32 / exotics×64 / functions×80 / upvalues×24 / bigints×48+limbs / host_objects×64 / async_frames×256 / native_fns×size / symbols×24、buffers 実長、arrays (`len×8+32`)、strings (`len_utf16×2+24`)、protos×128、shapes×64 を加算する。Map/Set の payload は別途計上しない。単一割り当ては `MAX_SINGLE_ALLOC_BYTES = 512 * 1024 * 1024` で制限し、配列/バッファ/文字列/JSON/clone/typed array/Promise combinator で事前チェックする。BigInt は `MAX_BIGINT_BITS = 1_000_000` と文字列/パース/累乗の追加上限を持つ。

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
- 通常の symbol は値・microtask・オブジェクトのプロパティスロット・生存オブジェクトの `Shape` の symbol キーからマークされ、到達不能なら回収される。well-known symbol と `Symbol.for` レジストリは `scan_roots` で常にマークされる。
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
- **`HostHooks`**: `console_log`, `now_millis`, `load_module`, `resolve_module`, `check_interrupt`, `as_any_mut`, `on_unhandled_rejection(realm, promise, reason, handled)`, `schedule_task(realm, callback) -> Result<u64, VmError>`, `cancel_task(realm, id) -> bool` を注入可能（新規フックはデフォルト実装付き）。`on_unhandled_rejection` は既存の JS 拒否トラッカーと併用して呼ばれる。`Runtime::schedule_task`/`cancel_task` はコールバックを GC トレースし、JS の `setTimeout(callback, delay)`/`clearTimeout(id)` はホストスケジューラへ委譲する（エンジンは delay を解釈せず、内部イベントループ/スレッドを持たない）。
- **`HostObject` / `HostFunction` / `TraceSink`**: 外部オブジェクト連携と GC トレース。`HostObject` は旧 `get_prop`/`set_prop` に加え `get_prop_key`/`set_prop_key` (symbol 対応)、`own_keys`、`HostPropertyDescriptor` を用いた `get_own_property_descriptor`/`define_own_property` (data/accessor・writable/enumerable/configurable)、`delete_own_property`、`has_property`、`is_extensible`/`prevent_extensions`、`prototype`、`is_callable`/`call`、`is_constructor`/`construct`、`trace(&self, &mut dyn TraceSink)` を提供する。`HostFunction` は `FnMut` 状態付きコールバックに `with_trace`/`with_constructor`/`with_constructor_prototype` を組み合わせた呼び出し可能ホストの簡易ラッパー。ホスト列挙は `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`assign`/`JSON.stringify`/`for...in`/スプレッドへ反映され、`\0` 内部アトムは隠蔽される。呼び出し可能ホストは `typeof === "function"`、`Function.prototype` 継承（`prototype()` 未指定時）、`call`/`apply`/`bind`、`new`、`Reflect.construct`、`instanceof` に対応する。制約: `Object.freeze`/`seal` 用ホストフックはなく、ホストオブジェクトは `Proxy` target にできず、`structuredClone` は拒否する。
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
   - `u` はコードポイント単位のマッチ、`\u{...}` とサロゲートペアエスケープ、限定 `\p{...}`/`\P{...}`（General_Category の `L`/`Lu`/`Ll`/`N`/`Nd`/`Z`、`ASCII`、`White_Space`、`Script=Latin/Greek/Cyrillic`）を提供。`v` は `u` 相当の基本動作と `unicodeSets` プロパティを提供し、集合演算 (`--`/`&&`)、ネストクラス、`\q{...}` は未対応として SyntaxError を返す。未対応の Unicode プロパティも SyntaxError とする。
   - `String.prototype.{match,matchAll,replace,replaceAll,search,split}` は名前付きグループ・`indices`・キャプチャ付き `split`・置換パターン (`$1`/`$&`/`$<name>`) を処理する。`RegExp.prototype[Symbol.match/replace/search/split]` は未提供で、String 側メソッドが組み込み RegExp を直接処理する。文字列は UTF-8 内部表現のスカラー値単位で照合し、`index`/`indices`/`lastIndex` は UTF-16 コード単位へ変換する。
   - `stage15_regexp_advanced.rs` と Test262 ケース (`built-ins/RegExp/{lookbehind-backrefs,named-groups-indices,flags-unicode}.js`) で検証。
10. **Promise 解決手順と finally / thenable 対応（完了）**:
   - `resolve_promise` は ES の Promise Resolution Procedure を実装し、同一 promise への自己解決を `TypeError` で拒否、object/function の `then` を Get（getter の throw は reject に変換）、呼び出し可能な `then` は `MicrotaskJob::PromiseThenable` で非同期に 1 回だけ呼び出す。thenable 内の resolve/reject は共有 guard オブジェクトで冪等化し、Throw は reject に伝播する。
   - `Promise.resolve` は同一 Realm の Promise をそのまま返しつつ thenable を解決手順で変換する。`Promise.reject` は解釈せず即時 reject。`new Promise` は `new` 必須（native コンストラクタ呼び出し種別を `Runtime` で追跡し、`extends Promise` の `super` は construct 扱い）、executor の throw は guard 経由で reject。
   - `then`/`catch` は非 callable ハンドラを pass-through し、ハンドラの戻り値・throw を解決手順経由で派生 Promise に反映する。`finally` はコールバックを引数なしで呼び、戻り値の Promise/thenable を待って元の値/理由を透過し、コールバックの throw/戻り Promise の reject は派生 Promise を reject する (`PromiseFinally` / `PromiseFinallyPass`)。
   - `all`/`allSettled`/`any`/`race` は `PromiseResolve` 相当で入力 thenable を吸収し、順序・空 iterable・最初の reject/resolve (`Promise.any` の AggregateError と guard 付き reject) を維持する。
   - `stage15_promise_semantics.rs` と Test262 ケース (`built-ins/Promise/{thenable,finally,combinators-thenables}.js`) で thenable 解決、finally、コンビネータ、rejection tracker、stress GC を検証。
11. **Proxy 不変条件と structuredClone 強化（完了）**:
   - `Proxy` の全13 trap (`get`/`set`/`has`/`deleteProperty`/`ownKeys`/`getOwnPropertyDescriptor`/`defineProperty`/`getPrototypeOf`/`setPrototypeOf`/`isExtensible`/`preventExtensions`/`apply`/`construct`) を実装し、receiver 引数と `null`/`undefined` trap の target フォールバック、非設定可能/非拡張 target に対する仕様の不変条件（`ownKeys` の重複・欠落・余分、`getOwnPropertyDescriptor` の互換性、`apply`/`construct` の呼び出し可能性・コンストラクタ性など）を `TypeError` で強制。`Reflect.*` は Proxy trap を経由し、`revoke` 済み Proxy では全操作が `TypeError`。
   - `Object.keys`/`values`/`entries`/`getOwnPropertyNames`/`getOwnPropertySymbols`/`getOwnPropertyDescriptor(s)`/`defineProperty`/`assign`/`isExtensible`/`preventExtensions`/`getPrototypeOf`/`setPrototypeOf` と `JSON.stringify` が Proxy の `ownKeys`/`getOwnPropertyDescriptor`/`get`/`set`/`defineProperty` 等を尊重。
   - `structuredClone` は `transfer` で ArrayBuffer をコピーせず移動し元バッファと参照ビューを切断（`byteLength`/`length` を0化）、Error の `name`/`message`/`stack`/`cause`/独自列挙プロパティ（および AggregateError の `errors`）を保持、Map/Set/Date/RegExp/TypedArray/DataView/ArrayBuffer/配列/プレーンオブジェクト/循環を複製し、関数/シンボル/WeakMap/WeakSet/WeakRef/Promise/Proxy/HtmlDda を `TypeError` で拒否。
   - `stage18_proxy_clone.rs` と Test262 ケース (`built-ins/Proxy/{traps-and-invariants,enumeration-and-json}.js`, `built-ins/structuredClone/{transfer,types-and-errors}.js`) で検証。同梱 Test262 準拠スイートは現在 114 `.js` 中 106 collected（`_FIXTURE.js` 8件除外）。既知の制約として `for...in` とオブジェクトスプレッド (`CopyProps`) は VM オペコード側のため Proxy trap 非対応。
12. **Embedder / Host API 拡張と Realm 別マイクロタスク（完了）**:
   - `HostObject` に symbol キー、ownKeys、`HostPropertyDescriptor` (data/accessor と writable/enumerable/configurable)、define/delete/has、拡張性、callable/constructable をデフォルト実装付きで追加し、VM のプロパティ読み書き・`typeof`・`instanceof`・`Function.prototype.{call,apply,bind,toString}`・`Object.*` 列挙・`JSON.stringify`・`for...in`・スプレッドへ統合した。HostFunction で状態付きコールバックと GC トレースを提供し、`browser_dom.rs` で独自 descriptor/ownKeys と呼び出し可能ホストを実演。
   - `HostHooks` に `on_unhandled_rejection` とホスト駆動タスクスケジューラ (`schedule_task`/`cancel_task`、`setTimeout`/`clearTimeout`) を追加。`Runtime::scheduled_tasks` はコールバックを GC ルートとしてトレースする。
   - `MicrotaskQueue` を Realm タグ付きにし、`drain_microtasks(realm)`/`has_pending_microtasks_for(realm)` を Realm 単位化。Promise reaction / thenable / async 再開 / `queueMicrotask` の全エンキュー箇所で適切な Realm を記録し、Realm 破棄時は待機ジョブと予約タスクを破棄する。
   - `stage19_host_api.rs` で host プロパティ列挙/descriptor/define/delete/has/extensibility、アクセサ、呼び出し可能/構築可能ホスト、`HostFunction` の GC トレース、Realm 別マイクロタスク分離と破棄、未処理拒否/タスクフック、stress GC を検証。
13. **高度な ES Modules 機能（完了）**:
   - module トップレベル宣言を cell ベース binding (`NewCell` / `GetCell` / `SetCell` / `InitCell`) にし、named / default / namespace import を live binding 化。`export default function/class` の名前付き binding も live。`export *` (default 除外・曖昧名除外・local export 優先)、`export * as ns`、名前付き再エクスポート (`export { a as b } from`) と imported binding の再エクスポートを実装。
   - namespace は null prototype・非拡張・`Symbol.toStringTag = "Module"` で、export ごとの列挙可能・非書込・非設定データプロパティを cell 更新と同期する (直接 `heap.get_property` からも最新値)。未初期化 lexical export の参照は TDZ `ReferenceError`。ローカル export は依存評価前に部分 finalize して TDZ を維持し、import 解決後に star / re-export を追加して完全 finalize する。
   - module entry proto を async 対応にし、top-level `await` を既存の `SuspendedAsyncFrame` / `MicrotaskQueue` で再開。`eval_module` / `compile_module` の公開シグネチャは維持し、`eval_module` は namespace を同期返却 (再開は `drain_microtasks`)。module 評価 Promise は namespace で resolve され、静的 importer は pending な依存 Promise を待機、循環中スタック上の module は待機せず、動的 `import()` は評価 Promise に連鎖する。async module の reject は cache 参照・importer・dynamic import に伝播する。
   - module 早期エラー (module 常時 strict、script での `import`/`export`/top-level `await`、非 async 関数内 `await`、top-level `new.target`、重複 export 名、import binding への代入、未定義 local export) を検証。`stage17_modules_advanced.rs` と Test262 モジュールケース (live bindings / re-exports / namespace / top-level await / dynamic import / negative) で検証。既知の制約: `export *` を含む namespace の own-key 列挙順は定義順 (local export が先) であり規格のソート順ではない。namespace プロパティは非書込データプロパティとして公開され、descriptor の `writable: true` は再現しない。
14. **リソース制限とランタイム硬化（完了）**:
   - builtin ループに 1024 回ごとの work checkpoint (`work_step`/`alloc_work_step`) を追加し、`tick_work` で fuel/中断フラグ/`HostHooks::check_interrupt` を確認。`max_fuel == 0` でも中断ポーリングは継続する。
   - RegExp に `StepLimiter`（4096 ステップごとのポーリング）と `MAX_PIKE_STEPS`/`MAX_BACKTRACK_STEPS` を導入し、超過を `RangeError` 化。`drain_microtasks` の燃料リセットと generator/async 再開の呼び出し深さチェックを追加。
   - パーサ 128 / コンパイラ 70 / JSON 128 / clone 128 のネスト上限、`ensure_heap_bytes` と 512 MiB 単一割り当て上限、法外な配列/文字列/BigInt/Promise 結果長のチェックを追加。`approx_heap_bytes` に BigInt limbs・プロパティスロット値・protos/shapes を反映。
   - `stage20_limits.rs` で検証。ワークスペースのテストは全260件（`#[test]`）、同梱 Test262 は 114 `.js` 中 106 collected（`_FIXTURE.js` 8件除外）、`compliance_suite` は `passed >= 106` を要求する。
15. **グローバル環境統一とブラウザ埋め込み（完了）**:
   - グローバルオブジェクトを単一の真実の源とし、`globalThis` を追加。script トップレベル `let`/`const`/`class` は `global_lexicals` に置き、TDZ・const 代入・再宣言を検査。未宣言識別子の読み出しは `ReferenceError`、`typeof` は `GetGlobalOrUndef` で未宣言名を `"undefined"` にする。
   - `Runtime::new` / `HostObject` / `HostHooks` によるブラウザ埋め込み API（`stage11_browser_embed.rs`）、strict mode（`stage13_strict_mode.rs`）、拡張組み込み（`stage14_builtins.rs`）を検証。
16. **非同期ジェネレータと `for await...of`（完了）**:
   - `async function*` (宣言/式・オブジェクト/クラスの async generator メソッド)、Promise を返す `next`/`return`/`throw`、FIFO 同時リクエストキュー、`Symbol.asyncIterator`/`[object AsyncGenerator]`、`await`/`yield` (yield オペランドの await、reject 時の throw 注入)、async `yield*` を実装。
   - `GetAsyncIterator`/`CallIteratorNext`/`RequireObject` を追加し、`for await...of` を async 関数/generator と module top-level await でサポート。async iterable 優先・sync iterable フォールバック、next 結果と value の await、sync 文脈/`for await...in`/`for await (;;)` のパースエラーを実装。
   - `RealmData.async_iterator_proto`/`async_generator_proto` と GC トレース (リクエストキュー/`current_request`/async frame の `generator_id`/`raw_args`) を追加。`stage21_async_generators.rs` (7 tests) と Test262 の async-generator/for-await-of ケースで検証。
   - 制約: `yield*` の next/throw/return 引数転送なし、sync/async `for-of`/`for await` のループ本体 abrupt 時の IteratorClose なし（分割代入時の IteratorClose は対応）、suspended-yield async generator の `return(v)` は pending `finally` を実行せず即完了、`await` をまたぐ open upvalue の同期なし、完全な `AsyncFromSyncIterator` なし、開始が `next()` 内で同期実行され得る (microtask timing の近似)。
17. **Test262 修正（完了）**:
   - `for await` の分割代入パターン（配列/オブジェクトの宣言・代入・デフォルト・Rest）と分割代入時の IteratorClose、`switch` 内 lexical 宣言の hoisting と単文宣言エラー、`Promise.all`/`allSettled`/`any`/`race` のストリーミング反復とエラー時の iterator close、TypedArray 共有 prototype accessor と constructor chain、Unicode 空白/行終端、async generator 自身の `prototype` オブジェクトと `SetFunctionName` を修正。`stage22_test262_fixes.rs` (8 tests) で検証。
   - 残課題: async generator のパラメータ評価順序/デフォルト TDZ/`length`、for-of/for-await のループ本体 abrupt 時の iterator close、async-from-sync の tick 順序の一部、sloppy arguments/eval バインディング、strict/再宣言のパース検証、Unicode ID 判定の近似（完全な Unicode テーブルなし）、for-let の per-iteration freshness、Promise capability/subclass constructors。
18. **Issue 修正バッチ（完了）**:
   - 先頭/末尾ドット小数リテラル (`.5`/`.5624`/`.01`・指数形式・`1.`/`1.e2`・`1..toString()`) を追加し、`a.5`/`a?.5`/`1.toString()` は `SyntaxError` のまま維持。ASI も保持。`stage23_issues_syntax.rs` と `language/expressions/leading-dot-decimals.js` で検証。
   - 識別子・プロパティ名・ラベル・private 名で `\uXXXX`/`\u{...}` エスケープをサポートし、コードポイント/識別子文字を検証してエスケープされた予約語を識別子位置で拒否する。文字判定は `char::is_alphabetic`/`is_alphanumeric` + 結合文字範囲 + ZWNJ/ZWJ の近似（完全な Unicode テーブルなし）。
   - lone UTF-16 サロゲートエスケープを `AtomTable` の UTF-16 サイドテーブルと heap `Utf16` 文字列で保持し、`length`/`charCodeAt`/`codePointAt`/`charAt`/`slice`/`substring`/`substr`/`at`/`concat`、`String` コンストラクタ/`fromCharCode`/`fromCodePoint`、`+`、ToString、テンプレート/タグ付きテンプレート、`JSON.parse`/`stringify`、計算プロパティキーで正確なコード単位を維持する。`Runtime::format_value`/`read_string_value` とその他の String メソッド (`split`/`replace`/`indexOf`/`includes`/`startsWith`/`endsWith`、trim/case/pad/repeat、文字列イテレータ、`String.raw`) は lossy (U+FFFD 置換) のままで、lone サロゲートを含むモジュール指定子は lossy なアトムビューを使う。
   - `in`/`Reflect.has` を Function/NativeFn (backing object・関数 own プロパティ・`Function.prototype` チェーン) で動作させ、アロー関数は own `prototype` を報告しないようにした。primitive は引き続き `TypeError`。class static setter は `SetProp`/`SetElem`/`Reflect.set`/`Object.defineProperty`/`super` 経由でコンストラクタ関数を `this` に受け取る (Babel private static field ヘルパー対応)。class/object メソッドと async 非ジェネレータ関数は `FunctionProto` に `is_method` メタデータがないため own `prototype` を報告する。
   - module export/import 名で予約語・エスケープ済みキーワード・文字列リテラルをサポートし、live binding・動的 `import()`・namespace アクセスを維持する。`for..in` は分割代入の宣言/代入パターンを per-iteration lexical scope と `var` hoisting 付きでサポートする。`switch` 内 lexical hoisting は `fa5eb2e` で修正済みで、本バッチは回帰テストを追加した。
   - 検証: `stage23_issues_syntax.rs` (7 tests)、`stage23_issues_vm.rs` (6 tests)、curated Test262 に 8 ケース + 1 fixture を追加し、106 collected (114 `.js` / 8 `_FIXTURE.js`) となった。

---

## 9. Test262 準拠テスト

- **必須ゲート（同梱 curated スイート）**: `crates/js_test262/tests/cases/` の 114 `.js` ファイルから `_FIXTURE.js` 8件を除いた 106 collected ケースを `cargo run -p js_test262 -- crates/js_test262/tests/cases` および `cargo test -p js_test262 --test compliance_suite`（`passed >= 106`、failed/crashed/timed_out 0）で検証する。`.github/workflows/ci.yml` の `cargo-check-and-test` が必須ゲートとして実行する。
- **公式 `tc39/test262`（情報提供・非ブロッキング）**: `.github/workflows/test262-external.yml`（ワークフロー名 `test262-external`、`workflow_dispatch` と週次 `schedule` のみ）が固定コミット `3bdf15a6e251c469fea90cc613486b84272785a7` を sparse checkout し、100% 通過する小規模ディレクトリ（`test/language/statements/throw`, `test/built-ins/Object/internals`, `test/language/expressions/this`, `test/language/statements/expression`, `test/language/statements/empty`）と `--limit 30` の限定スモーク（`async-generator`, `for-await-of`, `Promise`, `let`, `addition`）のみを外部 `timeout 60s` 付きで実行する。`continue-on-error: true` で通常の `pull_request`/`push` CI はブロックせず、JSON レポートは artifact、結果は `$GITHUB_STEP_SUMMARY` に出力する。フルスイートは実行しない。
- **プローブ時の知見（参考）**: 公式スイートで 100% 通過するのはごく小規模なディレクトリのみで、`Promise`/`Object` 全体はハングすることがあるため `--limit` と外部 `timeout` が必要。プローブ時点のランナー/ハーネス側の制約には、`propertyHelper.js` の非互換（TypedArray prototype descriptor）、strict/sloppy 二重実行なし、最小限の `$262`、テストごとの wall-clock タイムアウトなし（パニックはクラッシュ扱い）、簡略化された frontmatter、lexer の NBSP ギャップなどがある（Unicode 空白/行終端はその後修正済み）。直近のローカルプローブ（参考値）: `for-await-of` 1221/1234 (98.95%)、`let` 139/145 (95.86%)、`async-generator` 478/631 (75.75%)、`Promise/all` 75/98、`allSettled` 78/104、`any` 71/94、`race` 78/94、`TypedArray` 392/1453。残課題は async generator のパラメータ評価順序/デフォルト TDZ/`length`、for-of/for-await のループ本体 abrupt 時の iterator close、async-from-sync の tick 順序の一部、sloppy arguments/eval バインディング、strict/再宣言のパース検証、Unicode ID 判定の近似、lone サロゲートの lossy な String メソッド、for-let の per-iteration freshness、Promise capability/subclass constructors。これらは情報提供値であり、公式 Test262 全体の準拠や 100% 通過を主張しない。

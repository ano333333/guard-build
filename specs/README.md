# 実装仕様

`ref.md` の項目を実装するための仕様。番号順に1つずつ実装する。後の仕様は前の仕様が実装済みであることを前提に書いている。

| 番号 | ファイル | 内容 |
|---|---|---|
| 01 | [01-diagnostic.md](01-diagnostic.md) | 構造化した `Diagnostic` 型と規則の行位置 |
| 02 | [02-reason.md](02-reason.md) | `reason = "..."` |
| 03 | [03-group-targets.md](03-group-targets.md) | `crate::{a, b::{c, d}}` のグループ指定 |
| 04 | [04-exact-direct.md](04-exact-direct.md) | `exact` の意味の統一と `direct(...)` |
| 05 | [05-kinds.md](05-kinds.md) | `impl` を `inherent` に改名、`union`・`type`・`const`・`static`・`macro` を追加 |
| 06 | [06-outgoing-kinds.md](06-outgoing-kinds.md) | `outgoing(分類)` と `Direction` の作り替え |
| 07 | [07-usages.md](07-usages.md) | 利用の種類 `implement`・`construct` |
| 08 | [08-incoming-item.md](08-incoming-item.md) | `incoming(item = ...)` |
| 09 | [09-expect.md](09-expect.md) | `expect(...)` |
| 10 | [10-acyclic-depth.md](10-acyclic-depth.md) | `acyclic(depth = N)` |
| 11 | [11-deep.md](11-deep.md) | `incoming(deep)`（ref.md の `only_via` に相当） |
| 12 | [12-explain.md](12-explain.md) | `cargo import-guard explain` |
| 13 | [13-docs-naming-timing.md](13-docs-naming-timing.md) | README の使用例、名称の統一、コンパイル時間の実測、移行記述の削除 |
| 14 | [14-diff.md](14-diff.md) | `cargo import-guard diff`（Issue #6。`ref.md` の項目ではない） |

## 前提

- 外部利用者はいない。DSL と公開 API は移行措置なしで変更してよい。旧キーワードの別名、移行用の警告、README の移行節は作らない。
- 仕様に書いていない細部は、既存の挙動と README の記述に合わせて実装者が決める。決めた内容は README か doc コメントに残す。
- 仕様どおりに実装できないことが分かった場合（rust-analyzer の API で情報が取れないなど）は、実装を曲げずに、分かった事実と代案を報告して止まる。

## 範囲外（今回は実装しない）

- `warn(...)` 操作、`default(warn)`
- 利用の種類 `call`・`field_access`・`reexport`
- 属性マクロ `#[import_guard::incoming(...)]`
- `acyclic(layers = {...})` の明示指定
- Edition を Cargo.toml から取得する変更、テストコードを検査に含めるオプション、`cargo test` から検査する関数
- 外部パスの解析精度を診断に表示する機能

## 用語

| 用語 | 意味 |
|---|---|
| 宣言元（owner） | 規則が適用されるモジュール。`for(...)` では選ばれた各モジュール |
| 階層（layer） | 1つの宣言元・1つの方向（分類を含む）の規則の集まり。`policy::Layer` |
| 辺（edge） | 抽出した1つの参照。`extract::Edge` |
| 修飾子の辺 | `Type::member` の `Type` 部分。`Extraction::qualifiers` |
| 部分木の除外 | 宣言元の部分木の内側だけで完結する参照に、その宣言元の規則を適用しないこと |

## 作業の進め方

- 開発環境は `nix develop`。検証は `cargo test --workspace` と `cargo clippy --workspace --all-targets -- -D warnings`。
- 振る舞いの確認は `import-guard-build/tests/<名前>/lib.rs` のフィクスチャとスナップショットで行う。
  新しいフィクスチャを足したら `INSTA_UPDATE=always cargo test -p import-guard-build --test snapshots` で生成し、差分を目で確認する。
  cfg で切り替える変種は `import-guard-build/tests/common/mod.rs` の `VARIANTS` に足す。
- パーサーの受理・拒否は `import-guard-build/src/policy.rs` の単体テストに足す。
- 既存スナップショットが変わる場合は、変化が仕様どおりであることを1件ずつ確認する。意図しない変化は実装の誤り。
- 各仕様の「README」の項に従って `README.md` を更新する。`demo/` が変更した DSL を使っている場合は `demo/` も直す。
- `cargo-import-guard`（`graph`・`check`）が新しい DSL を表示・絞り込みできるところまでを1つの仕様の完了とする。

## 完了条件（各仕様共通）

1. 仕様の「受け入れ条件」をすべてテストで確認している。
2. `cargo test --workspace` と Clippy が通る。
3. README が新しい挙動と一致している。古い記述が残っていない。
4. 仕様から外れた点、仕様になかった判断、見つけた限界を報告している。

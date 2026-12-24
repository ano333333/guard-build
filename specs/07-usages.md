# 07 利用の種類（implement、construct）

## 目的

定義の種類（何を参照しているか）とは別の軸として、利用の種類（どのように利用しているか）で制限できるようにする。
特に「トレイトを使ってよいモジュール」と「トレイトを実装してよいモジュール」を分ける。

```rust
// domain/mod.rs
import_guard::architecture! {
    incoming(implement) { allow_only(crate::adapters); }
    incoming(construct) { allow_only(crate::factory); }
}
```

```rust
fn process(repo: &impl Repository) {}      // どこでも OK
impl Repository for MyRepository {}        // adapters 以外では違反
let u = User { id: 1 };                    // factory 以外では違反
```

## モデル

```rust
pub enum Usage { Implement, Construct }   // キーワード implement、construct
// Scope に Usage(Usage) を足す
```

- `incoming(...)` と `outgoing(...)` の括弧の中に、定義の種類と並べて書ける。`incoming(trait, implement)` は2つの分類に同じ規則を置く。
- 辺に `usage: Option<Usage>` を持たせる。`Reference` にも `usage` を足す。

## implement

- 対象: `impl Trait for Type` の `Trait` のパス。`unsafe impl`、ジェネリックな impl、否定 impl（`impl !Trait for T`）を含む。
- 辺: 利用元は impl を書いたモジュール、item はトレイトの定義パス、種類は `trait`、利用は `implement`。
- 対象外: トレイト境界、`dyn Trait`、`impl Trait` 型、スーパートレイトの指定、トレイトメソッドの呼び出し、`#[derive(...)]`、マクロが生成した impl、型固有の `impl Type {}`。
- 実装される型（`for Type` の側）は対象にしない。

## construct

式の位置で、構造体・共用体・列挙型のバリアントの値を直接作る参照。

| 形 | 例 | 辺の item | 種類 |
|---|---|---|---|
| レコード式 | `User { id: 1 }`、`User { ..base }` | 構造体または共用体 | `struct`・`union` |
| レコード形式のバリアント | `Status::Failed { code }` | `Enum::Variant` | `enum` |
| タプル構造体・ユニット構造体のパス式 | `Id(1)`、`Marker`、`map(Id)` | 構造体 | `struct` |
| タプル・ユニット形式のバリアントのパス式 | `Status::Ready`、`Some` 相当の自クレートのバリアント | `Enum::Variant` | `enum` |

- パス式は、呼び出されていなくても（関数として渡すだけでも）生成とみなす。
- `Self { .. }`、`Self(..)` は、impl の対象型の定義元が impl を書いたモジュールと異なる場合に、対象型への `construct` の辺として記録する。
  現在 `Self` のパスは辺にしていないので、この場合だけ新しく辺ができる。
- 対象外: パターン（`let User { id } = u;`、`match` の腕）、型の位置、ファクトリ関数経由の生成（`User::new()`）、マクロ引数の中の式（`vec![User { .. }]`）、型エイリアス経由のレコード式。

## 判定

06 の判定フローに次を足す。

| 検査 | 階層をたどる起点 | 条件 |
|---|---|---|
| `outgoing(U)` | 利用元 | 辺の利用が U |
| `incoming(U)` | 定義元 | 辺の利用が U |

- 利用の種類が付いた辺は、定義の種類の検査も今までどおり受ける。`impl Repository for X` は `incoming(trait)` と `incoming(implement)` の両方で許可が必要。
- 分類ごとに独立して判定する点、継承・具体性・既定の扱いは種類と同じ。外部パスの扱いも 06 と同じ（外部のトレイトの実装や外部の型の生成は判定しない）。
- 修飾子の辺には利用の種類を付けない。

## 他への影響

- `effective.rs`: 仮想的な参照には利用の種類がないので、`implement`・`construct` の判定は総合の `status` に含めない。
  `EffectivePair` に `usages: Vec<(Side, Usage, Facet)>` を足し、対象モジュールに該当する定義（`implement` ならトレイト、`construct` なら構造体・共用体・列挙型）がある組についてだけ判定を入れる。
- `cargo-import-guard`: `--kind` が `implement`・`construct` も受け付ける。`dependencies` ビューはその利用の辺だけに絞る。ヘルプの文言を「分類」に直す。JSON の参照に `usage` を足す。

## README

「incoming で定義の種類ごとに…」の節を「定義の種類」と「利用の種類」の2つの表に分ける。
「`incoming(impl)` だけでは構造体リテラルによる生成やフィールドの読み取りは制限しません」の文を、`construct` への案内に直す（フィールドの読み取りは引き続き制限できない）。

## 受け入れ条件

- 冒頭の例で、`adapters` 以外の `impl Repository for X` が違反、境界 `T: Repository` と `repo.get()` は違反しない。
- `incoming(trait) { allow_only(crate::service); }` と `incoming(implement) { allow_only(crate::adapters); }` を併記すると、`adapters` の impl は `incoming(trait)` で違反になる（両方で許可が必要なことの確認）。
- `construct`: レコード式、`..base`、タプル構造体の呼び出し、ユニット構造体、関数として渡す形、各形式のバリアントが違反。パターン、型注釈、`User::new()` は違反しない。
- 別モジュールに書いた `impl crate::domain::User { fn make() -> Self { Self { id: 0 } } }` の `Self { .. }` が `construct` の違反になる。
- `outgoing(construct) { deny(crate::domain); }` が利用側から同じ参照を違反にする。
- `incoming(construct) { allow(crate::factory); }` で、`factory` に生成がなければ `unused_allow` が出る。

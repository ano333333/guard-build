[English](../kinds.md)

# 分類（定義の種類と利用の種類）

`incoming(...)` の括弧には、定義の種類（何を参照しているか）と利用の種類（どのように利用しているか）を書けます。
この2つは別の軸で、どちらも「分類」と呼びます。
`outgoing(...)` の括弧にも同じ分類を書けます（[outgoing の分類](#outgoing-の分類)）。
括弧には `deep` も書けます。`deep` は [`incoming(deep)`](incoming-deep.md) で説明します。

## 定義の種類

例えば `domain` の型は UI でも使えるようにし、型固有の操作はサービス層だけに、トレイトの利用はサービス層とアダプターに限定できます。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(inherent) { allow_only(crate::service); }
    incoming(trait) { allow_only(crate::service, crate::adapter); }
    incoming(fn) { deny(crate::ui); }
    incoming(struct, enum, union) { deny(crate::infra); }
    incoming(const, static) { deny(crate::ui); }
    incoming(type) { deny(crate::infra); }
    incoming(macro) { allow_only(crate::service); }
}
```

| 分類 | 検査対象 | 上の例での判定 |
|---|---|---|
| `trait` | トレイトの参照、境界、実装宣言、トレイト由来の関連項目 | adapter は `impl Repository for Db` を書ける |
| `inherent` | 型固有の関連関数、メソッド、関連定数 | UI は `User` を受け取れるが `User::new()`、`user.save()`、`User::LIMIT` は禁止 |
| `fn` | 自由関数（関連関数・メソッドを除く） | UI は `domain::load()` を呼べない |
| `struct` | 構造体の定義への参照 | infra は `domain::User` を import できない |
| `enum` | 列挙型とバリアントへの参照 | infra は `Status::Ready` を参照できない |
| `union` | 共用体の定義への参照 | infra は `domain::Bits` を参照できない |
| `type` | 型エイリアス（`type Id = User;`）への参照 | infra は `domain::Id` を参照できない |
| `const` | 定数（関連定数を除く）への参照 | UI は `domain::MAX` を参照できない |
| `static` | 静的変数への参照 | UI は `domain::COUNTER` を参照できない |
| `macro` | 自クレートの `macro_rules!` と `macro` の呼び出しと import | UI は `domain::build!()` を呼べない |

分類は参照先の定義で決まります。

- トレイトの関連定数と関連型は `trait`、型固有の関連定数は `inherent` です。どちらも `const` や `type` には入りません。
- 型エイリアスへの参照は `type` で、エイリアスの先の型は追いません。`type Id = User;` の `Id` への参照は `struct` ではありません。
  `Id::new()` は、エイリアス `Id` への参照（`type`）と `User::new` への参照（`inherent`）として検査します。
- マクロは、`#[macro_export]` を付けても、記述したモジュールの定義です。`defs` に書いた `m` は `crate::defs::m` で、
  `crate::m!()` と呼んでも `defs` の `incoming(macro)` で検査します。`defs::m!()`、`use` で取り込んだ `m!()`、
  `#[macro_use]` による `m!()` のどれも対象です。derive マクロ、属性マクロ、外部クレートのマクロは対象外です。
- マクロが関数や型と同じ名前を持つ場合、`name!(...)` はマクロへの参照、`name(...)` は関数への参照です。
  両方を取り込む `use` は、それぞれへの参照として検査します。
- `Alias::Variant` のように型エイリアス経由で列挙型のバリアントを書いた場合も、エイリアスへの参照（`type`）とバリアントへの参照（`enum`）として検査します。
- モジュールには分類がありません。`impl` という分類もありません（宣言エラー）。型固有の関連項目は `inherent`、トレイトの実装は利用の種類の `implement` です。

`incoming(struct, enum)` のように複数指定すると、いずれかの分類に一致する参照に適用されます。
分類なしの `incoming` と分類ごとの規則は独立して判定し、両方で許可が必要です。
例えば `incoming` で禁止した利用元を `incoming(fn)` の `allow` だけで許可することはできません。
親からの継承とパスの具体性は、分類ごとに判定します。

型固有の操作は型の定義元、トレイト由来の操作はトレイトの定義元で検査します。
例えば `user.save()` がトレイトのメソッドなら `incoming(trait)` の対象です。
`User::new()` のように型名も明記した場合は、型への参照と関連関数への参照をそれぞれ検査します。
`incoming(inherent)` は構造体リテラルによる生成を制限しません。生成を制限するには、次の[利用の種類](kinds.md#利用の種類)の `construct` を使います。
フィールドの読み取りは、どの分類でも制限できません。

## 利用の種類

利用の種類は、参照がその定義をどのように使っているかで決まります。
例えば「トレイトを使ってよいモジュール」と「トレイトを実装してよいモジュール」を分けられます。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(implement) { allow_only(crate::adapters); }
    incoming(construct) { allow_only(crate::factory); }
}
```

```rust
fn process(repo: &impl Repository) {}      // どこでも書ける
impl Repository for MyRepository {}        // adapters 以外では違反
let u = User { id: 1 };                    // factory 以外では違反
```

| 分類 | 検査対象 | 対象外 |
|---|---|---|
| `implement` | `impl Trait for Type` の `Trait`。`unsafe impl`、ジェネリックな impl、否定 impl（`impl !Trait for T`）を含みます | トレイト境界、`dyn Trait`、`impl Trait` 型、スーパートレイトの指定、トレイトメソッドの呼び出し、`#[derive(...)]`、マクロが生成した impl、型固有の `impl Type {}`。実装される型（`for Type` の側）も対象外です |
| `construct` | 式の位置で構造体・共用体・列挙型のバリアントの値を直接作る参照（下の表） | パターン（`let User { id } = u;`、`match` の腕、分配代入 `User { id } = u;` の左辺）、型の位置、ファクトリ関数経由の生成（`User::new()`）、マクロ引数の中の式（`vec![User { .. }]`）、型エイリアス経由のレコード式 |

`construct` の対象は次の形です。パス式は、呼び出していなくても（関数として渡すだけでも）生成とみなします。

| 形 | 例 | 規則が照合する定義 | 定義の種類 |
|---|---|---|---|
| レコード式 | `User { id: 1 }`、`User { ..base }`、`Bits { a: 1 }` | 構造体または共用体 | `struct`・`union` |
| レコード形式のバリアント | `Status::Failed { code }` | `Status::Failed` | `enum` |
| タプル構造体・ユニット構造体のパス式 | `Id(1)`、`Marker`、`map(Id)` | 構造体 | `struct` |
| タプル・ユニット形式のバリアントのパス式 | `Status::Ready`、`Status::Code(1)`、`map(Status::Code)` | `Status::Ready` など | `enum` |

- 利用の種類が付いた参照は、定義の種類の検査も受けます。`impl Repository for X` は
  `incoming(trait)` と `incoming(implement)` の両方で許可が必要です。例えば `incoming(trait) { allow_only(crate::service); }` と
  `incoming(implement) { allow_only(crate::adapters); }` を併記すると、`adapters` の impl は `incoming(trait)` で違反になります。
- `incoming(trait, implement)` のように定義の種類と並べて書けます。それぞれの分類に同じ規則を置いたのと同じです。
- 分類ごとに独立して判定する点と、継承・具体性・既定の扱いは、定義の種類と同じです。
- `Self { .. }` と `Self(..)`（関数として渡す `Self`、ユニット構造体の `Self` を含む）は、impl の対象型を定義したモジュールと
  impl を書いたモジュールが異なる場合に、対象型への `construct` の参照として検査します。
  例えば別モジュールに書いた `impl crate::domain::User { fn make() -> Self { Self { id: 0 } } }` の `Self { .. }` は違反になります。
  それ以外の `Self`（戻り値の型、パターン、`Self::new()` の修飾子）は参照として数えません。`Self::Ready` はバリアントへの参照です。
- `Alias::Failed { code }` のように型エイリアス経由でバリアントを書いた場合は、バリアントの生成として検査します。
  エイリアス自体をレコード式に使う `Alias { id: 1 }` はエイリアスへの参照（`type`）だけで、`construct` の対象外です。
- 修飾子（`User::new()` の `User`）とマクロ・属性内のトークンから読み取ったパスには、利用の種類が付きません。
- 外部クレートは読み込まないため、外部パスには利用の種類もありません。外部のトレイトの実装や外部の型の生成は判定しません。

## outgoing の分類

`outgoing(種類)` は `incoming(種類)` の対になる書き方で、利用元の側から、参照先の定義の種類ごとに制限します。
例えば UI から `domain` の型やトレイトは参照してよいが、ロジックの実行は禁止できます。

```rust
// src/ui/mod.rs
import_guard::architecture! {
    outgoing(inherent, fn) {
        deny(crate::domain, reason = "ドメインロジックは UseCase 経由で実行する");
    }
}
```

| `ui` の中の参照 | 種類 | 判定 |
|---|---|---|
| `fn show(user: &domain::User)`、`T: domain::Repository` | `struct`、`trait` | 許可（規則の対象外） |
| `User::new()`、`user.save()` | `inherent` | 禁止 |
| `domain::load()` | `fn` | 禁止 |

- 種類は `incoming(種類)` と同じ10種類で、分類の決まり方も同じです。空の `outgoing()` と種類の重複は宣言エラーです。
- 規則は、利用元が宣言元の部分木にあり、指定した種類の定義を指す参照に適用します。
  対象の書き方と照合は分類なしの `outgoing` と同じで、定義のパスと定義元のモジュールで照合します。`exact(...)` と `direct(...)` も書けます。
- 書ける操作は `allow`、`expect`、`allow_only`、`deny`、`forbid`、`default` です。
  経路には種類がないので、`deny_transitive` は分類なしの `outgoing` だけに書けます。
- `outgoing(inherent, fn)` のように複数指定すると、それぞれの分類に同じ規則を置いたのと同じです。
- 分類なしの `outgoing` と各 `outgoing(種類)` は独立して判定し、すべてで許可が必要です。
  例えば `outgoing { allow(crate::domain); }` があっても、`outgoing(fn) { deny(crate::domain); }` は `domain::load()` を禁止し、
  診断には `outgoing(fn) deny(crate::domain)` と表示します。
- 親からの継承とパスの具体性は、分類ごとに判定します。親の `outgoing(fn) { deny(crate::domain); }` は、
  子の `outgoing(fn) { allow(crate::domain::load); }` で解除できますが、子の分類なしの `outgoing` の `allow` では解除できません。
- `User::new()` の `User` のような型名の部分（修飾子）も、その種類の `outgoing(種類)` で検査します。
  関連項目を解決できない場合（外部クレートのトレイトのメソッドを呼ぶ `User::default()` など）も、型が解決できれば修飾子として検査します。
  例えば `outgoing(struct) { deny(crate::domain); }` は `User::new()` の `User` を禁止します。
  分類なしの `outgoing` は修飾子を検査しません。

`outgoing(...)` の括弧にも、[利用の種類](kinds.md#利用の種類)の `implement` と `construct` を書けます。定義の種類と並べて書くこともできます。
例えば `outgoing(construct) { deny(crate::domain); }` は、宣言元の部分木から `domain` の値を直接作る参照を禁止します。
修飾子には利用の種類がないので検査しません。それ以外（対象の照合、書ける操作、継承と具体性）は `outgoing(種類)` と同じです。

外部クレートは読み込まないため、外部パスには定義の種類も利用の種類もありません。`outgoing(種類)` と `outgoing(利用の種類)` は自クレート内の定義だけを判定します。

- `default(deny)`、`default(allow)`、空の `allow_only()` は自クレート内のパスだけを対象にします。
- `default(external, ...)` は宣言エラーです。
- 外部パスを対象にした `allow`・`deny`・`forbid` と、外部パスだけを対象にした `allow_only(::std)` は何にも一致せず、
  [`ineffective_rule`](lints.md) の警告になります。

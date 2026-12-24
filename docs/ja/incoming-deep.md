[English](../incoming-deep.md)

# incoming(deep)

`incoming(deep)` は、宣言元の子孫のモジュールを名指しして書かれた参照だけを制限します。
宣言元自身を経由した参照（再公開された名前）は対象外なので、「外からは窓口の名前で参照する」という方針を利用元ごとに指定できます。

```rust
mod domain {
    import_guard::architecture! {
        incoming(deep) {
            allow_only(crate::service, reason = "domain の型は crate::domain から import する");
        }
    }
    pub mod internal { pub struct User; }
    pub use internal::User;
}
```

```rust
// crate::ui
use crate::domain::User;            // OK（deep ではない）
use crate::domain::internal::User;  // 違反
// crate::service
use crate::domain::internal::User;  // OK（allow_only の対象）
```

```mermaid
flowchart LR
    U["ui"] -->|許可| D["domain（宣言元）"]
    D --> I["domain::internal"]
    S["service"] -->|許可| I
    U -.->|禁止| I
```

違反は `crate::ui -> crate::domain::internal::User violates incoming(deep) allow_only(crate::service) at ...` と報告し、`reason` があれば続けて示します。
利用元に書く `outgoing { deny(crate::domain::internal); }` は定義元で照合するので、上の2つの `use` を区別できません。

## 宣言の例

| 宣言（`domain/mod.rs`） | 意味 |
|---|---|
| `incoming(deep) { default(deny); }` | 外からは必ず `crate::domain::名前` で参照する |
| `incoming(deep) { allow_only(crate::service); }` | `service` だけは子孫のモジュールを直接参照してよい |
| `incoming(deep) { deny(crate::ui); }` | `ui` だけ窓口を強制する |

## deep な参照

参照ごとに、書かれたパスが名指ししたモジュールを記録します。パスの接頭辞（パス全体を含む）のうち、モジュールに解決されるもの全てです。
名指ししたモジュールの中に宣言元の真の子孫が1つでもあれば、その参照は宣言元に対して deep です。

| 書き方 | 名指ししたモジュール |
|---|---|
| `crate::domain::internal::User::new()` | `crate`、`crate::domain`、`crate::domain::internal` |
| `use crate::domain::internal;` | 同上 |
| `use crate::domain::internal::*;`、`use crate::domain::internal::{*};` | 同上（glob の前のパスを全体として扱います） |
| `use crate::domain::{internal::User, Other};` の `internal::User` | 同上（入れ子の `use` は外側のパスを連結します） |
| `use crate::domain::internal as i;` の後の `i::User` | `crate::domain::internal`（別名、`self`、`super` は解決先のモジュールで記録します） |
| `use crate::domain::User;` | `crate`、`crate::domain`（deep ではない） |
| `use` で取り込んだ名前（`User`、`User::new()`） | なし（その `use` 自体を検査済みです） |

## 規則

- `incoming(deep) { ... }` だけを書けます。`outgoing(deep)` は宣言エラーです（どのモジュールに対して deep かが決まらないため）。
- ブロックの中には `incoming` と同じ操作（`allow`、`expect`、`allow_only`、`deny`、`forbid`、`default`）を書けます。操作の対象は利用元のモジュールです。
- `incoming(deep, construct)` のように定義の種類・利用の種類と並べて書けます。それぞれの分類に同じ規則を置いたのと同じです。`item = ...` とは併記できません。
- 判定は他の `incoming(分類)` と同じく、定義元のモジュールから祖先へ階層をたどります。違いは、参照が deep でない階層を飛ばすことだけです。
  継承・具体性・既定・`forbid` の扱いは変わりません。
- 対象になるのは、定義元が宣言元の部分木にある参照です。`domain::internal` が他のモジュールの定義を再公開していて、
  それを `crate::domain::internal::X` と書いた場合は、定義元が `domain` の外なので `domain` の `incoming(deep)` では検査しません。
- 宣言元の部分木の内側からの参照には適用しません。`domain` 自身の `pub use internal::User;` は違反になりません。
- 分類なしの `incoming`、`incoming(種類)`、`incoming(item = ...)` とは独立した検査です。
  `incoming { allow(crate::ui); }` を併記しても、`incoming(deep)` の違反は解除されません。
- 入れ子にもできます。`domain` と `domain::internal` の両方が `incoming(deep)` を持つ場合、`crate::domain::internal::sub::X` は両方に対して deep で、
  子（`internal`）の階層が先に判定します。`crate::domain::internal::X` は `internal` に対しては deep ではないので、`domain` の階層だけが判定します。
- `expect` も使えます。`incoming(deep) { expect(crate::ui); default(deny); }` は、`ui` に deep な参照があれば充足し、なければ `unfulfilled_expect` です。
- 子モジュールのないモジュールでは deep な参照があり得ないので、`incoming(deep)` の規則は [`ineffective_rule`](lints.md) の警告になります。
  `incoming(deep, construct)` のように他の分類と併記した規則は、`incoming(deep)` の分だけを警告します。

## 対象にならない参照

次の参照は書かれたパスを持たないか、パスを解決できないため、`incoming(deep)` の対象になりません。

- メソッド呼び出し（`user.save()`）。書かれたパスがありません。
- マクロの引数と属性の中のパス（`vec![crate::domain::internal::User::new()]`、`#[derive(...)]`、serde の文字列）。
  トークンから読み取った参照なので、名指ししたモジュールを記録しません。
- 未解決のパスと外部パス。
- 修飾子（`crate::domain::internal::User::new()` の `User`）。同じパスの本体の参照（`User::new`）を検査するので、重複して報告しません。
  ただし本体の定義元が宣言元の部分木の外にある場合は、本体の参照が宣言元の階層を通らないので、代わりに修飾子を検査します。
  他のモジュールのトレイトのメソッド（`crate::domain::internal::User::make()` の `make` が `crate::traits::Make` のメソッド）、
  外部クレートのトレイトのメソッドなど解決できない関連項目（`crate::domain::internal::User::default()`）、
  型エイリアス経由で書いた他のモジュールの列挙型のバリアント（`crate::domain::internal::Alias::Variant`）が該当します。
  違反は `crate::ui -> crate::domain::internal::User violates incoming(deep) ...` と、型への参照として報告します。
  修飾子が名指ししたモジュールは、型までのパス（`crate::domain::internal::User`）から求めます。

## Rust の可視性との使い分け

全ての利用元に同じ経路を強制するだけなら、Rust の可視性で足ります（`mod internal` を非公開にして `pub use` する）。
`incoming(deep)` が役立つのは、上の例のように利用元によって通ってよい経路が違う場合です。`pub(in path)` は祖先のモジュールしか指定できません。

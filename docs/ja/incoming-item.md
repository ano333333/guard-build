[English](../incoming-item.md)

# incoming(item = ...)

`incoming(item = 対象)` は、特定の定義を利用できるモジュールを、定義する側で指定します。
`item = ` に書く対象を「範囲」と呼びます。範囲に一致する定義への参照だけに、ブロック内の規則を適用します。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(item = self::User::new) {
        allow_only(crate::factory, reason = "User の生成は factory に集約する");
    }
    incoming(item = self::User::delete) {
        allow_only(crate::usecases::delete_user);
    }
}
```

```rust
let u = User::new();     // factory 以外では違反
u.delete();              // usecases::delete_user 以外では違反（メソッド呼び出しも対象）
fn show(u: &User) {}     // どこでも書ける（User 型は範囲の外）
u.name();                // どこでも書ける（他のメソッドは範囲の外）
```

違反は `crate::ui -> crate::domain::User::new violates incoming(item = crate::domain::User::new) allow_only(crate::factory) at ...` と報告します。

## 範囲の書き方

範囲の書き方は `outgoing` の規則の対象と同じです。`exact(...)`、`direct(...)`、`*`、`**`、`{...}` のグループを使えます。

| 範囲 | 一致する定義 |
|---|---|
| `item = self::User` | `User` とその関連項目（`User::new` など） |
| `item = exact(self::User)` | `User` 型そのもの。関連項目は含みません |
| `item = self::User::{new, delete}` | `User::new` と `User::delete` |
| `item = self::internal` | 子モジュール `internal` とその配下の全ての定義 |
| `item = direct(self)` | 宣言元が直接定義する項目。子モジュールの定義は含みません |

## 規則

- ブロックの中には `incoming` と同じ操作（`allow`、`expect`、`allow_only`、`deny`、`forbid`、`default`）を書けます。操作の対象は利用元のモジュールです。
- 範囲は宣言元の部分木の内側の定義だけを指せます。`self`・`super`・`for` を解決した後のパスのうち、
  最初の `*`・`**` より前の部分が宣言元かその配下でない対象（`item = crate::other::X`、`domain` で書いた `item = crate::*::User`）と、
  外部パス（`item = ::std::fs`）は宣言エラーです。規則のない空のブロックでも検査します。
- `item = ` は1つの `incoming(...)` に1つだけ書けます。定義の種類や利用の種類とは併記できません（`incoming(item = self::A, fn)` は宣言エラー）。
  複数の定義を1つの範囲にまとめるにはグループを使います。
- `outgoing(item = ...)` は宣言エラーです。`outgoing` は規則の対象そのものが定義を指すので、`outgoing { deny(exact(crate::domain::User::new)); }` と書きます。
- 範囲ごとに独立した検査です。分類なしの `incoming`、`incoming(種類)`、他の範囲の `incoming(item = ...)` とは別々に判定し、全てで許可が必要です。
  例えば `incoming { allow(crate::ui); }` があっても、`incoming(item = self::User::new) { allow_only(crate::factory); }` は `ui` の `User::new()` を違反にします。
- 1つの定義に複数の範囲が一致する場合（`item = self::User` と `item = self::User::new`）は、それぞれの範囲で判定します。
- 修飾子（`User::new()` の `User`）も、範囲に一致すれば検査します。`item = exact(self::User)` は `User::new()` の `User` に一致します。
- 継承と具体性、既定の扱いは他の方向と同じで、範囲が同じブロック同士を子から親へたどります。
  範囲が同じとは、`self`・`super`・`for` を解決してグループを展開し、並べ替えて重複を除いた対象の列が等しいことです。
  書き方が違っても解決後が同じなら同じ範囲です（`domain` の `item = self::user::User::new` と `domain::user` の `item = self::User::new`）。
  対象の列が違えば、一致する定義が同じでも別の範囲です（`item = self::User` と `item = self::User::**`）。
  同じモジュールに同じ範囲のブロックを複数書くと、1つの階層にまとめます。
- 診断と `graph` は、範囲を解決後のパスで表示します。グループは展開して並べ替え、`incoming(item = crate::domain::User::delete, crate::domain::User::new)` のように示します。
- `for(*) { incoming(item = self::Id) { deny(crate::ui); } }` は、選ばれた各モジュールの `Id` に適用します。
- 生識別子（`r#type`）は `r#` を除いた名前として扱います。`mod r#type` の定義は `item = crate::r#type::User` と書け、`crate::type::User` と表示します。
  規則の対象と `for(...)` のセレクタでも同じです。
- 範囲の対象が現在の構成のモジュールにも定義にも一致しなければ、`unknown_target` を警告します（`item = self::User::neww`、`Id` のないモジュールに適用した上の `for`）。

## 部分木の内側からの参照

宣言元の部分木の内側からの参照には、他の規則と同じく適用しません。
`domain` で宣言した範囲は、`domain::service` のような `domain` の中のモジュールからの利用を制限しません。
同じ `domain` の中の兄弟モジュールからの利用も制限するには、その定義があるモジュール（例 `domain/user.rs`）で宣言します。
同一モジュール内の参照は、どこで宣言しても検査しません。

## 限界

解析には見落としがあり得ます（[解析範囲と限界](analysis.md)）。マクロの展開結果や型推論に失敗したメソッド呼び出しなどは参照として読み取れません。
認可などの安全性に関わる制限は、この規則だけに頼らず、型と Rust の可視性でも確保してください。

[English](../incoming.md)

# incoming

`incoming { ... }` は、宣言元とその子孫が定義するものへの参照を、利用元のモジュールで制限します。

```rust
// src/requests.rs
import_guard::architecture! {
    incoming { deny(crate::clients); }
}
```

`deny(crate::clients)` は、`clients` とその子孫からの参照を禁止します。
再公開された名前で参照しても、定義元が `requests` ならこの規則が適用されます。

```mermaid
flowchart LR
    C["clients"] -.->|禁止| R["requests（宣言元）"]
    A["app"] -->|許可| R
```

矢印は利用元から定義元に向かいます。実線は許可、破線は禁止です。

通常の `use`、`pub use`、`pub(crate) use` には同じ規則が適用されます。
例えば `clients` は `requests` の型を利用することも再公開することもできません。
Rust の可視性による制限も引き続き適用されます。

## 書ける操作

- [`allow`](allow.md)、[`deny`](deny.md)、[`allow_only`](allow-only.md)、[`forbid`](forbid.md)、[`expect`](expect.md)、[`default`](default.md) を書けます。[`deny_transitive`](deny-transitive.md) は書けません。
- 対象は利用元のモジュールです。`exact(...)`、`*`、`**`、グループを使えます（[規則の対象](targets.md)）。
- `incoming` の対象は利用元のモジュールなので、`direct(...)` は宣言エラーです。
- 利用元は常に自クレートのモジュールなので、`default(external, ...)` は宣言エラーです。外部パスを対象にした規則は何にも一致せず、[`ineffective_rule`](lints.md) の警告になります。

## 判定

- 規則は、定義元が宣言元の部分木にある参照に適用します。子孫のモジュールの定義にも継承し、子の宣言で例外を作れます（[参照の判定](judgment.md)）。
- 利用元が宣言元の部分木の内側にある参照には適用しません（[部分木の除外](judgment.md#部分木の除外)）。
- 分類なしの `incoming` は、`User::new()` の `User` のような修飾子を検査しません。
- 違反は `参照位置: 利用元 -> 参照先 violates incoming 規則 at 規則位置` と報告します（[診断の形式](diagnostics.md)）。

## 括弧付きの incoming

括弧を付けると、一部の参照だけを制限できます。

| 書き方 | 制限する参照 | 記事 |
|---|---|---|
| `incoming(trait) { ... }` など | 定義の種類が一致する参照 | [分類](kinds.md#定義の種類) |
| `incoming(implement) { ... }`、`incoming(construct) { ... }` | 利用の種類が一致する参照 | [分類](kinds.md#利用の種類) |
| `incoming(item = 対象) { ... }` | 範囲に一致する定義への参照 | [`incoming(item = ...)`](incoming-item.md) |
| `incoming(deep) { ... }` | 宣言元の子孫のモジュールを名指しした参照 | [`incoming(deep)`](incoming-deep.md) |

分類なしの `incoming` と括弧付きの各ブロックは独立して判定し、全てで許可が必要です。

## 関連

- 利用する側から参照先を制限するには [`outgoing`](outgoing.md) を使います。

[English](../outgoing.md)

# outgoing

`outgoing { ... }` は、宣言元とその子孫が書く参照を、参照先のパスで制限します。

```rust
// src/requests.rs
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
}
```

`allow_only(crate::vos, crate::usecases)` は、指定した2つのモジュールとその子孫への参照を許可します。
この規則は外部パスを制限しません。

```mermaid
flowchart LR
    R["requests（宣言元）"] -->|許可| V["vos"]
    R -->|許可| U["usecases"]
    R -.->|禁止| S["stores"]
    R -->|許可・規則の対象外| F["std::fs"]
```

矢印は利用元から定義元に向かいます。実線は許可、破線は禁止です。

## 書ける操作

- [`allow`](allow.md)、[`deny`](deny.md)、[`allow_only`](allow-only.md)、[`forbid`](forbid.md)、[`expect`](expect.md)、[`default`](default.md)、[`deny_transitive`](deny-transitive.md) を書けます。
- 対象は参照先のパスです。自クレート内のパスと外部パスの両方を書けます。`exact(...)`、`direct(...)`、`*`、`**`、グループも使えます（[規則の対象](targets.md)）。

## 判定

- 規則は、利用元が宣言元の部分木にある参照に適用します。子孫のモジュールにも継承し、子の宣言で例外を作れます（[参照の判定](judgment.md)）。
- 自クレート内の参照は、定義のパスと定義元のモジュールで照合します。再公開された名前で書いた参照も、定義元のパスで判定します。
- 宣言元の部分木の内側だけで完結する参照には適用しません（[部分木の除外](judgment.md#部分木の除外)）。
- 分類なしの `outgoing` は、`User::new()` の `User` のような修飾子を検査しません。修飾子は [`outgoing(種類)`](kinds.md#outgoing-の分類) が検査します。
- 違反は `参照位置: 利用元 -> 参照先 violates outgoing 規則 at 規則位置` と報告します（[診断の形式](diagnostics.md)）。

## 分類付きの outgoing

`outgoing(fn) { ... }` や `outgoing(construct) { ... }` のように括弧に分類を書くと、その定義の種類または利用の種類の参照だけを制限します。
書き方と判定は[分類](kinds.md#outgoing-の分類)にあります。

- 分類なしの `outgoing` と各 `outgoing(分類)` は独立して判定し、全てで許可が必要です。
- `outgoing(item = ...)` は宣言エラーです。`outgoing` は規則の対象そのものが定義を指すので、`outgoing { deny(exact(crate::domain::User::new)); }` と書きます。
- `outgoing(deep)` は宣言エラーです（[`incoming(deep)`](incoming-deep.md)）。

## 関連

- 定義する側から利用元を制限するには [`incoming`](incoming.md) を使います。
- 間接の依存も禁止するには [`deny_transitive`](deny-transitive.md) を使います。

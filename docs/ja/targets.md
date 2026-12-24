[English](../targets.md)

# 規則の対象

操作の引数に書くパスを対象と呼びます。`outgoing` の対象は参照先のパス、`incoming` の対象は利用元のモジュールです。
`incoming(item = ...)` の範囲と `deny_transitive` の対象も同じ書き方です。

## パスの書き方

パスは `crate::`、宣言位置からの `self::` と `super::`、外部の `::` で始めます。
`use` と同じ `{...}` でパスの末尾をまとめて書けます（[グループ](targets.md#グループ)）。
モジュールや型は配下も含みます。`exact(...)` はパスの完全一致で、`direct(...)` はモジュール直下の定義を表します。

| 記述 | 一致する対象 |
|---|---|
| `crate::domain` | `domain` とその配下すべて |
| `exact(crate::domain)` | `domain` モジュールそのもの（`use crate::domain;` など） |
| `direct(crate::domain)` | `domain` の直下で定義された定義と、その関連項目・バリアント |
| `exact(crate::domain::User)` | `User` 型そのもの。関連関数などは含まない |
| `crate::domain::User::*` | `User` の関連項目 |
| `exact(crate::domain::User::new)` | `new` そのもの |

`crate::domain` に一致するものは、`exact(crate::domain)`、`direct(crate::domain)`、子モジュールの配下の3つに重なりなく分かれます。

## ワイルドカード

`*` はパスのちょうど1段、`**` は0段以上に一致します。

| 記述 | 一致する対象 |
|---|---|
| `crate::features::*` | `features` 直下の名前1段とその配下。`features` 自身には一致しません |
| `crate::ui::*::widget` | 中間が1段の `widget` とその配下 |
| `crate::ui::**::widget` | 中間が0段以上の `widget` とその配下 |
| `crate::x::**` | `crate::x` と同じ集合 |

## exact と direct

`exact(...)` はパスの完全一致で、配下を含みません。`direct(...)` はモジュール直下の定義を表します。

- `direct(M)` は M 自身にも、M の子モジュールにも、子モジュールの中の定義にも一致しません。
  M 直下の型の関連項目（`M::User::new`）とバリアントには一致します。
- `direct` の中にも `*`・`**`・グループを書けます。`direct(crate::*)` は各トップレベルモジュールの直下の定義です。
  パターンはモジュールと照合するので、型を指す `direct(crate::domain::User)` は何にも一致しません。
- `direct` は定義を指すので、`outgoing` と `outgoing(種類)` の `allow`・`expect`・`allow_only`・`deny`・`forbid`、および `deny_transitive` にだけ書けます。
  `incoming` の対象は利用元のモジュールなので、`incoming` の `direct(...)` は宣言エラーです。
- 外部クレートのモジュール構造は読み込まないため、`direct(::std::fs)` のような外部パスも宣言エラーです。
- `direct` を含む規則の[具体性の比較](judgment.md#具体性の比較)と `forbid` との重なりの検査は、現在の構成のモジュールと定義を使います。

## グループ

規則の対象にも `use` と同じグループを書けます。

```rust
import_guard::architecture! {
    outgoing {
        deny(
            crate::infra::{db, http, filesystem},
            ::std::{fs, net, process},
            ::tokio::{fs, net},
        );
        allow_only(crate::{
            domain::{entities, value_objects},
            application::ports,
            shared,
        });
    }
}
```

- 対象のグループはパスの最後にだけ書けます。`crate::{a, b}::c` は宣言エラーです。
- グループの前には接頭辞（`crate`、`self`、`super`、`::`）が必要です。`::{std, tokio}` は書けますが、
  `{crate::a, ::std}` は宣言エラーです。グループの中のパスを `crate`、`super`、`::` で始めることはできません。
- グループの中の `self` は、グループの直前までのパスを表します。`crate::a::{self, b}` は `crate::a` と `crate::a::b` です。
  `self` の後ろにパスは続けられません。直前のパスがない `::{self}` や `for({self, a})` は宣言エラーです。
- 空のグループ `{}` は宣言エラーです。
- `exact(crate::a::{b, c})` は `exact(crate::a::b)` と `exact(crate::a::c)` です。`direct(...)` も同じです。
- グループは宣言を読む時点で、左から順に深さ優先で複数の対象に展開します。上の `deny` は
  `deny(crate::infra::db, crate::infra::http, crate::infra::filesystem, ::std::fs, ...)` と書いたのと同じ1つの規則です。
  判定、具体性の比較、`forbid` との重なりの検査、警告、診断や `graph` の表示は、展開後の対象ごとに行います。
  `self` と `super` は展開した後に宣言元から解決します。
- 1つの規則の中で同じ対象が重なった場合は1つにまとめます（`self::a` と `crate::m::a` のように、解決後に同じになる対象も含みます）。
  グループで書いた規則と、同じ対象を個別に書いた別の規則は `redundant_rule` になります。

`for(...)` のセレクタのグループは[複数のモジュールを選ぶ](for.md#複数のモジュールを選ぶ)にあります。

## std のマクロ

std のマクロは `::std::println` のように std のパスで照合します。規則の対象に書いた `::println` は
`::std::println` と読み替えます（`exact(::println)` も同様）。std に同名のモジュールがある `::vec`、`::panic`、`::env` は
モジュールを含まないよう `exact(::std::vec)` などとして扱います。宣言の表示や警告には読み替えた後のパスが出ます。
読み替えるのは std のマクロ名1段だけのパスなので、`matches` など同名のクレートは `::matches` 全体ではなく
`::matches::assert_matches` のように2段以上で指定してください。

## 生識別子

生識別子（`r#type`）は `r#` を除いた名前として扱います。`mod r#type` の定義は `crate::r#type::User` と書け、`crate::type::User` と表示します。
規則の対象、`incoming(item = ...)` の範囲、`for(...)` のセレクタのどれでも同じです。

## 存在しない対象

自クレート内の対象に一致するモジュールも定義もなければ、[`unknown_target`](lints.md) を警告します。外部パスは照合しません。

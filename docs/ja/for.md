[English](../for.md)

# for(...)

`for(セレクタ) { ... }` は、セレクタに一致する各モジュールを宣言元として、中の節を適用します。

```rust
import_guard::architecture! {
    for(**::widget) {
        outgoing { deny(crate::platform, crate::usecases, ::println); }
    }
    for(**::focus_state) {
        outgoing { deny(crate::stores, exact(super::widget::*::new)); }
    }
}
```

`for` は宣言位置からの相対モジュールパスに一致するモジュールを選びます。
`*` はちょうど1段、`**` は0段以上に一致します。選んだ各モジュールを起点に
`self` と `super` を解決し、通常の宣言と同様に子孫にも継承します。
規則の対象にもワイルドカードを使えます。

- `for(...)` の中には `outgoing`、`incoming`（括弧付きを含む）、`acyclic` を書けます。`for` の入れ子は宣言エラーです。
- セレクタがどのモジュールにも一致しなければ、[`unmatched_selector`](lints.md) を警告します。
- `for(...)` で複数のモジュールに展開した規則は、診断ではどのモジュールでも同じ位置を示します。`for(...)` 自体の位置は `for` キーワードです。

有効な構成でどの参照にも一致しなかった `allow(...)` は、規則ごと（`for(...)` では選ばれたモジュールごと）に
`check` が `unused_allow` 警告として報告します。他の警告は[警告と厳格な検査](lints.md)を参照してください。

## 兄弟モジュール同士の依存を禁止する

`for(*)` と `super::*` を組み合わせると、同じ親を持つモジュールが互いに依存することを禁止できます。
例えば `features` の下の各 feature は `shared` を使ってよいが、他の feature を直接使ってはいけない、という方針です。

```rust
// features/mod.rs
import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "feature 同士は直接依存しない。共有するものは shared に置く");
        }
    }
}
```

```mermaid
flowchart TD
    A["features::auth"] --> S["shared"]
    B["features::billing"] --> S
    C["features::profile"] --> S
    A -. 禁止 .-> B
    B -. 禁止 .-> C
    C -. 禁止 .-> A
```

図の破線は例です。どの feature からどの feature への参照も禁止します。

- `for(*)` は `features` の子モジュール（`auth`、`billing`、`profile`）をそれぞれ選びます。
  `super::*` は選ばれたモジュールから解決するので、どの子でも `crate::features::*` になります。
- 宣言元の部分木の内側で完結する参照には規則を適用しません。`auth` に適用した `deny(crate::features::*)` は `auth` 自身とその配下
  （`auth::a` から `auth::b` など）を制限せず、他の feature への参照だけを禁止します。
- 規則は子孫にも継承するので、`auth::b` から `crate::features::profile` への参照も違反です。
- `crate::features::*` は `features` 直下の名前1段とその配下です。`features` モジュール自身（`use crate::features;`）と
  `crate::shared` には一致しません。

| 参照 | 判定 |
|---|---|
| `features::auth` → `crate::features::billing::Invoice` | 違反 |
| `features::auth::b` → `crate::features::profile::load` | 違反 |
| `features::auth` → `crate::shared::Clock` | 許可 |
| `features::auth::a` → `features::auth::b::help` | 許可（`auth` の部分木の内側） |
| `features::auth` → `crate::features::Registry` | 違反（下記） |

```text
src/features/mod.rs:26: crate::features::auth -> crate::features::billing::Invoice violates outgoing deny(crate::features::*) at src/features/mod.rs:4
  reason: feature 同士は直接依存しない。共有するものは shared に置く
```

`crate::features::*` は、`features/mod.rs` に直接定義した項目（`crate::features::Registry` とその関連項目）にも一致します。
これを許可するには、同じ `outgoing` に `allow(direct(super));` を足します。
`direct(super)` は `features` 直下の定義だけを指し、`deny(super::*)` より具体的なので、競合の宣言エラーにはなりません。

```rust
// features/mod.rs
import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "feature 同士は直接依存しない。共有するものは shared に置く");
            allow(direct(super));
        }
    }
}
```

`for(...)` の `allow` が使われたかどうかは、選ばれたモジュールごとに調べます。`features` 直下の定義を使わない feature があると、
その feature について `unused_allow: ...: unused allow(direct(crate::features)) in crate::features::profile` を警告します。
警告を避けるには、`for({auth, billing}) { outgoing { allow(direct(super)); } }` のように、必要な feature だけを選んで許可します。

## 複数のモジュールを選ぶ

```rust
import_guard::architecture! {
    for({components, widgets, stores, usecases, entities, vos}) {
        outgoing { deny(::tokio, ::std::fs, ::image); }
    }
    for({components, widgets}::**::{widget, panel}) {
        outgoing { deny(::println); }
    }
}
```

`for(...)` の `{...}` は候補を並べるグループです。パスのどの段にも書け、後ろにパスを続けられます。
グループの中には `infra::{db, cache::{hot, cold}}` のようにパスや入れ子のグループも書けます。
`for(...)` のパスは宣言位置からの相対パスです。`crate`、`self`、`super`、`::` で始めると宣言エラーになります
（グループの中のパスも同じです。グループの中で単独の `self` は、[規則の対象](targets.md#グループ)と同じくグループの直前までのパスを表します）。
`for(...)` はグループを展開した glob のどれかに一致するモジュールを選びます。
`unmatched_selector` は、展開した glob がどれも一致しないときだけ報告します。

規則の対象に書くグループは[規則の対象](targets.md#グループ)にあります。

## 規則の優先度

規則の優先度は `for` が選んだモジュールを基準に決まります。
同じモジュールを選ぶ複数の規則とそこに直接書いた規則は同じ階層で比較します。
上の `for({components, widgets, stores, usecases, entities, vos})` の例で `stores::terminal_image` に `outgoing { allow(exact(::image::DynamicImage)); }`
と書くと、子の許可が優先されます。他の image の型には親の禁止が引き続き適用されます。

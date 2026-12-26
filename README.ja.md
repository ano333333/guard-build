[English](README.md)

# import-guard

import-guard は、Rust のクレートの中で、どのモジュールがどのモジュールを参照してよいかを宣言し、違反を報告するツールです。
規則は各モジュールに `architecture!` マクロで書きます。検査は build.rs か `cargo import-guard check` が行い、Stable Rust で動きます。
試作の段階です。

## 導入

このリポジトリを取得し、検査するクレートの依存にパスで追加します。

```toml
[dependencies]
import-guard = { path = "../import-guard" }

[build-dependencies]
import-guard-build = { path = "../import-guard/import-guard-build" }
```

build.rs から検査を呼びます。

```rust
fn main() {
    import_guard_build::check("src/lib.rs");
}
```

違反があるとビルドが失敗します。動く例は [demo](demo/) にあります。

build.rs を使わない方式もあります。CLI を1回導入し、`cargo check` と一緒に検査します。この方式ではビルド依存の import-guard-build は不要です。

```sh
cargo install --path cargo-import-guard
cargo import-guard check
```

2つの方式の違いとビルド時間の実測値は[導入の方式とビルド時間](docs/ja/setup.md)にあります。

## 例

宣言はモジュールの冒頭に置きます。宣言を置いたモジュールとその子孫に規則を適用します。

### 層の依存の向きを決める

```rust
// src/requests.rs
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
    incoming { deny(crate::clients); }
}
```

`requests` が参照してよい自クレート内の他のモジュールは `vos` と `usecases` だけです。`clients` は `requests` の定義を参照できません。

使った書き方: [`outgoing`](docs/ja/outgoing.md)、[`allow_only`](docs/ja/allow-only.md)、[`incoming`](docs/ja/incoming.md)、[`deny`](docs/ja/deny.md)

### 例外を作れない禁止に理由を付ける

```rust
// src/ui/mod.rs
import_guard::architecture! {
    outgoing {
        forbid(::reqwest, ::hyper, reason = "HTTP通信はclients層に集約する");
    }
}
```

`ui` とその子孫は `reqwest` と `hyper` を参照できません。子孫のモジュールが `allow` を書いても解除できません。理由は違反の次の行に表示します。

使った書き方: [`outgoing`](docs/ja/outgoing.md)、[`forbid`](docs/ja/forbid.md)、[`reason`](docs/ja/reason.md)

### 兄弟モジュール同士の依存を禁止する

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

`features` の子モジュールは、それぞれ他の子モジュールを参照できません。`crate::shared` は参照できます。違反は次のように報告します。

```text
src/features/mod.rs:26: crate::features::auth -> crate::features::billing::Invoice violates outgoing deny(crate::features::*) at src/features/mod.rs:4
  reason: feature 同士は直接依存しない。共有するものは shared に置く
```

使った書き方: [`for(...)`](docs/ja/for.md)、[`outgoing`](docs/ja/outgoing.md)、[`deny`](docs/ja/deny.md)、[`super::*`](docs/ja/targets.md)、[`reason`](docs/ja/reason.md)

### 公開窓口を経由させる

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

`service` 以外のモジュールは、`crate::domain::User` とは書けますが、`crate::domain::internal::User` とは書けません。

使った書き方: [`incoming(deep)`](docs/ja/incoming-deep.md)、[`allow_only`](docs/ja/allow-only.md)、[`reason`](docs/ja/reason.md)

### 層の間の循環を禁止する

```rust
// src/lib.rs
import_guard::architecture! {
    acyclic(depth = 1);
}
```

クレート直下のモジュールを1つの単位として、単位の間の循環依存を禁止します。`a::one` が `b::one` を参照し、`b::two` が `a::two` を参照すると違反です。

使った書き方: [`acyclic`](docs/ja/acyclic.md)

## 次に読むもの

- 全ての書き方と判定の規則は[ドキュメントの目次](docs/ja/README.md)にあります。
- 1つの参照に複数の規則が関わるときの決まりは[参照の判定](docs/ja/judgment.md)にあります。
- 規則と参照を図にするには [`cargo import-guard graph`](docs/ja/cli-graph.md)、ある参照がなぜ許可・禁止されるかを調べるには [`cargo import-guard explain`](docs/ja/cli-explain.md) を使います。変更で制約が緩んだ箇所を調べるには [`cargo import-guard diff`](docs/ja/cli-diff.md) を使います。
- 読み取れない参照があります。[解析範囲と限界](docs/ja/analysis.md)を確認してください。
- 開発に参加するには [CONTRIBUTING.ja.md](CONTRIBUTING.ja.md) を読んでください。

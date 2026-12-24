# 11 incoming(deep)

## 目的

公開窓口を強制する（ref.md の `only_via`、Issue #2 の候補3）。新しい操作は作らず、
「宣言元のサブモジュールを名指しして書かれた参照」を `incoming` の分類 `deep` として扱う。
利用元ごとの例外・`forbid`・`reason`・`expect` は既存の仕組みをそのまま使う。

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

現在の `deny(crate::domain::internal)` は定義元で照合するため、上の2つの `use` を区別できない。

単純な場合は Rust の可視性（`mod internal` を非公開にして `pub use`）で足りる。
`deep` が役立つのは、上の例のように利用者によって通ってよい経路が違う場合。`pub(in path)` は祖先しか指定できない。

## 定義

- 辺ごとに「名指ししたモジュール」の集合を記録する。書かれたパスの接頭辞（パス全体を含む）のうち、モジュールに解決されるものすべて。
  - `crate::domain::internal::User::new` → `crate`、`crate::domain`、`crate::domain::internal`
  - `use crate::domain::internal;` → `crate`、`crate::domain`、`crate::domain::internal`
  - `use crate::domain::internal::*;` → 同上（glob の接頭辞をパス全体として扱う）
  - `use crate::domain::{internal::User, Other};` → `internal::User` の辺は入れ子の接頭辞を連結して `crate`、`crate::domain`、`crate::domain::internal`
  - `super::internal::User`、別名（`use crate::domain::internal as i; i::User`）は、解決先のモジュールで記録する
  - `use` で取り込んだ1段だけの名前（`User`、`User::new`）→ 空（その `use` 自体が検査済み）
- 辺がモジュール A に対して deep であるとは、名指ししたモジュールに A の真の子孫が1つ以上あること。
- `incoming(deep)` の階層（宣言元 A）は、A に対して deep な辺にだけ適用する。

判定は他の `incoming(分類)` と同じく、定義元モジュールから祖先へ階層をたどる。違いは、各階層 A で「辺が A に対して deep か」を調べ、deep でなければその階層を飛ばすことだけ。
部分木の除外も同じで、利用元が A の部分木の中にあれば A の階層は適用しない（`domain` 自身の `pub use internal::User;` は違反にならない）。

対象になるのは定義元が A の部分木にある参照。`domain::internal` が他所の定義を再公開していて、それを `crate::domain::internal::X` と書いた場合は、定義元が `domain` の外なので `domain` の `incoming(deep)` では検査しない（定義元基準という既存の原則のまま）。

## 対象にならない参照

- メソッド呼び出し（`user.save()`）。書かれたパスがない。
- マクロ引数・属性の中のパス（`embedded.rs` が拾う辺）。
- 未解決のパス、外部パス。
- 修飾子の辺。同じパスで本体の辺が検査されるので、重複して報告しない。
  例外: 本体の定義元がその階層の宣言元の部分木の外にある場合（他モジュールのトレイトのメソッド、`User::default()` のような外部・未解決の関連項目）は、
  本体の辺がその階層を通らないので、修飾子の辺を修飾子自身の定義元と、修飾子までのパスが名指ししたモジュールで検査する。

## 構文とモデル

- `Scope` に `Deep` を足す。キーワードは `deep`。
- `incoming(deep) { ... }` のみ。`outgoing(deep)` は宣言エラー（どのモジュールに対して deep かが決まらないため）。
- 他の分類と併記できる（`incoming(deep, construct)` は2つの分類に同じ規則を置く）。
- 中に書ける操作と対象（利用元モジュール）は `incoming` と同じ。
- `extract::Edge` と `Reference` に `named: Vec<String>`（名指ししたモジュール。重複なし、パスの順）を足す。

## 抽出

`extract.rs` で `ast::Path` を辺にするとき、パスの各接頭辞を `Semantics::resolve_path` で解決し、`ModuleDef::Module` になったものを記録する。

- `use` の入れ子では、親の `UseTree` の接頭辞も含めて接頭辞を作る。
- glob（`prefix::*`）は、現在 `prefix` のモジュールへの辺になっている。その辺の `named` に `prefix` 自身を含める。
- `crate`・`self`・`super` もモジュールとして記録してよい（宣言元の真の子孫にはならないので判定に影響しない）。

## 典型的な使い方

| 宣言（`domain/mod.rs`） | 意味 |
|---|---|
| `incoming(deep) { default(deny); }` | 外からは必ず `crate::domain::名前` で参照する |
| `incoming(deep) { allow_only(crate::service); }` | `service` だけはサブモジュールを直接参照してよい |
| `incoming(deep) { deny(crate::ui); }` | `ui` だけ窓口を強制する |

入れ子にもできる。`domain` と `domain::internal` の両方が `incoming(deep)` を持つ場合、`crate::domain::internal::sub::X` は両方に対して deep で、子（`internal`）の階層が先に判定する。
`crate::domain::internal::X` は `internal` に対しては deep ではないので、`domain` の階層だけが判定する。

## 警告

- `ineffective_rule`: 宣言元にサブモジュールがなければ報告する（deep な参照が存在し得ない）。
- それ以外は `incoming` と同じ。

## 他への影響

- `effective.rs`: 仮想的な参照は書かれたパスを持たないので、`deep` は総合の `status` に含めない。
  `EffectivePair` に `deep: Option<Facet>` を足す。対象モジュール T が、`incoming(deep)` を持つ祖先 A の真の子孫であるとき、
  「T を名指しした参照」として判定した結果を入れる。それ以外は `None`。
- `cargo-import-guard`: `--kind deep` を受け付ける。`rules` ビューは `deep` をラベルに出す。`dependencies` ビューで `--kind deep` のときは、`named` に宣言元の真の子孫を含む辺に絞るのではなく、`deep` の検査を受けた辺（`checks` に `incoming(deep)` がある辺）に絞る。JSON の参照に `named` を足す。

## README

「incoming で利用元を制限する」の後に節を足す。冒頭の例、Mermaid の図（UI → domain → internal、Service → internal、UI ⇢ internal 禁止）、
上の表、「対象にならない参照」、可視性で足りる場合の説明を載せる。「旧版の `reexport`…」に類する移行の説明は書かない。

## 受け入れ条件

冒頭の `domain` に対して:

- `ui` の `use crate::domain::internal::User;`、`crate::domain::internal::User::new()`（式の中の完全なパス）、`use crate::domain::internal;`、`use crate::domain::internal::*;`、`use crate::domain::{internal::User};` が違反になる。
- `ui` の `use crate::domain::User;` とその後の `User::new()`、`service` の `use crate::domain::internal::User;`、`domain` 自身の `pub use internal::User;` は違反しない。
- `use crate::domain::internal as i;`（この行が違反）の後の `i::User` も違反になる。
- 違反の診断は `crate::ui -> crate::domain::internal::User violates incoming(deep) allow_only(crate::service) at ...` の形で、`reason` が付く。
- 入れ子の場合の2つの例（上の「典型的な使い方」）が説明どおりに判定される。
- `incoming { allow(crate::ui); }` を併記しても `incoming(deep)` の違反は解除されない。
- `incoming(deep) { expect(crate::ui); default(deny); }` で、`ui` に deep な参照があれば充足、なければ `unfulfilled_expect`。
- `outgoing(deep) {}` が宣言エラー、サブモジュールのないモジュールの `incoming(deep)` が `ineffective_rule` になる。
- メソッド呼び出しとマクロ引数の中のパスが `deep` の違反にならないことを確認し、README に限界として書く。

# 04 exact の意味の統一と direct(...)

## 目的

現在の `exact` は、モジュールを指定すると「モジュール自身とその直下の定義」に、型を指定すると「型そのもの」に一致する。
`exact` を「パスの完全一致」に固定し、直下の定義は新しい `direct(...)` で指定する。

| 記述 | 一致する対象 |
|---|---|
| `crate::domain` | `domain` とその配下すべて（変更なし） |
| `exact(crate::domain)` | `domain` モジュールそのもの（`use crate::domain;` など） |
| `direct(crate::domain)` | `domain` の直下で定義された定義と、その関連項目・バリアント |
| `exact(crate::domain::User)` | `User` 型そのもの（変更なし） |
| `crate::domain::User::*` | `User` の関連項目（既存の `*` で書ける） |
| `exact(crate::domain::User::new)` | `new` そのもの（変更なし） |

`crate::domain` に一致するものは、`exact(crate::domain)`、`direct(crate::domain)`、子モジュールの配下の3つに重なりなく分かれる。

## モデル

`Target { path, exact: bool }` を次に変える。

```rust
pub enum Match { Subtree, Exact, Direct }
pub struct Target { pub path: String, pub mode: Match }
```

`Display` は `path`、`exact(path)`、`direct(path)`。

## 照合

`policy::hits(target, module, item)`（`module` は item を定義したローカルモジュール。外部パスでは `None`。incoming では利用元モジュールが `module` と `item` の両方）:

| mode | 条件 |
|---|---|
| `Subtree` | `matches_path(path, item, false)` |
| `Exact` | `matches_path(path, item, true)` |
| `Direct` | `module` が `Some(m)` で、`matches_path(path, m, true)` かつ `item != m` |

- 現在の「対象が定義元モジュールに完全一致すれば item に一致」という条件は `Direct` だけに残す。
- `direct` の中にも `*`・`**`・グループを書ける。`direct(crate::*)` は各トップレベルモジュールの直下の定義。
- `direct(M)` は M 自身にも、M の子モジュールにも、子モジュールの中の定義にも一致しない。
  M 直下の型の関連項目（`M::User::new`）とバリアントには一致する（定義元モジュールが M のため）。

## 書ける場所

- `direct` は定義を指すので、対象が定義になる場所にだけ書ける: `outgoing` の `allow`・`allow_only`・`deny`・`forbid`・`deny_transitive`、および 08 の `item = ...`。
- `incoming` の規則の対象は利用元モジュールなので、`direct(...)` は宣言エラー（「incoming の対象はモジュール」）。
- 外部パスの `direct(::std::fs)` は宣言エラー（外部クレートのモジュール構造は読み込まないため）。
- std のマクロ名の読み替え（`::vec` を `exact(::std::vec)` にする）は変えない。

## 具体性の比較

`specificity::compare` はパスの言語だけで比較している。`direct` は「どこまでがモジュールか」に依存するため、次のように扱う。

1. `direct(P)` 同士: P と Q をモジュールのパターンとして `exact` 同士で比較した結果をそのまま使う。
2. `direct(P)` と、`direct` でない対象 Q:
   1. Q が `P` の部分木全体を含む（`compare(Subtree(P), Q)` が `Narrower` か同値）なら、`direct(P)` が `Narrower`。
   2. それ以外は、現在の構成のモジュールと定義の全体を母集団にして、両方が一致する集合 A（`direct(P)`）と B（Q）を比べる。
      - 共通部分が空: `Disjoint`
      - B ⊆ A（同じ集合を含む）: `direct(P)` が `Broader`（Q の方が具体的）
      - A ⊊ B: `direct(P)` が `Narrower`
      - それ以外: `Ambiguous { equivalent: false, witness: 共通部分の最小の item }`

2-2 は定義の有無に依存する。例えば `allow(direct(crate::domain))` と `deny(crate::domain::User)` は、`User` とその関連項目がすべて A に含まれるので `deny` が優先される。

`forbid` と `allow` の重なりの検査（`Layer::check_forbidden`）:

- どちらも `direct` でなければ今までどおり `specificity::overlap_outside`。
- どちらかが `direct` なら、母集団のうち `forbid` を宣言したモジュールの部分木の外にあり、両方に一致する定義があれば宣言エラー。例として最小の item を示す。
- `policy::shared_definition`（`exact(モジュール)` が直下の定義に一致することへの対処）は削除する。

これらのために `Layer::compile` にも定義の一覧を渡す。

## 警告

- `unknown_target`: `direct(P)` は、P に一致するモジュールがなければ報告する。モジュールがあって定義が空の場合は報告しない。
- `ineffective_rule`: `direct(P)` が宣言元の部分木の内側かどうかは、`Subtree(P)` として判定する。
- `redundant_rule`: `direct` 同士は P のパターンが同値のとき同じ対象とみなす。`direct` とそれ以外は同じとみなさない。

## 他への影響

- `effective.rs` の `external_classes` は `t.exact` を見ている。`mode == Match::Exact` に置き換える。
- `cargo-import-guard` の JSON は対象を文字列で出している。`direct(...)` がそのまま出ることを確認する。
- `demo/src/lib.rs` の `incoming { allow_only(crate::consumer, exact(crate::api)); }` は意味が変わらない（利用元が `api` 自身のときだけ一致）。

## README

- 「親の制約と例外」の `exact` の説明（「`exact` でモジュールを指定すると直下の定義に限り…」）を上の表に置き換える。
- 「上書きできない禁止」の「`exact` でモジュールを指定した対象は、そのモジュール直下の定義にも一致します…」の段落を削除し、`direct` を含む重なりの検査の説明に直す。
- 「同じ階層で例外を指定する」に `direct` の比較の説明を足す。

## 受け入れ条件

フィクスチャ `domain { pub struct User; impl User { pub fn new() } pub fn load(); pub mod sub { pub fn f(); } }` と利用側で確認する。

- `deny(exact(crate::domain))`: `use crate::domain;` だけが違反。`crate::domain::User` と `crate::domain::load()` は違反しない。
- `deny(direct(crate::domain))`: `User`、`User::new`、`load` が違反。`use crate::domain;` と `crate::domain::sub::f` は違反しない。
- `deny(crate::domain::User::*)`: `User::new` が違反。`User` 型だけの参照は違反しない。
- `deny(crate::domain); allow(direct(crate::domain));`: `sub::f` と `use crate::domain;` が違反、`User::new` は許可。
- `allow(direct(crate::domain)); deny(crate::domain::User);`: `User`・`User::new` が違反、`load` は許可。宣言エラーにならない。
- `allow(direct(crate::domain)); deny(crate::domain::sub);`: 競合しない。
- `forbid(direct(crate::domain))` と子の `allow(crate::domain::User)` が宣言エラーになる。
- `incoming { deny(direct(crate::ui)); }` と `deny(direct(::std::fs))` が宣言エラーになる。
- 既存フィクスチャ `forbid_exact` は、新しい意味で書き直す（旧 `exact(モジュール)` の箇所を `direct` に置き換え、同じ検査が成り立つことを確認する）。

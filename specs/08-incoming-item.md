# 08 incoming(item = ...)

## 目的

特定の定義を利用できるモジュールを、定義側から指定する。現在は利用側の `outgoing { deny(exact(...)); }` でしか書けない。

```rust
// domain/mod.rs
import_guard::architecture! {
    incoming(item = self::User::new) {
        allow_only(crate::factory, reason = "User の生成は factory に集約する");
    }
    incoming(item = self::User::delete) {
        allow_only(crate::usecases::delete_user);
    }
}
```

## 構文

- `incoming(item = 対象) { ... }`。対象の文法は `outgoing` の規則の対象と同じで、`exact(...)`、`direct(...)`、`*`、`**`、グループ（03）を使える。
- `item = ` は1つだけ。定義の種類・利用の種類とは併記できない（`incoming(item = self::A, fn)` は宣言エラー）。
- `outgoing(item = ...)` は宣言エラー（`outgoing` は対象そのものが定義を指すため不要）。
- 中に書ける操作は `incoming` と同じ（`allow`、`allow_only`、`deny`、`forbid`、`default`、09 の `expect`）。その対象は利用元モジュール。

## モデル

`Scope` に `Item(Vec<Target>)` を足す。中身は `self`・`super`・`for` を解決し、グループを展開し、並べ替えて重複を除いた対象の列。
`Direction::keyword()` は `incoming(item = crate::domain::User::new)`。複数に展開された場合は `incoming(item = crate::a::{...})` ではなく、展開後を `, ` で並べて `incoming(item = crate::a::x, crate::a::y)` と表示する。

## 意味

- 範囲（`item = ` の対象）に一致する定義への参照だけに、ブロック内の規則を適用する。一致は `policy::hits(対象, 定義元モジュール, item)` で判定する。
  `item = self::User` は `User` とその関連項目、`item = exact(self::User)` は `User` 型そのもの、`item = self::internal` は子モジュール `internal` の配下すべて。
- 範囲は宣言元の部分木の内側でなければならない。解決後に部分木の外に出る対象が1つでもあれば宣言エラー（「item は宣言元の中の定義を指す」）。外部パスも宣言エラー。
- 範囲ごとに独立した検査とする。分類なしの `incoming`、`incoming(種類)`、他の範囲の `incoming(item = ...)` とは別々に判定し、すべてで許可が必要。
- 継承: 範囲が同じ（解決後の対象の列が等しい）ブロック同士を、同じ方向の階層として子から親へたどる。範囲が違えば別の検査。
  同じ宣言元に同じ範囲のブロックが複数あれば、1つの階層にまとめる（他の方向と同じ）。
- 部分木の除外は他の規則と同じ。宣言元の部分木の内側からの参照には適用しない。
  同じ `domain` の中の兄弟モジュールからの利用も制限したい場合は、その定義があるモジュール（例 `domain/user.rs`）で宣言する。同一モジュール内の参照は今までどおり検査しない。
- 修飾子の辺（`User::new()` の `User`）も、範囲に一致すれば検査する。

## 判定

1つの辺（定義元モジュール M、item I、利用元 S）について:

1. M とその祖先のうち、S を部分木に含まないモジュールの階層から、`Scope::Item` の範囲を集める。
2. I に一致する範囲それぞれについて、その範囲の方向で通常の判定（`evaluate::verdict`）を行う。
3. 結果を `Reference::checks` に、06・07 の検査の後、範囲の表示の辞書順で足す。

診断の `Code` は `Incoming`。本文は `... violates incoming(item = crate::domain::User::new) allow_only(crate::factory) at ...`。

## 警告

- `unknown_target`: 範囲の対象が、現在の構成のモジュールにも定義にも一致しない場合に報告する（`item = self::User::neww` など）。
- 範囲の中の規則には、`incoming` と同じ警告（`unused_allow`、`ineffective_rule`、`redundant_rule` など）を適用する。`redundant_rule` は範囲が同じ規則同士だけを比べる。

## 他への影響

- `effective.rs`: 定義ごとの仮想的な参照に、一致する範囲の判定を含める（総合の `status` に入れる）。`EffectivePair` に `items: Facet`（一致した範囲の判定をまとめたもの）を足す。既存の `items: usize` は `count` などに改名する。
- `cargo-import-guard`: `rules` ビューは、許可・禁止された利用元から宣言元への線に `item = ...` をラベルとして出す。`--kind` を指定したときは `incoming(item = ...)` の規則を除く。

## README

「incoming で定義の種類ごとに…」の後に節を足す。部分木の除外の注意（兄弟モジュールも制限するなら定義のあるモジュールで宣言する）と、
「解析の見落としがあり得るので、認可などの安全性は型と Rust の可視性でも確保する」ことを書く。

## 受け入れ条件

- 冒頭の例で、`factory` 以外からの `User::new()` と、`usecases::delete_user` 以外からの `user.delete()`（メソッド呼び出し）が違反になる。`User` 型の参照や他のメソッドは違反しない。
- `incoming { allow(crate::ui); }` があっても、`incoming(item = self::User::new) { allow_only(crate::factory); }` は `ui` からの `User::new()` を違反にする（独立した検査）。
- 親 `domain` と子 `domain::user` が同じ範囲（`crate::domain::user::User::new`）を宣言した場合、子の規則が先に判定される。
- `for(*) { incoming(item = self::Id) { deny(crate::ui); } }` が、選ばれた各モジュールの `Id` に適用される。`Id` のないモジュールでは `unknown_target` になる。
- `incoming(item = crate::other::X) {}`（部分木の外）、`incoming(item = ::std::fs) {}`、`incoming(item = self::A, fn) {}`、`outgoing(item = self::A) {}` が宣言エラーになる。
- `incoming(item = self::User::{new, delete}) { allow_only(crate::factory); }` が両方の関数に適用され、表示が `incoming(item = crate::domain::User::delete, crate::domain::User::new)` になる。

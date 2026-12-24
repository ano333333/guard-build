# 05 定義の種類の整理

## 目的

`incoming(impl)` は「`impl` を書けるモジュールの制限」と誤読されやすい。`inherent` に改名し、足りない種類を追加する。

## 種類

`model::Kind` を次の10種類にする。`Kind::ALL` と表示はこの順。

| キーワード | 対象 | 判定 |
|---|---|---|
| `trait` | トレイト、トレイトの関連項目（メソッド・定数・型） | 変更なし |
| `inherent` | 型固有の関連関数・メソッド・関連定数 | 旧 `impl` |
| `fn` | 自由関数 | 変更なし |
| `struct` | 構造体 | 変更なし |
| `enum` | 列挙型とバリアント | 変更なし |
| `union` | 共用体 | 新規。`Adt::Union` |
| `type` | 型エイリアス（自由な `type X = ...;`） | 新規。`ModuleDef::TypeAlias` |
| `const` | 定数（自由な `const`） | 新規。`ModuleDef::Const` |
| `static` | 静的変数 | 新規。`ModuleDef::Static` |
| `macro` | 自クレートで定義したマクロ | 新規。`ModuleDef::Macro` |

- `impl` は受け付けない（「expected trait, inherent, fn, ...」の宣言エラー）。
- トレイトの関連定数・関連型は `trait`、型固有の関連定数は `inherent` のまま。`const` には入らない。
- 型エイリアスへの参照は `type` に分類し、エイリアスの先の型は追わない。`type Id = User;` の `Id` への参照は `struct` ではない。
- モジュールには種類がない（変更なし）。

## マクロ

現在 `macro_rules!` のマクロは定義として数えていない（README「限界」）。次のように変える。

- `macro_rules!` と `macro`（2.0）を定義として `Extraction::definitions` に入れる。定義元モジュールは記述したモジュール。item は `{モジュール}::{名前}`。
  `#[macro_export]` 付きでも、定義元は記述したモジュールとする（クレートルートにしない）。
- マクロ呼び出し `name!(...)` と `path::name!(...)` が自クレートのマクロに解決できた場合、その辺に `Kind::Macro` を付ける。
  解決には `Semantics::resolve_macro_call` などを使う。現在の抽出でマクロ呼び出しのパスが辺になっているかを先に確認し、なっていなければ足す。
- derive マクロ・属性マクロ・外部クレートのマクロは対象外（外部パスには種類がない）。
- `module.declarations(db)` にマクロが含まれない場合は、`Module::scope` などから集める。集められない場合は報告して止まる。

## 他への影響

- `import-guard-build/src/extract.rs` の `definition()`、`definitions()`。
- `cargo-import-guard`: `--kind` の受け付けとヘルプ、`views.rs`・`presentation.rs` の `Kind` の列挙、JSON の `kind` の値。
- `import-guard-build/tests/kinds/lib.rs`、`demo/src/lib.rs`、README の `incoming(impl)`。
- `unknown_target` の「定義」にマクロが入る。README「限界」の「`macro_rules!` のマクロ…は定義として数えません」からマクロを外す。

## README

「incoming で定義の種類ごとに利用元を制限する」の例と表を10種類に直す。`--kind` の説明も直す。

## 受け入れ条件

- 既存フィクスチャ `kinds` を `inherent` に書き換えて、判定が変わらない。
- `incoming(impl) {}` が宣言エラーになる。
- 新しいフィクスチャで、`union`・`type`・`const`・`static`・`macro` それぞれについて `incoming(種類) { deny(crate::ui); }` が該当する参照だけを違反にする。
  - `type Id = User;` に対し `incoming(type)` は `Id` の参照を、`incoming(struct)` は `User` の参照だけを対象にする。
  - 型固有の `User::LIMIT` は `incoming(const)` の対象外、`incoming(inherent)` の対象。
  - `macro_rules! m` を別モジュールから `crate::defs::m!()` や `use` 経由で呼ぶと `incoming(macro)` の対象になる。
- `outgoing { deny(exact(crate::defs::m)); }` がマクロ呼び出しを違反にし、`unknown_target` を出さない。
- `cargo import-guard graph --kind inherent,macro` が受け付けられる。

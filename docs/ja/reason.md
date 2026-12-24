[English](../reason.md)

# reason

規則に `reason = "..."` を付けると、その規則の違反に理由を表示します。違反した人に、代わりにどう書けばよいかを伝えるために使います。

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::stores, reason = "UIからの状態変更はRequestを経由すること");
        forbid(::reqwest, ::hyper, reason = "HTTP通信はclients層に集約する");
        default(local, deny, reason = "依存先は明示的に許可する");
    }
    acyclic(reason = "components は一方向に依存させる");
}
```

## 書き方

- `allow`、`expect`、`allow_only`、`deny`、`forbid`、`deny_transitive`、`default`、`acyclic` に書けます。
- 値は空でない文字列リテラルです。通常の文字列と raw 文字列（`r"..."`、`r#"..."#`）が使えます。
  バイト文字列、C 文字列、接尾辞付きのリテラル、文字列以外の値は宣言エラーです。
- 引数の最後に1つだけ書けます。後ろのカンマは任意です。`deny(reason = "...", crate::a)` のように対象より前に書いた場合や、
  `reason` を2つ書いた場合は宣言エラーです。
  `acyclic` だけは引数が全て名前付きなので、`acyclic(reason = "...", depth = 1)` のように `depth` より前にも書けます。
- 対象のない `allow_only(reason = "...")`、`default(deny, reason = "...")`、`acyclic(reason = "...")` も書けます。
- 1つの規則に1つの理由で、規則の全ての対象で共有します。判定には影響しません。
  規則の表示（`deny(crate::stores)` など）にも含めないので、理由だけが違う同じ規則は `redundant_rule` として報告します。

## 表示

理由は、違反の1行目の次に2スペースの字下げで `reason: 文字列` と表示します。理由のない規則には理由の行を表示しません。

```text
src/widgets/editor.rs:24: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores) at src/widgets/mod.rs:8
  reason: UIからの状態変更はRequestを経由すること
```

| 診断 | 表示する理由 |
|---|---|
| 直接の違反 | 判定した規則（`deny`、`forbid`、`allow_only`、`default(..., deny)`）の理由。親の階層の規則で決まった場合は親の規則の理由 |
| `deny_transitive`、`acyclic` の経路の違反 | その規則の理由。経路の各段より前に表示します |
| `unused_allow` | その `allow` の理由 |
| `unfulfilled_expect` | その `expect` の理由 |
| 競合・宣言エラー・その他の警告 | 表示しません |

- `allow` と `expect` の理由は違反には表示しません。`unused_allow` と `unfulfilled_expect` のほかは `cargo import-guard graph --format json` の `rules` で確認できます。
- 同じモジュール・同じ方向で同じ既定を複数の規則が宣言している場合（`default(local, deny)` が2つ、`allow_only` が2つ、
  `allow_only` と `default(deny)` など）、違反に表示する規則は最初の規則のままで、理由は宣言順で最初に理由を持つ規則のものです。
- 1つの節に `acyclic` を複数書いた場合は、それぞれが別の規則で、理由も規則ごとです。
- 文字列に改行を含めた場合、2行目以降は4スペースの字下げで続けます。ソース上の改行が CRLF でも、理由の中の改行は LF として扱います。

# 03 グループ指定

## 目的

`use` と同じ `{...}` を規則の対象にも書けるようにする。現在は `for(...)` の1段分の候補（`{a, b}`）だけが使える。

```rust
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
```

## 構文

対象のパスの文法を次のように広げる。

```text
path   := prefix? segment ("::" segment)* ("::" group)?
        | prefix group                      // crate::{a, b}、::{std, tokio}
group  := "{" tree ("," tree)* ","? "}"
tree   := "self" | segment ("::" segment)* ("::" group)?
segment := 識別子 | "*" | "**"
```

- グループはパスの最後にだけ書ける（`use` と同じ）。`crate::{a, b}::c` は宣言エラー。
- グループの中の `self` は、グループの直前までのパスを表す。`crate::a::{self, b}` は `crate::a` と `crate::a::b`。
- グループは入れ子にできる。
- 空のグループ `{}` は宣言エラー。
- 先頭の接頭辞（`crate`・`self`・`super`・`::`）は必須。`{crate::a, ::std}` は宣言エラー。
- `exact(...)` と `direct(...)`（04）の中にも書ける。`exact(crate::a::{b, c})` は `exact(crate::a::b)` と `exact(crate::a::c)`。

## 意味

- パース時に、左から順に深さ優先で複数の対象へ展開する。展開後は今までの対象と区別しない。
- 1つの規則の中で展開後に同じ対象が重なったら1つにまとめる。
- `RuleInfo::targets`、診断、`graph` の表示は展開後の対象を並べる。
- 具体性の比較、`forbid` との重なりの検査、警告はすべて展開後の対象ごとに行う。

## for(...) のセレクタ

- 同じ文法を相対パスで受け付ける（接頭辞なし。先頭からグループでもよい）。
  `for({components, widgets}::**::{widget, panel})` のように途中にグループを書く現在の形も引き続き受け付ける。
  つまりセレクタだけは、グループの後ろにパスを続けられる。
- セレクタも展開して複数の glob にし、どれかに一致するモジュールを選ぶ。
- `Block::selector` は書かれたとおりの表記（表示用）、展開後の glob は `Block::selectors: Vec<String>` に持たせる。
- `unmatched_selector` は今と同じく、セレクタ全体で1つも選ばないときだけ報告する。
- `policy::matches_path` の `{a,b}` 段の照合は、展開で不要になれば削除してよい。

## README

「複数のモジュールを選ぶ」の節に対象のグループ指定を足す。「パスは `crate::`、…で始めます」の段落にも1文足す。

## 受け入れ条件

- 上の例の2つの規則が、展開後の対象（`crate::infra::db` など）で判定・表示される。
- `crate::a::{self, b::*}`、`::{std::fs, tokio}`、`exact(crate::a::{b, c})`、`super::{x, y}` をパースできる。`self`・`super` は展開後に宣言元から解決される。
- `crate::{a, b}::c`、`crate::a::{}`、`{crate::a}` が宣言エラーになる。
- 既存の `for({a, b}::**::{c, d})` のフィクスチャ（`choices`）の結果が変わらない。
- グループで書いた `deny` と、個別に書いた同じ対象の `deny` が `redundant_rule` になる。

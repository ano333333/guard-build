# 10 acyclic(depth = N)

## 目的

現在の `acyclic()` は各モジュールを頂点にして循環を調べる。`a::one → b::one` と `b::two → a::two` のように、
モジュール単位では循環がなくてもレイヤー（`a` と `b`）単位では相互依存している場合を検出できない。
指定した深さでモジュールをまとめてから循環を調べる。

```rust
// src/lib.rs
import_guard::architecture! {
    acyclic(depth = 1);
}
```

## 構文

- `acyclic();`（今までどおり、モジュール単位）
- `acyclic(depth = N);` N は 1 以上の整数リテラル。`depth = 0`、負数、整数以外は宣言エラー。
- `reason`（02）と併記できる。名前付き引数の順序は問わない: `acyclic(depth = 1, reason = "...")`、`acyclic(reason = "...", depth = 1)`。同じ名前の重複は宣言エラー。
- 1つのブロックに複数書ける（`acyclic(); acyclic(depth = 1);`）。互いに独立した規則。

## モデル

- `Policy::acyclic: bool` と `Policy::id` を、規則の列（深さ・理由・id を持つ）に変える。
- `RuleInfo` に `depth: Option<usize>` を足す。`acyclic` 以外は `None`。`declaration()` は `acyclic()` または `acyclic(depth = 1)`。

## 意味

宣言元を O とする。

- 頂点: O の部分木の各モジュール m を、O からの相対パスの先頭 N 段までに切り詰めたもの。
  - O 自身は頂点 O（深さ 0）。
  - O の子孫で深さが N 以下のものはそのまま頂点。
  - 深さが N を超えるものは、深さ N の祖先の頂点にまとめる。
  - 例（O = `crate`、N = 1）: `crate`、`crate::a`（`crate::a::one`・`crate::a::two` を含む）、`crate::b`。
- 辺: 両端が O の部分木にある自クレート内の参照を、両端の頂点に写したもの。写した結果が同じ頂点になる辺は捨てる。
  通常の `acyclic()` と同じく、直接の依存が許可されていても数え、再公開も含める。
- 判定と報告は `acyclic()` と同じ（強連結成分ごとに循環の実例を1つ）。`acyclic()` は N が無限大の場合に相当する。
- `acyclic()` と `acyclic(depth = N)` はどちらも他方を含意しない（レイヤー内の循環は depth では見えず、レイヤー間の循環はモジュール単位では見えないことがある）。

宣言元自身も頂点なので、`crate` に置いた場合、`lib.rs` の `pub use a::X;` と `a` からの `crate::Error` の参照は循環になる。これは今の `acyclic()` と同じ扱い。

## 報告

各段に、その頂点間の辺を作った実際の参照を1つ示す。同じ頂点の組に複数の参照がある場合は、位置（file、line、column）が最小のものを使う。

```text
crate::a -> crate::b -> crate::a violates acyclic(depth = 1) at src/lib.rs:2
  src/a/one.rs:3: crate::a::one -> crate::b::one
  src/b/two.rs:5: crate::b::two -> crate::a::two
```

- 1行目の経路は頂点。各段の `step` の本文は実際のモジュールの組。
- `PathViolation::path` は頂点の列。実際のモジュールの組は `PathViolation` に `steps: Vec<(String, String)>` として足す。
- 通常の `acyclic()` では頂点と実際のモジュールが一致するので、出力は今と変わらない。

## 警告

- `ineffective_rule`: 宣言元にサブモジュールがなければ報告する（今と同じ条件。頂点が1つしかない）。
- `redundant_rule`: 同じ宣言元・同じ深さの `acyclic` の重複を報告する。

## 他への影響

- `cargo-import-guard`: `rules` ビューのノードの注記を `acyclic(depth = 1)` と出す。`dependencies` ビューの違反経路は、実際のモジュールの組（`steps`）に注記を付ける。JSON の `rules[]` に `depth` を足す。

## README

「循環依存を禁止する」に、冒頭の図（ref.md の Layer A / Layer B の Mermaid）と `acyclic(depth = N)` の説明を足す。

## 受け入れ条件

- フィクスチャ: `a::one → b::one`、`b::two → a::two` だけがあるクレート。
  - `acyclic();` は違反なし。
  - `acyclic(depth = 1);` は `crate::a -> crate::b -> crate::a` を上の形で報告する。
  - `acyclic(depth = 2);` は違反なし（頂点がモジュールと一致する）。
- `a::one → a::two → a::one` だけがある場合、`acyclic()` は違反、`acyclic(depth = 1)` は違反なし。
- `for(features) { acyclic(depth = 1); }` が `features` の子同士の循環だけを調べ、`features` の外を通る経路を数えない。
- `acyclic(depth = 0);`、`acyclic(depth = 1, depth = 2);`、`acyclic(crate::a);` が宣言エラーになる。
- 既存フィクスチャ `cycles` の結果が変わらない。

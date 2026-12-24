[English](../acyclic.md)

# acyclic

`acyclic()` は、宣言元とその子孫の間の循環依存を禁止します。`acyclic(depth = N)` は、モジュールのまとまりの単位で循環を調べます。

```rust
// src/components/mod.rs
import_guard::architecture! {
    acyclic();
}
```

宣言元とその子孫の間で、依存をたどって元のモジュールへ戻れる場合に違反になります。
例えば `app → issue → component_request → app` は違反です。
最後の参照を逆向きにして `app → component_request` にすると循環は解消されます。
クレート全体を検査するにはルートに置きます。`for(components) { acyclic(); }` でも範囲を指定できます。

通常の参照と再公開を含め、検出された定義元への依存を使います。
親子関係だけでは依存とみなしません。同一モジュール内の参照や範囲外を通る経路は除外します。
直接の依存が許可されていても検査し、相互に到達できるグループごとに循環の実例を1つ、各参照位置とともに報告します。

- `architecture!` の直下か `for(...)` の中に書きます。`outgoing` や `incoming` のブロックの中には書けません。
- `allow` と `expect` は `acyclic` の違反を解除しません。
- [`reason`](reason.md) を付けられます。理由は経路の各段より前に表示します。
- 子モジュールのないモジュールでは循環を作れないので、[`ineffective_rule`](lints.md) の警告になります。

## モジュールのまとまりの単位で循環を調べる（depth）

`acyclic()` はモジュールを1つずつ調べます。次の依存では、どのモジュールも循環していませんが、
`a` と `b` は互いに依存しています。

```mermaid
flowchart LR
    subgraph A[Layer A]
        A1[a::one]
        A2[a::two]
    end
    subgraph B[Layer B]
        B1[b::one]
        B2[b::two]
    end
    A1 --> B1
    B2 --> A2
```

`acyclic(depth = N)` は、宣言元から N 段目までのモジュールに、それより深いモジュールをまとめてから循環を調べます。

```rust
// src/lib.rs
import_guard::architecture! {
    acyclic(depth = 1);
}
```

```text
crate::a -> crate::b -> crate::a violates acyclic(depth = 1) at src/lib.rs:2
  src/a/one.rs:3: crate::a::one -> crate::b::one
  src/b/two.rs:5: crate::b::two -> crate::a::two
```

- N は 1 以上の整数リテラルです。`depth = 0`、負の数、接尾辞付きのリテラル（`1usize`）、整数以外は宣言エラーです。
- `reason` と併記できます。順序は問いません（`acyclic(depth = 1, reason = "...")`、`acyclic(reason = "...", depth = 1)`）。
  同じ名前を2回書くと宣言エラーです。
- 調べる単位は、宣言元自身、その子孫のうち N 段目までの各モジュール、N 段目のモジュールにまとめた
  それより深いモジュールです。ルートで `depth = 1` なら `crate`、`crate::a`（`crate::a::one` と `crate::a::two` を含む）、`crate::b` です。
- 両端が宣言元の部分木にある参照だけを使います。まとめた結果、両端が同じ単位になる参照は使いません。
  それ以外は `acyclic()` と同じで、直接の依存が許可されていても数え、再公開も含めます。
- 1行目の経路はまとめた後の単位です。各段には、その段を作った実際の参照を1つ、利用元と参照先のモジュールとともに示します。
  同じ段に参照が複数あれば、位置（ファイル、行、列の順）が最も前のものを示します。`acyclic()` でも同じ基準で選びます。
- `acyclic()` と `acyclic(depth = N)` は別の検査で、どちらも他方を含みません。1つの単位の中の循環（`a::one → a::two → a::one`）は
  `depth = 1` では見えず、上の図のような単位の間の循環は `acyclic()` では見えません。
  両方を調べるには `acyclic(); acyclic(depth = 1);` のように並べます。1つの宣言に複数書いた `acyclic` はそれぞれ別の規則です。
- 宣言元自身も1つの単位です。ルートに置いた場合、`lib.rs` の `pub use a::X;` と `a` の中からの `crate::Error` の参照は
  循環になります。`acyclic()` でも同じです。
- `for(features) { acyclic(depth = 1); }` は `features` の子同士の循環を調べます。`features` の外を通る経路は数えません。

`inspect` の `RuleInfo::depth` は N（`acyclic()` と他の規則では `None`）です。`PathViolation::path` はまとめた後の単位の列、
`PathViolation::steps` は各段の実際の利用元と参照先のモジュールの組で、`acyclic()` と `deny_transitive` では `path` の隣り合う組と同じです。

## graph での表示

`acyclic()` と `acyclic(depth = N)` はモジュールの組ごとの判定を持ちません。[`cargo import-guard graph`](cli-graph.md) は、ノードの注記と違反経路で示します。

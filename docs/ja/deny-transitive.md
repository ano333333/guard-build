[English](../deny-transitive.md)

# deny_transitive

`deny_transitive(対象, ...)` は、対象への直接の依存と、他のモジュールを経由した間接の依存をまとめて禁止します。

```rust
// src/lib.rs または src/main.rs
import_guard::architecture! {
    for(entities) {
        outgoing { deny_transitive(crate::clients); }
    }
}
```

`entities` とその子孫から `clients` やその子孫へ、1本以上の依存をたどって
到達できると違反になります。`entities → vos → clients` の場合、通常の
`deny(crate::clients)` は最初の依存先が `vos` なので通りますが、
`deny_transitive(crate::clients)` はこの経路を検出します。
直接の `entities → clients` があれば、短い方を報告します。

- `outgoing` にだけ書けます。対象は自クレート内のモジュールや定義です。
  `exact(crate::clients::Client)` なら、最後の参照がその型に一致する経路を調べます。
  `direct(crate::clients)` なら、最後の参照が `clients` 直下の定義に一致する経路を調べます。
- 起点は宣言範囲内の全モジュールです。再公開を含め、禁止先のモジュールごとに最短経路を1つ、各参照位置とともに報告します。
- 通常の直接依存の規則とは独立しています。子の `allow(crate::vos)` で経由先を許可しても、到達禁止は解除されません。
- モジュール単位で経路を調べます。実際に呼び出される関数や外部クレートの内部は追跡しません。
- 経路の最後の要素は、モジュールではなく規則に一致した定義です
  （例 `crate::entities -> crate::vos -> crate::clients::Client violates outgoing deny_transitive(crate::clients) at src/lib.rs:4`）。
  各段の参照位置は次の行から並べます（[診断の形式](diagnostics.md#文字列の形式)）。
- [`reason`](reason.md) を付けられます。理由は経路の各段より前に表示します。
- [`forbid`](forbid.md) に推移的な版はありません。到達の禁止には `deny_transitive` を使います。
- 経路は部分木を出入りできるので、`deny_transitive` には `ineffective_rule` を報告しません。
- [`cargo import-guard explain`](cli-explain.md) は、利用元かその祖先の `deny_transitive` の対象に参照先が一致する場合に、その規則を列挙します。

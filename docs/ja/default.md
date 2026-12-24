[English](../default.md)

# default

```rust
import_guard::architecture! {
    outgoing {
        default(local, deny);
        default(external, allow);
        allow(crate::vos, crate::usecases);
        deny(::std::fs);
    }
    incoming { default(deny); allow(crate::app); }
}
```

`default` は、同じ階層の明示的な `allow` と `deny` のどれにも一致しなかったパスの判定です。
パターンではないため、具体性の比較には加わらず、明示的な規則より常に後に使います。
上の例では `vos` と `usecases` 以外の自クレート内のモジュール、および `std::fs` を禁止し、それ以外の外部パスを許可します。

| 書き方 | 対象 |
|---|---|
| `default(deny)`、`default(allow)` | `outgoing` では自クレート内と外部の両方。`outgoing(種類)` では自クレート内の定義。`incoming` では利用元のモジュール |
| `default(local, deny)`、`default(local, allow)` | 自クレート内のパス |
| `default(external, deny)`、`default(external, allow)` | 外部パス。分類なしの `outgoing` だけに書けます |

`incoming` と `incoming(種類)` の利用元は常に自クレートのモジュールなので、`default(external, ...)` は宣言エラーです。
`outgoing(種類)` も自クレート内の定義だけを照合するので、`default(external, ...)` は宣言エラーです。
引数は上の形だけを受け付けます。分類なしの `incoming` と各 `incoming(種類)`、分類なしの `outgoing` と各 `outgoing(種類)` の既定は互いに独立です。利用の種類（`implement`、`construct`）の既定も同じです。

既定はパスの種類（自クレート内・外部）ごとに階層を決めます。例えば子が `default(local, allow)` だけを持つ場合、
自クレート内のパスは子の既定で許可し、外部パスは親の階層の規則と既定で判定します。

同じモジュール・同じ方向（`outgoing` と `incoming` は分類ごと）・同じパスの種類に、異なる既定を宣言すると宣言エラーです。
実際の参照がなくても、別の `architecture!` 呼び出しや `for(...)` で選ばれた規則同士でも報告します。同じ既定の重複は許します。

## 関連

- [`allow_only`](allow-only.md) は `default(..., deny)` と `allow` を合わせた省略形です。
- `default(forbid)` はありません（[`forbid`](forbid.md)）。
- `default` には [`reason`](reason.md) を付けられます。
- `default` は `unused_allow` の対象外で、対象を持たないので `unknown_target` にもなりません（[警告と厳格な検査](lints.md)）。

[English](../allow-only.md)

# allow_only

`allow_only(対象, ...)` は、挙げた対象を許可し、対象と同じ種類の他のパスを禁止します。

```rust
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
}
```

上の例は `vos` と `usecases`、およびその子孫への参照を許可し、他の自クレート内のモジュールへの参照を禁止します。外部パスは制限しません。

## 既定の省略形

`allow_only(a, b)` は、対象に含まれるパスの種類ごとの `default(..., deny)` と `allow(a, b)` を合わせた省略形です。

| 書き方 | 同じ意味 |
|---|---|
| `allow_only(crate::vos)` | `default(local, deny); allow(crate::vos);` |
| `allow_only(::std)` | `default(external, deny); allow(::std);` |
| `allow_only(crate::vos, ::std)` | `default(deny); allow(crate::vos, ::std);` |
| `allow_only()` | `default(deny);`（`outgoing` では外部パスも禁止。`outgoing(種類)` では自クレート内の定義だけ。`incoming` では利用元のモジュール） |

そのため `allow_only(a); allow_only(b);` や `allow_only(a); allow(b);` は記述順や宣言の分け方にかかわらず
`a` と `b` の両方を許可します。同じ種類のパスに明示的な `default(..., allow)` を書くと、省略形の `deny` と競合して宣言エラーです。
`rules` ビューや `inspect` では `allow_only` の名前のまま表示し、対象外として禁止した参照もその規則の判定として数えます。

## 制限するパスの種類

`allow_only` と `default` は指定した種類のパスだけを制限します。
例えば `allow_only(crate::vos)` は外部パスへの参照を制限せず、`allow_only(::std)` は自クレート内の参照を制限しません。
`outgoing` の空の `allow_only()` は、境界を越える自クレート内の参照と外部パスへの参照をすべて禁止します（`default(deny)` と同じ）。

## 書き方と判定

- `allow_only(対象, ..., reason = "...")` と書きます。対象のない `allow_only()` と `allow_only(reason = "...")` も書けます。
- `outgoing`、`incoming`、分類付きの `outgoing(...)` と `incoming(...)`、`incoming(item = ...)`、`incoming(deep)` に書けます。
- 引数は `allow` と同じく、同じ階層の `deny` との[具体性の比較](judgment.md#具体性の比較)に加わります。
- 子の宣言の `allow` は、親の `allow_only` が対象外として禁止した参照を許可します（[親の規則と子の例外](judgment.md#親の規則と子の例外)）。
- `allow_only` は `unused_allow` の対象外です。`allow_only` 同士は和集合なので、対象が交わらなくても `redundant_rule` を警告しません。
- 既定を持つパスの種類が全くない `allow_only` は [`ineffective_rule`](lints.md) の警告になります。
  クレートルートで自クレート内だけを対象にした `allow_only`、`incoming` や `outgoing(種類)` で外部パスだけを対象にした `allow_only` が該当します。

[English](../deny.md)

# deny

`deny(対象, ...)` は、対象に一致した参照を禁止します。

```rust
import_guard::architecture! {
    outgoing { deny(crate::stores, ::std::fs); }
    incoming { deny(crate::clients); }
}
```

上の例は、宣言元から `stores` と `std::fs` への参照を禁止し、`clients` から宣言元への参照を禁止します。

## 書き方

- `deny(対象, ..., reason = "...")` と書きます。対象にはパスを並べます。[`reason`](reason.md) は任意です。
- `outgoing`、`incoming`、分類付きの `outgoing(...)` と `incoming(...)`、`incoming(item = ...)`、`incoming(deep)` に書けます。
- `outgoing` の対象は参照先のパス、`incoming` の対象は利用元のモジュールです（[規則の対象](targets.md)）。

## 判定

- `deny` は一致した参照だけを判定します。
- `deny` には例外を作れます。同じ階層のより狭い [`allow`](allow.md)、`allow_only` の引数、[`expect`](expect.md) は、その対象に一致する参照を許可します
  （[具体性の比較](judgment.md#具体性の比較)）。子の宣言の `allow` も親の `deny` を解除します（[親の規則と子の例外](judgment.md#親の規則と子の例外)）。
- 例外を作れない禁止には [`forbid`](forbid.md) を使います。
- `deny` が禁止するのは直接の参照です。他のモジュールを経由した到達も禁止するには [`deny_transitive`](deny-transitive.md) を使います。
- 存在するが使われていない対象への `deny` は正常な宣言です。警告しません。

違反は次の形で報告します。[`reason`](reason.md) があれば次の行に表示します。

```text
src/widgets/editor.rs:24: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores) at src/widgets/mod.rs:8
  reason: UIからの状態変更はRequestを経由すること
```

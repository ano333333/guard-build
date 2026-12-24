[English](../allow.md)

# allow

`allow(対象, ...)` は、対象に一致した参照を許可します。

```rust
import_guard::architecture! {
    outgoing {
        deny(::std);
        allow(::std::string);
    }
}
```

上の例は `std` への参照を禁止し、`std::string` とその配下だけを許可します。

## 書き方

- `allow(対象, ..., reason = "...")` と書きます。対象にはパスを並べます。[`reason`](reason.md) は任意です。
- `outgoing`、`incoming`、分類付きの `outgoing(...)` と `incoming(...)`、`incoming(item = ...)`、`incoming(deep)` に書けます。
- `outgoing` の対象は参照先のパス、`incoming` の対象は利用元のモジュールです（[規則の対象](targets.md)）。

## 判定

- `allow` は一致した参照だけを判定します。一致しない参照は制限しません。他のパスを禁止するには [`allow_only`](allow-only.md) か [`default`](default.md) を使います。
- 同じ階層の [`deny`](deny.md) とは、対象の具体性で優先を決めます。対象の集合が狭い方が優先です。記述順は影響しません。
  同じ集合や、一部だけ重なる `allow` と `deny` は宣言エラーです（[具体性の比較](judgment.md#具体性の比較)）。
- 子の `allow` は、親の `deny`、`allow_only`、`default` による禁止を解除します（[親の規則と子の例外](judgment.md#親の規則と子の例外)）。
- [`forbid`](forbid.md) は解除できません。同じ階層または祖先の `forbid` と対象が重なる `allow` は宣言エラーです。
- [`deny_transitive`](deny-transitive.md) と [`acyclic`](acyclic.md) の違反は解除しません。

## 警告

有効な構成でどの参照にも一致しなかった `allow(...)` は、規則ごと（`for(...)` では選ばれたモジュールごと）に
`check` が `unused_allow` 警告として報告します。他の警告は[警告と厳格な検査](lints.md)を参照してください。
`for(...)` と `unused_allow` の例は[兄弟モジュール同士の依存を禁止する](for.md#兄弟モジュール同士の依存を禁止する)にあります。

`allow` の理由は違反には表示しません。`unused_allow` の警告に表示します。

## 関連

- まだ残っている違反を一時的に許可するには、`allow` の代わりに [`expect`](expect.md) を使います。

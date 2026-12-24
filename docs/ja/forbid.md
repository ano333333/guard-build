[English](../forbid.md)

# forbid

`deny` は同じ階層のより狭い `allow` や子の規則で例外を作れます。
`forbid` は例外を作れない禁止で、宣言元とその全ての子孫に適用します。

```rust
mod app {
    import_guard::architecture! {
        outgoing { forbid(crate::stores, ::std::fs); }
        incoming { forbid(crate::plugins); }
        incoming(fn) { forbid(crate::ui); }
    }
    mod editor {
        import_guard::architecture! {
            outgoing { default(allow); allow(crate::vos); }
        }
    }
}
```

```mermaid
flowchart LR
    E["app::editor"] -.->|親の forbid で禁止（既定より先）| S["stores"]
    E -->|子の allow で許可| V["vos"]
    P["plugins"] -.->|forbid で禁止| A["app（宣言元）"]
```

- `outgoing`（自クレート内と外部）、`outgoing(種類)`（自クレート内の定義）、`incoming`、`incoming(種類)` に書けます。対象の書き方は `allow` や `deny` と同じで、`exact`、`*`、`**` も使えます（`direct` は `outgoing` と `outgoing(種類)` だけ）。
- 空の `forbid()`、`default(forbid)`、推移的な版はありません。到達の禁止には `deny_transitive` を使います。
- 判定では、宣言元と祖先の `forbid` を明示的な規則や既定より先に調べます。一致すれば、より狭い `allow`、子の `allow`、`allow_only`、`default(allow)` に関係なく禁止です。
  複数の階層の `forbid` に一致した場合は、最も近い階層の規則を判定として表示し、他も使用済みとして数えます。
- `forbid` の宣言元の部分木の内側だけで完結する参照には、他の規則と同じく適用しません。
- `incoming` と各 `incoming(種類)` は独立しています。例えば `incoming(fn)` の `forbid` は、分類なしの `incoming` の `allow` と競合しません。
  `outgoing` と各 `outgoing(種類)` も同じです。

## 宣言時の検査

同じ階層または祖先の `forbid` と、同じ方向の明示的な `allow`、`expect`、`allow_only` の対象を比べます。
`for(...)` と `self::`・`super::` を解決した後のパスで、`forbid` の宣言元の部分木の外に
両方に一致するパスが1つでもあれば宣言エラーです。実際の参照がなくても報告します。
狭い、広い、同じ、一部だけ重なる、のいずれも競合です。エラーには両方の宣言位置と、重なるパスの例を示します。

| `forbid` を置く場所 | `allow` を置く場所 | 例 | 結果 |
|---|---|---|---|
| `app` | `app` | `forbid(crate::stores)` と `allow(crate::stores::cache)` | 宣言エラー |
| `app` | `app::editor` | `forbid(crate::stores)` と `allow_only(crate::stores)` | 宣言エラー |
| `app` | `app::editor` | `forbid(::std::fs)` と `allow(::std)` | 宣言エラー（`::std::fs` で重なる） |
| `app` | `app::editor` | `forbid(crate::plugins::*)` と `incoming { allow(crate::**::extra); }` | 宣言エラー（`crate::plugins::extra`） |
| `app` | `app::editor` | `forbid(crate::**::secret)` と `allow(crate::app::**)` | 許可（重なりは `app` の内側だけ） |
| `app::editor` | `app` | `forbid(crate::stores::cache)` と `allow(crate::stores)` | 許可（子の `forbid` が優先） |
| `app` | 兄弟の `web` | `forbid(crate::stores)` と `allow(crate::stores)` | 許可（`web` には適用しない） |
| `app` | `app` | `forbid(crate::stores)` と `default(allow)` | 許可（既定は代替の判定で、`forbid` を解除しない） |

どちらかの対象が `direct(...)` の場合は、パターンではなく現在の構成の定義と、参照が指す自クレート内のパスで重なりを調べます
（[具体性の比較](judgment.md#具体性の比較)と同じ集合です）。
`forbid` の宣言元の部分木の外で定義され、両方に一致するものが1つでもあれば宣言エラーで、
そのうち最小のパスを例として示します。例えば `forbid(direct(crate::infra))` と子の `allow(crate::infra::query)` は、
`infra` の直下に `query` があれば宣言エラーです。両方に一致する定義がまだなければエラーにしません。

通常の `deny` の具体性の比較や、子の規則による例外は変わりません。`forbid` は `deny` の具体性の比較にも加わりません。

## 関連

- `forbid` には [`reason`](reason.md) を付けられます。
- [`expect`](expect.md) も `forbid` を解除できません。`forbid` と重なる `expect` は宣言エラーです。
- 判定の順序は[参照の判定](judgment.md)にあります。

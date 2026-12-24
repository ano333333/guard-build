[English](../expect.md)

# expect

本来は違反になる参照がまだ残っているときは、`allow` の代わりに `expect` で例外を書きます。
その例外を必要とする参照がなくなると警告するので、例外の消し忘れを防げます。

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::legacy);
        expect(crate::legacy::session, reason = "Issue #123 の移行完了まで一時的に許可");
    }
}
```

- `allow` は恒久的な許可です。
- `expect` は、それがなければ違反になる参照が存在することを期待した例外です。

`expect(対象, ..., reason = "...")` は `allow` を書ける場所すべて（`outgoing`、`incoming`、分類付きの `outgoing(...)`・`incoming(...)`、
`incoming(item = ...)`、`incoming(deep)`）に書けます。対象は1つ以上必要で、`expect()` は宣言エラーです。`reason` は任意です。

## 判定

判定では `allow` と同じに扱います。

- 一致した参照を許可します。
- 同じ階層の `deny` との[具体性の比較](judgment.md#具体性の比較)に `allow` と同じく加わります。
  `deny` より狭ければ例外になり、同じ集合や一部だけ重なる場合は宣言エラーです。
- `forbid` と重なれば宣言エラーです。`forbid` は `expect` でも解除できません。
- `deny_transitive` と `acyclic` は解除しません。

## 充足

`expect` は、次の両方を満たす検査（1つの参照の1つの方向の判定）が1つでもあれば「充足」です。

1. その `expect` が参照に一致し、検査の結果が許可である。
2. 全ての `expect` を無いものとして同じ検査をやり直すと、結果が禁止になる。

2 では1つだけでなく全ての `expect` を外します。同じ参照を覆う `expect` が2つあるとき、どちらも充足とするためです。

| 状況 | 結果 |
|---|---|
| 親が `deny(crate::legacy)`、子が `expect(crate::legacy)`、参照あり | 充足 |
| 同じ階層に `allow_only(crate::a)` と `expect(crate::legacy)`、参照あり | 充足（外すと既定で禁止） |
| どこも禁止していないのに `expect(crate::legacy)`、参照あり | 未充足（外しても禁止にならない） |
| `deny(crate::legacy)` と `expect(crate::legacy::x)`、`x` への参照なし | 未充足 |
| 同じ階層に `allow(crate::legacy)` と `expect(crate::legacy)`、上位で禁止、参照あり | 未充足（外しても `allow` が許可する） |
| 親に `expect`、子に同じ対象の `allow`、参照あり | 親の `expect` は未充足（子で判定が決まり、親は調べない） |

## 警告

未充足の `expect` は `unfulfilled_expect` として警告します（[警告と厳格な検査](lints.md)）。`check_strict` と `--strict` ではエラーです。
理由があれば次の行に表示します。

```text
unfulfilled_expect: src/ui/mod.rs:9: expect(crate::legacy::session) in crate::ui: no reference needs this exception
  reason: Issue #123 の移行完了まで一時的に許可
```

充足した `expect` は違反も `unfulfilled_expect` も出しません。宣言そのものへの警告（対象の一部が存在しない `unknown_target`、同じ `expect` を2つ書いた `redundant_rule` など）は、充足していても報告します。
`inspect` が返す `RuleInfo::excused` は、その `expect` が充足された検査の数です
（`expect` 以外の規則では 0）。1つの参照が複数の方向で `expect` を必要とすれば、方向ごとに数えます。
`for(...)` の `expect` は選ばれたモジュールごとに判定するので、例外が要らなくなったモジュールごとに警告します。

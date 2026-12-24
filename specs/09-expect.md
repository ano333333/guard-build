# 09 expect

## 目的

「本来は違反になる依存が今は存在する」ことを前提にした一時的な例外を書けるようにする。該当する違反がなくなったら警告し、例外の消し忘れを防ぐ。

```rust
outgoing {
    deny(crate::legacy);
    expect(crate::legacy::session, reason = "Issue #123 の移行完了まで一時的に許可");
}
```

- `allow` は恒久的な許可。
- `expect` は、それがなければ違反になる参照が存在することを期待した例外。

## 構文

- `expect(対象, ..., reason = "...")`。`allow` を書ける場所すべてに書ける（`outgoing`、`incoming`、分類付き、`incoming(item = ...)`）。
- 対象は1つ以上必要（`expect()` は宣言エラー）。`reason` は任意。
- `Operation::Expect` を足す。キーワードは `expect`。

## 判定

判定では `allow` と同じに扱う。

- 一致した参照を許可する。
- 同じ階層の `deny` との具体性の比較に `allow` と同じく加わる（`deny` より狭ければ例外になり、同じ集合や一部だけ重なる場合は宣言エラー）。
- `forbid` と重なれば宣言エラー（`forbid` は `expect` でも解除できない）。
- `deny_transitive` と `acyclic` は解除しない。

## 充足

`expect` の規則 R は、次の両方を満たす検査（1つの辺の1つの方向の判定）が1つでもあれば「充足」とする。

1. 実際の判定で R が一致し（`Decision::matched` に R がある）、その検査の結果が許可である。
2. すべての `expect` の規則を無いものとして同じ検査をやり直すと、結果が禁止になる。

2 は「すべての `expect`」を外す。1つだけ外すと、同じ参照を覆う `expect` が2つあるときにどちらも不要と判定されてしまうため。

| 状況 | 結果 |
|---|---|
| 親が `deny(crate::legacy)`、子が `expect(crate::legacy)`、参照あり | 充足 |
| 同じ階層に `allow_only(crate::a)` と `expect(crate::legacy)`、参照あり | 充足（外すと既定で禁止） |
| どこも禁止していないのに `expect(crate::legacy)`、参照あり | 未充足（外しても禁止にならない） |
| `deny(crate::legacy)` と `expect(crate::legacy::x)`、`x` への参照なし | 未充足 |
| `allow(crate::legacy)` と `expect(crate::legacy)` が同じ階層、上位で禁止、参照あり | 未充足（外しても `allow` が許可する） |
| 親に `expect`、子に同じ対象の `allow`、参照あり | 親の `expect` は未充足（子で判定が決まり、親は調べない） |

実装は、`Layer` の判定に「`expect` を除外する」指定を足し、1 を満たした検査についてだけ 2 を計算すればよい。

## 警告

未充足の `expect` は `unfulfilled_expect` として報告する。`check_strict` と `--strict` ではエラー。

```text
unfulfilled_expect: src/ui/mod.rs:9: expect(crate::legacy::session) in crate::ui: no reference needs this exception
  reason: Issue #123 の移行完了まで一時的に許可
```

- `expect` には `unused_allow` を出さない（一致する参照がない場合も `unfulfilled_expect`）。
- `unknown_target` か `ineffective_rule` が出た `expect` には `unfulfilled_expect` を重ねて出さない。
- `redundant_rule` は `expect` 同士も比べる。`allow` と `expect` は別の操作として扱う。
- 宣言にエラーや競合がある場合は、他の警告と同じく出さない。
- 充足した `expect` は何も報告しない。

## 公開 API

- `RuleInfo` に `excused: usize` を足す。その `expect` が充足された検査の数。`expect` 以外は 0。
- `Verdict::Allowed(rule)` はそのまま使う（`rules[rule].operation` が `Expect` かで区別できる）。
- `Operation::denies()` は `false`。

## 他への影響

- `effective.rs`: `expect` は許可として数える。
- `cargo-import-guard`:
  - `rules` ビューは `expect` を許可の線で描き、ラベルを `expect` にする。未充足なら「(未充足)」を付ける（`allow` の「(未使用)」に相当）。
  - `--deny-only` は `allow` と同じく `expect` を除く。
  - JSON の `rules[]` に `excused` を足す。

## README

「同じ階層で例外を指定する」の後に `expect` の節を足す。`allow` との違いと上の表の主な行を載せる。「宣言の警告」の表に `unfulfilled_expect` を足す。

## 受け入れ条件

- 上の表の6つの状況を1つのフィクスチャ（必要なら cfg の変種）で確認する。
- 充足した `expect` は違反も警告も出さず、`excused` が充足した検査の数になる。
- 同じ参照を覆う `expect` が同じ階層に2つあるとき、両方とも充足になる。
- `incoming { default(deny); expect(crate::legacy_ui); }` が `incoming` 側でも同じように働く。
- `forbid(crate::a)` と `expect(crate::a::b)` が宣言エラーになる。`deny(crate::a)` と `expect(crate::a)`（同じ集合）も宣言エラーになる。
- `expect()` が宣言エラーになる。
- `check_strict` 相当で `unfulfilled_expect` がエラーになる。

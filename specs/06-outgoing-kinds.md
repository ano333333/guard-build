# 06 outgoing(分類) と Direction の作り替え

## 目的

`incoming(種類)` と対になる `outgoing(種類)` を追加する。利用側から「型やトレイトは参照してよいが、ロジックの実行は禁止」と書けるようにする。

```rust
// ui/mod.rs
import_guard::architecture! {
    outgoing(inherent, fn) {
        deny(crate::domain, reason = "ドメインロジックは UseCase 経由で実行する");
    }
}
```

## モデル

`Direction` を、向きと分類の組に作り替える。07・08・11 が分類を追加する。

```rust
pub enum Side { Outgoing, Incoming }

pub enum Scope {
    All,          // 分類なし
    Kind(Kind),
    // 07: Usage(Usage)、08: Item(...)、11: Deep
}

pub struct Direction { pub side: Side, pub scope: Scope }
```

- `Direction::keyword()` は `outgoing`、`incoming`、`outgoing(fn)`、`incoming(trait)`。
- `Direction::spelling(&[Direction])` は `outgoing(inherent, fn)` のようにまとめる。
- 既存の `Direction::Outgoing`・`Incoming`・`Classified(k)` の利用箇所をすべて置き換える（`cargo-import-guard` を含む）。

## 構文

- `outgoing(種類, ...) { ... }`。種類は 05 の10種類。重複と空は宣言エラー（`incoming` と同じ）。
- 中に書ける操作は `allow`、`allow_only`、`deny`、`forbid`、`default`。
- `deny_transitive` は分類なしの `outgoing` だけに書ける（`outgoing(fn) { deny_transitive(...) }` は宣言エラー）。

## 意味

- `outgoing(K)` の規則は、利用元が宣言元の部分木にあり、種類が K の定義への参照に適用する。
- 対象の照合は分類なしの `outgoing` と同じ（item のパスと定義元モジュール）。
- 分類なしの `outgoing` と各 `outgoing(K)` は独立に判定し、すべてで許可が必要。継承と具体性は分類ごと。`incoming` と同じ扱い。
- 複数指定（`outgoing(inherent, fn)`）は、それぞれの分類に同じ規則を置いたのと同じ。
- 修飾子の辺（`User::new()` の `User`）は、今の `incoming(種類)` に加えて `outgoing(種類)` でも検査する。分類なしでは今までどおり検査しない。
  例えば `outgoing(struct) { deny(crate::domain); }` は `User::new()` の `User` を違反にする。

### 外部パス

外部クレートは読み込まないため、外部パスには種類がない。`outgoing(K)` は自クレート内の定義だけを判定する。

- `default(deny)`、`default(allow)`、空の `allow_only()` は自クレート内だけを対象にする（`incoming` と同じ扱い）。
- `default(external, ...)` は宣言エラー（「outgoing(種類) は自クレート内の定義だけを照合する」）。
- 対象に外部パスを書いた `allow`・`deny`・`forbid` は `ineffective_rule` 警告。外部パスだけの `allow_only(::std)` も同じ。

## 判定フロー

1つの辺に対する検査は次のとおり。どれか1つでも禁止なら違反。

| 検査 | 階層をたどる起点 | 条件 |
|---|---|---|
| `outgoing` | 利用元 | 修飾子の辺を除く |
| `incoming` | 定義元 | ローカルの定義。修飾子の辺を除く |
| `outgoing(K)` | 利用元 | 辺の種類が K |
| `incoming(K)` | 定義元 | 辺の種類が K |

`Reference::checks` にはこの順で入れる。

## 他への影響

- 診断の `Code` は `Side` で決める（`outgoing(fn)` の違反は `Code::Outgoing`）。
- `effective.rs`: `EffectivePair` に `outgoing_kinds: Vec<(Kind, Facet)>` を足す。総合の `status` には、定義の種類に対応する `outgoing(K)` の判定も含める。
- `cargo-import-guard`:
  - `rules` ビューは `outgoing(K)` の規則を、利用元から対象への線で描く。ラベルに分類を出す。
  - `--kind K` は分類なしの規則と、`incoming(K)`・`outgoing(K)` の規則を残す。
  - `effective` の内訳（例 `[in:許可 impl:禁止]`）は、`out(fn):禁止` のように向きを区別して出す。`incoming` 側は `in(fn):禁止` にそろえる。

## README

- 「incoming で定義の種類ごとに…」の後に `outgoing(種類)` の節を足す。
- 「複数の規則があるときの判定フロー」の図と説明を4つの検査に直す。
- 「旧版の `reexport` は廃止しました…」の段落は、移行の説明なので削除する。

## 受け入れ条件

- 冒頭の例で、`ui` から `domain::User` 型と `domain::Repository` トレイトの参照は許可され、`User::new()`、`user.save()`、`domain::load()` が違反になる。
- 同じ参照が `outgoing` では許可、`outgoing(fn)` で禁止のとき違反になり、診断に `outgoing(fn) deny(...)` と出る。
- 子モジュールの `outgoing(fn) { allow(crate::domain::load); }` が、親の `outgoing(fn) { deny(crate::domain); }` より優先される。分類なしの `outgoing` の `allow` では解除できない。
- `outgoing(struct) { deny(crate::domain); }` が `User::new()` の `User` を違反にする。
- `outgoing(fn) { default(external, deny); }`、`outgoing(fn) { deny_transitive(crate::a); }`、`outgoing() {}`、`outgoing(fn, fn) {}` が宣言エラーになる。
- `outgoing(fn) { deny(::std::fs); }` が `ineffective_rule` になる。
- 既存の `policy.rs` の単体テスト `reject_invalid_kinds` から `outgoing(fn) {}` を外し、受理のテストに移す。

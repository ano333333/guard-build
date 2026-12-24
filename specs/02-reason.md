# 02 reason

## 目的

規則に違反した人へ「ではどう書けばよいか」を規則の定義側から伝える。

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::stores, reason = "UIからの状態変更はRequestを経由すること");
        forbid(::reqwest, ::hyper, reason = "HTTP通信はclients層に集約する");
        default(local, deny, reason = "依存先は明示的に許可する");
    }
    acyclic(reason = "components は一方向に依存させる");
}
```

## 構文

- 書ける場所: `allow`、`allow_only`、`deny`、`forbid`、`deny_transitive`、`default`、`acyclic`（09 の `expect`、10 の `acyclic(depth = N)` にも同じ規則を適用する）。
- 形は `reason = "文字列リテラル"`。通常の文字列と raw 文字列を受け付ける。
- 引数の最後に1つだけ書ける。後ろのカンマは任意。
  - `deny(crate::a, reason = "...")`、`deny(crate::a, reason = "...",)` は可。
  - `deny(reason = "...", crate::a)`、`reason` の重複、空文字列、文字列以外の値は宣言エラー。
- `allow_only(reason = "...")`（対象なし）、`default(deny, reason = "...")`、`acyclic(reason = "...")` も可。
- 対象は `crate`・`self`・`super`・`::` のいずれかで始まるので、`reason` という識別子と紛れない。

## 意味

- 1つの規則に1つの理由。規則の全対象で共有する。判定には影響しない。
- `policy::Rule` と `RuleInfo` に `reason: Option<String>` を足す。`acyclic` は `Policy` 側に持たせる。
- `RuleInfo::declaration()` と `arguments()` は理由を含めない（規則の同一性と表示を変えないため）。

## 表示

理由は `Note { label: "reason", message, location: None }` として診断に付ける。`Display` では `  reason: {文字列}`。

| 診断 | 理由を付ける規則 |
|---|---|
| 直接の違反 | 判定した規則（`deny`、`forbid`、`allow_only`、`default(..., deny)`） |
| `deny_transitive`、`acyclic` の経路の違反 | その規則 |
| `unused_allow` | その `allow` |
| 競合・宣言エラー・その他の警告 | 付けない |

`allow` の理由は違反には出ない。`unused_allow` のほかは `graph` の JSON と `explain`（12）で見える。

`cargo import-guard check` の `rendered` は `= reason: ...` の行を足す。JSON の `children` にも `level: "note"`、`message: "reason: ..."` で入れる。

```text
error[import_guard::outgoing]: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores)
  --> src/widgets/editor.rs:24:5
   = note: rule defined at src/widgets/mod.rs:8:9
   = reason: UIからの状態変更はRequestを経由すること
```

## 他の機能との関係

- `redundant_rule` の比較は理由を無視する。理由だけが違う同じ規則は重複として報告する。
- 同じ既定を複数の規則が宣言した場合（`default(local, deny)` が2つ、`allow_only` が2つなど）、違反に出す理由は、理由を持つ最初の規則のもの（宣言順）。
- `graph --format json` の `rules[]` に `reason`（なければ `null`）を足す。Mermaid と DOT のラベルには出さない。

## README

「上書きできない禁止（forbid）」の前後に `reason` の節を足し、上の例と診断例を載せる。

## 受け入れ条件

- 上の「構文」の可・不可の各例を単体テストで確認する。
- `deny`、`forbid`、`allow_only`、`default` で決まった違反に、それぞれの理由が出る。親の階層の規則で決まった場合は親の規則の理由が出る。
- 理由のない規則の診断は 01 の形から変わらない。
- `deny_transitive` と `acyclic` の違反に理由が出る。
- 理由だけが違う2つの `deny` が `redundant_rule` になる。

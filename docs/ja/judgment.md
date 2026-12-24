[English](../judgment.md)

# 参照の判定

1つの参照に複数の規則が関わるときに、どの規則が判定を決めるかを説明します。

## 検査の順序

1つの参照は次の検査を受け、どれか1つでも禁止なら違反です。

| 検査 | 階層をたどる起点 | 条件 |
|---|---|---|
| `outgoing` | 利用元 | 修飾子（`User::new()` の `User`）を除く |
| `incoming` | 定義元 | 自クレート内の定義。修飾子を除く |
| `outgoing(種類)` | 利用元 | 参照先の定義の種類が一致する |
| `incoming(種類)` | 定義元 | 参照先の定義の種類が一致する |
| `outgoing(利用の種類)` | 利用元 | 参照の利用の種類が一致する |
| `incoming(利用の種類)` | 定義元 | 参照の利用の種類が一致する |
| `incoming(item = ...)` | 定義元 | 参照先の定義が範囲に一致する。一致する範囲ごとに1回 |
| `incoming(deep)` | 定義元 | 参照が、`incoming(deep)` の宣言元（定義元かその祖先）のどれかに対して deep である |

```mermaid
flowchart TD
    O{"利用元の outgoing が禁止？"} -->|はい| N["禁止"]
    O -->|いいえ| I{"定義元の incoming が禁止？"}
    I -->|はい| N
    I -->|いいえ| OK{"利用元の、該当する種類の outgoing が禁止？"}
    OK -->|はい| N
    OK -->|いいえ| K{"定義元の、該当する種類の incoming が禁止？"}
    K -->|はい| N
    K -->|いいえ| OU{"利用元の、該当する利用の種類の outgoing が禁止？"}
    OU -->|はい| N
    OU -->|いいえ| U{"定義元の、該当する利用の種類の incoming が禁止？"}
    U -->|はい| N
    U -->|いいえ| R{"定義元の、参照先に一致する範囲の incoming(item = ...) のどれかが禁止？"}
    R -->|はい| N
    R -->|いいえ| D{"定義元かその祖先の incoming(deep) が、deep な参照を禁止？"}
    D -->|はい| N
    D -->|いいえ| Y["許可"]
```

利用の種類の検査を受けるのは、`implement` か `construct` に当たる参照だけです。
外部パスへの参照は定義の種類も利用の種類もなく定義元もないので、分類なしの `outgoing` だけで判定します。
違反は検査ごとに報告するので、1つの参照が複数の検査で禁止なら、それぞれの規則の診断が出ます。
`incoming(item = ...)` は、定義元とその祖先（利用元を部分木に含むものを除く）が宣言した範囲のうち、参照先の定義に一致するものを全て検査します。
`Reference::checks` にはこの順で結果が入ります。範囲の検査は範囲の表示の辞書順に並び、`incoming(deep)` の検査が最後です。

## 階層をたどる順序

各方向で、まず宣言元とその祖先の [`forbid`](forbid.md) を調べ、一致すれば禁止します。
次に子から親へ順に規則を調べ、最初に許可か禁止が決まった階層を採用します。
1つの階層では、まず明示的な `allow` と `deny` を比べ、対象パスの集合がより狭い規則を優先します。
どれにも一致しなければその階層の[既定](default.md)を使い、既定もなければ親の階層へ進みます。
どの階層でも判定がなければ許可します。

## 部分木の除外

宣言元の部分木の内側だけで完結する参照には、その宣言元の規則を適用しません。

- `outgoing` では、参照先が宣言元の部分木の内側にある参照です。`incoming` では、利用元が宣言元の部分木の内側にある参照です。
- 除外は宣言元ごとに判定します。`ui::editor` から `ui::panel` への参照に `ui` の規則は適用しませんが、`ui::editor` の規則は適用します。
- `forbid`、`incoming(item = ...)`、`incoming(deep)` にも同じ除外があります。
- 同一モジュール内の参照は、どこで宣言しても検査しません。
- 部分木の内側だけを対象にした規則は効果がなく、[`ineffective_rule`](lints.md) の警告になります。

## 親の規則と子の例外

```rust
mod ui {
    import_guard::architecture! {
        outgoing { deny(::std::fs, ::println, crate::stores); }
    }
    mod editor {
        import_guard::architecture! {
            outgoing {
                allow(::std::fs::read, super::super::stores::Draft);
                deny(exact(crate::stores::Draft::new));
            }
        }
    }
}
```

上の例では、`editor` からファイルを読む操作だけを許可し、書き込みには親の禁止が引き続き適用されます。

```mermaid
flowchart LR
    E["ui::editor"] -->|子の allow で許可| R["std::fs::read"]
    E -.->|親の deny で禁止| W["std::fs::write"]
    E -->|子の allow で許可| D["stores::Draft"]
    E -.->|より具体的な deny が優先| N["stores::Draft::new"]
```

`allow` と `deny` は一致した場合だけ判定します。
`allow_only` と `default` は指定した種類のパスだけを制限します。
例えば `allow_only(crate::vos)` は外部パスへの参照を制限せず、`allow_only(::std)` は自クレート内の参照を制限しません。
`outgoing` の空の `allow_only()` は、境界を越える自クレート内の参照と外部パスへの参照をすべて禁止します（`default(deny)` と同じ）。
子の `editor` に `outgoing { default(local, allow); }` を加えると、子の明示的な規則に一致しない自クレート内の参照は、
親の `deny(crate::stores)` ではなく子の既定で許可されます。外部パスは引き続き親の規則で判定します。

## 具体性の比較

```rust
import_guard::architecture! {
    outgoing {
        deny(::std);
        allow(::std::string);
        deny(exact(::std::string::String::new));
    }
}
```

この例では `std::fs::read` を禁止し、`std::string::String` は許可します。
その関連関数のうち `String::new` はさらに狭い禁止規則に一致します。
記述順は判定に影響しません。

同じモジュール・同じ方向の明示的な許可と禁止を、対象パスごとに比較します。
許可には `allow_only` の各引数も含みます。片方に一致するすべてのパスが
もう片方にも一致し、逆が成り立たないとき、前者をより具体的とみなします。
比較するのはパターンが表すパス全体です。通常は子孫も含め、`exact` は末尾で照合を止めます。

| 許可 | 禁止 | 結果 |
|---|---|---|
| `::std::string` | `::std` | string 以下を許可 |
| `crate::stores` | `crate::stores::store` | store 以下を禁止 |
| `crate::ui::*::widget` | `crate::ui::**::widget` | 中間が1段の widget 以下を許可 |
| `crate::x` | `crate::x::**` | 同じ集合なので宣言エラー |
| `crate::**::widget` | `crate::ui::**` | 一部だけ重なるので宣言エラー |

最後の例は `crate::ui::widget` で競合します。許可を `crate::ui::**::widget` に絞れば
禁止の部分集合になります。競合は実際の参照がなくても、現在の構成で有効な宣言を対象に報告します。

`direct(...)` が一致する範囲は、どこまでがモジュールでどこからが定義かで決まります。
そのため `direct` を含む比較は、パターンだけでなく現在の構成のモジュールと定義も使います。

- `direct(P)` 同士は、P と Q をモジュールのパターンとして `exact(P)` と `exact(Q)` のように比べます。
- `direct(P)` と `direct` でない対象 Q では、Q が P の部分木全体を含むなら `direct(P)` がより具体的です。
  それ以外は、現在の構成のモジュールと定義のうち、それぞれに一致するものの集合を比べます。
  共通のものがなければ競合しません。Q の集合が `direct(P)` の集合に含まれる（同じ集合を含む）なら Q がより具体的、
  `direct(P)` の集合が Q の集合に真に含まれるなら `direct(P)` がより具体的です。
  どちらでもなければ宣言エラーで、両方に一致するもののうち最小のパスを例として示します。

| 許可 | 禁止 | 結果 |
|---|---|---|
| `direct(crate::domain)` | `crate::domain` | 直下の定義を許可。`domain` 自身と子モジュールの配下は禁止 |
| `direct(crate::domain)` | `crate::domain::User` | `User` とその関連項目を禁止。直下の他の定義は許可 |
| `direct(crate::domain)` | `crate::domain::sub` | 重ならない（`sub` は子モジュール） |
| `direct(crate::**)` | `crate::**::sub` | 一部だけ重なれば宣言エラー（例 `sub` 直下の定義 `crate::domain::sub::f`） |

2行目は `User` とその関連項目がすべて `domain` の直下の定義に含まれるので、禁止の方が具体的です。
定義の有無で結果が変わるため、cfg で定義が変わると比較の結果も変わることがあります。
比較に使う集合は、モジュール、定義の一覧（モジュール直下の宣言、マクロ、トレイトの項目、列挙型のバリアント、
型固有の関連項目。ブロックの中に書いた `impl` の項目も含みます）、それに現在の構成の参照が指す自クレート内のパスです。
最後のものは、マクロの引数の中に書いた `crate::facade::User::NAME` のように、再公開を経由していて定義の一覧にないパスです。
規則はこうしたパスも判定するので、比較にも含めます。例えば `deny(direct(crate::facade))` と
`allow(crate::facade::User::NAME)` は、このパスへの参照があれば `allow` の方が具体的です（`forbid` との重なりの検査でも同じです）。
そのため `direct` を含む比較に限り、参照の追加で結果が変わることがあります。
同じ結論の規則や、交わらない規則は競合しません。

`forbid`、`deny_transitive`、`acyclic` はこの優先順位の対象外です。

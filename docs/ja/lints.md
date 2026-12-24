[English](../lints.md)

# 警告と厳格な検査

## 厳格な検査

通常の検査は、効果のない宣言を警告として報告し、失敗しません。警告もエラーにするには厳格な検査を使います。

| 方式 | 通常 | 厳格 |
|---|---|---|
| build.rs | `import_guard_build::check("src/main.rs");` | `import_guard_build::check_strict("src/main.rs");` |
| CLI | `cargo import-guard check` | `cargo import-guard check --strict` |

厳格な検査では、未使用の `allow` や未充足の `expect` を含む全ての警告がビルドの失敗になります。
特定の構成だけで使う例外には、宣言側にも対応する `#[cfg(...)]` を付けてください。

## 警告の形式

効果のない宣言を、`lint名: 規則位置: 内容` の形式で報告します。
`check` は Cargo 警告として出力し、`check_strict` はエラーにします。
`analyze_with_warnings` はエラーと警告の組を、`inspect` は `warnings` を、どちらも `Diagnostic` で返します（[診断の形式とライブラリ API](diagnostics.md)）。
警告の `code` は `Code::Lint("unused_allow")` のように lint 名を持ちます。
`cargo import-guard graph` は標準エラーに `warning:` として出力します。
規則位置はその規則の操作名の行です。`unmatched_selector` は `for` キーワードの行を指します。
`incoming(item = ...)` の範囲への `unknown_target` は、`item = ` の直後の対象の行を指します。
`no_declarations` はクレート全体への警告なので位置を持たず、内容の先頭にクレートルートのパスを示します。
同じ `architecture!` の中で同じ対象を複数の規則に書いた場合、`unknown_target` は最初の規則だけに報告します。

## 警告の一覧

| lint | 報告する条件 |
|---|---|
| `unused_allow` | 有効な構成でどの参照にも一致しなかった `allow(...)` |
| `unfulfilled_expect` | 有効な構成でどの参照にも必要とされなかった `expect(...)`（[`expect`](expect.md)）。一致する参照がない場合も含みます |
| `unknown_target` | 自クレート内の対象に一致するモジュールも定義もない。`incoming` と `direct(...)` の対象はモジュールだけと照合します |
| `unmatched_selector` | `for(...)` が選ぶモジュールがない |
| `ineffective_rule` | 構造上どの参照にも適用されない規則（下記） |
| `no_declarations` | 有効な `architecture!` 呼び出しが1つもない |
| `redundant_rule` | 同じモジュール・方向・操作で、対象の集合（`default` ではパスの種類と判定）が同じ規則が重複している |

## unknown_target

`unknown_target` は関連項目、列挙型のバリアント、`exact`、`*`、`**` を含めて、
`self`・`super`・`for` を解決した後のパスで照合します。外部パスは照合しません。
存在するが使われていない対象への `deny` は正常な宣言として扱います。
`direct(P)` は P に一致するモジュールがなければ報告します。モジュールがあれば、直下に定義がなくても報告しません。
`incoming(item = ...)` の範囲の対象は、`outgoing` の対象と同じくモジュールと定義の両方と照合します。
宣言元のモジュールごとに、規則のない空のブロックでも報告します。範囲に一致するものがなくても、ブロックの中の規則には他の警告を通常どおり適用します。
cfg で無効なモジュールや定義は存在しないものとして扱うため、構成によって警告が変わります。

## ineffective_rule

`ineffective_rule` は次の場合に報告します。

- モジュール自身の部分木の内側の参照には、その宣言は適用されません。そのため、部分木の内側だけを対象にした `allow`、`deny`、`forbid`
  （例えばクレートルートの `outgoing { deny(crate::domain); }` や `deny(self::inner)`）は効果がありません。
  `direct(P)` が部分木の内側かどうかは、P の部分木全体で判定します。
- `incoming` の利用元は常に自クレートのモジュールなので、外部パスを対象にしても効果がありません。
- `outgoing(種類)` は自クレート内の定義だけを照合するので、外部パスを対象にしても効果がありません
  （例 `outgoing(fn) { deny(::std::fs); }`、`outgoing(fn) { allow_only(::std); }`）。
- `default` と `allow_only` は対象外のパスも判定するため、対象が部分木の内側でも境界外への参照を制限します。
  効果がないと判定するのは、既定を持つパスの種類が全くない場合だけです（例 クレートルートの `default(local, deny)`、
  `incoming { default(deny); }`、自クレート内だけを対象にした `allow_only`、`incoming` で外部パスだけを対象にした `allow_only`）。
  ルートの `outgoing` で外部パスの既定を持つ規則（`default(deny)`、`default(external, ...)`、`allow_only(::std)`、空の `allow_only()`）は有効です。
- `incoming(deep)` は子モジュールのないモジュールでは適用される参照があり得ません。他の分類と併記した規則（`incoming(deep, construct)`）は、
  `incoming(deep)` の分だけを報告し、残りの分類にはほかの警告を通常どおり適用します。
- `acyclic()` と `acyclic(depth = N)` は子モジュールのないモジュールでは循環を作れません。`deny_transitive` は経路が部分木を出入りできるため報告しません。

## redundant_rule

`redundant_rule` は対象の順序や `crate::x` と `crate::x::**` のような同じ集合の書き分けを同一とみなします。
`direct(P)` 同士は P のパターンが同じ集合を表すとき同一とみなします。`direct(...)` とそれ以外の対象は、
現在の構成で同じ定義に一致していても同一とみなしません。
選ぶモジュールの集合が同じ宣言同士だけを比較します。
`acyclic` は深さが同じもの同士だけを比較します（`acyclic()` と `acyclic(depth = 1)` は重複ではありません）。
同じ規則を3つ以上書いた場合は、2つ目以降のそれぞれを、最初に重複した規則を相手として1件ずつ報告します。
`incoming(item = ...)` の規則は、範囲が同じ規則同士だけを比較します。
`allow_only` 同士は和集合なので、対象が交わらなくても警告しません。

## 警告の対象と重なり

`default` と `allow_only` は `unused_allow` の対象外で、対象を持たない `default` は `unknown_target` にもなりません。
`expect` にも `unused_allow` は出しません。一致する参照がない `expect` は `unfulfilled_expect` です。
`redundant_rule` は `expect` 同士も比べます。`allow` と `expect` は別の操作なので、対象が同じでも重複とはみなしません。

1つの規則には最も根本的な警告だけを出します。例えば対象が存在しない規則は `ineffective_rule` と
`redundant_rule` の対象から外します（`unused_allow` は報告します）。
`unknown_target` か `ineffective_rule` を報告した `expect` には、`unfulfilled_expect` を重ねて出しません。
`unfulfilled_expect` と `redundant_rule` は別の事柄なので、両方に当たる `expect` には両方を報告します。
宣言にエラーや競合がある場合は、どの警告も出しません。

## 限界

- 判定は現在の構成の宣言と定義だけに基づきます。実際の参照の有無からは推測しません。
  他の構成でだけ存在する対象は、その構成でだけ解析すれば警告されません。
- フィールドと再公開した名前は定義として数えません。
  再公開した名前を対象にした規則は、通常のコードの参照が定義元で照合されるため実際にも一致しません。
  マクロの引数の中に書いたパスは書いたとおりに照合するので、再公開した名前の規則が一致することがあります。
  その場合も `unknown_target` は報告します。
- `redundant_rule` は2つの規則の組だけを調べます。親モジュールの規則との重複や、
  `default(deny)` に含まれる `default(local, deny)` のような包含は報告しません。

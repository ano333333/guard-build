[English](../cli-explain.md)

# cargo import-guard explain

規則が増えると、ある参照がなぜ許可・禁止されるのかを追いにくくなります。
`explain` は、利用元のモジュールと参照先のパスを受け取り、その参照に該当する検査と、検査ごとにたどった階層・一致した規則・結果を表示します。
コードに参照を書く必要はありません。判定には `check` が実際の参照に使うのと同じ関数を使うので、同じ参照をコードに書いたときの `check` の結果と一致します。

```sh
cargo import-guard explain --from crate::widgets::editor --to crate::stores::Store
```

```text
Decision: DENY

Source: crate::widgets::editor
Target: crate::stores::Store (struct, defined in crate::stores)

outgoing: DENY
  crate::widgets::editor
    no rules
  crate::widgets
    allow_only(crate::stores, crate::domain)   matched, overridden by deny(crate::stores::Store)   src/widgets/mod.rs:3
    deny(crate::stores::Store)                 matched, more specific                              src/widgets/mod.rs:4
    => denied by deny(crate::stores::Store) at src/widgets/mod.rs:4
       reason: 状態の変更は Request を経由する

incoming: unconstrained
  crate::stores
    no rules

outgoing(struct): unconstrained
  crate::widgets::editor
    no rules
  crate::widgets
    no rules

incoming(struct): unconstrained
  crate::stores
    no rules
```

| オプション | 意味 |
|---|---|
| `--from <MODULE>` | 利用元のモジュール（必須）。`crate` から書きます。存在しなければエラーで、同じ名前のモジュールか、存在する祖先の子モジュールを候補として示します |
| `--to <PATH>` | 参照先（必須）。`crate` で始まる自クレート内のパスか、`::` で始まる外部パス。`self`・`super` は利用元から解決し、`r#type` は `type` と読みます（規則の対象と同じ） |
| `--as <分類>` | 利用の種類（`implement`、`construct`）と `deep` を仮定します。`--as construct,deep` や繰り返しで複数指定できます。分類のない `--as=` はエラーです |
| `--format <text\|json>` | 既定は `text` |
| Cargo の対象 | `graph` と同じです（`--manifest-path`、`-p`、`--lib`、`--bin`、`--features`、`--all-features`、`--no-default-features`、`--target`） |

`--to` は次の順で解釈します。

1. 現在の構成にある定義のパスなら、その定義です。定義元のモジュールと種類が決まり、`outgoing(種類)`・`incoming(種類)` の検査も行います。
   `Type::new` のような関連項目や列挙型のバリアントも定義です。
2. モジュールのパスなら、そのモジュール自身への参照です（種類なし）。
3. どちらでもない自クレート内のパスは、パスを含む最も内側のモジュールにある種類のない定義とみなして判定し、
   `Note: no definition found for ...; judged by the path alone` と注記します。
4. 外部パスは `outgoing` だけを調べます。

`--as` の仮定は次のとおりです。

- `implement`・`construct` は、定義の種類にかかわらず、その利用の参照とみなして `outgoing(利用の種類)`・`incoming(利用の種類)` の検査を加えます。
- `deep` は、定義元のモジュールを名指ししたパスで書いたとみなします（[`named`](incoming-deep.md) に定義元のモジュールとその祖先が入ります）。
  `incoming(deep)` の検査は、この仮定があり、定義元の祖先に `incoming(deep)` の宣言元があるときだけ表示します。
  `--as deep` がなければ、`use` した名前だけで書いた参照と同じく、どのモジュールも名指ししない参照です。
- 外部パスには利用の種類も書かれたモジュールもないので、`--as` を付けるとエラーです。

## 出力の読み方

- 1行目は総合の結果です。禁止した検査が1つでもあれば `DENY`、なければ許可した検査が1つ以上あれば `ALLOW`、どの検査も判定しなければ `UNCONSTRAINED` です。
- 検査は[検査の順序](judgment.md#検査の順序)の順（`outgoing`、`incoming`、`outgoing(種類)`、`incoming(種類)`、`outgoing(利用の種類)`、`incoming(利用の種類)`、
  定義に一致する `incoming(item = ...)`、`incoming(deep)`）に、その参照に該当するものを全て並べます。
- 検査ごとに、たどったモジュールを子から親の順に並べます。`outgoing` 側は利用元から、`incoming` 側は定義元から上にたどります。
  その方向の規則がないモジュールは `no rules`、規則はあるがどれも一致せず既定もないモジュールは `no matching rule` です。
- 一致した規則は1行ずつ、規則・何が起きたか・位置の順に示します。複数の対象が一致した規則も1行です
  （`deny` は、解除されなかった対象があればその対象で、なければ解除された対象で示します。JSON の `target` がその対象です）。

| 表示 | 意味 |
|---|---|
| `matched, decides` | この規則が階層の判定を決めた |
| `matched, more specific` | 同じ階層のより広い規則より具体的なので、この規則が決めた |
| `matched, not lifted by an allow` | 一致した `allow` があるが、この `deny` を解除しなかった。定義のないパス（`--to` の解釈 3）でだけ表示します。対象の具体性は存在する定義で比べるので、どちらが具体的とも言えない場合があるためです |
| `matched, overridden by deny(...)` | 一致したが、同じ階層のより具体的な `deny` が優先された |
| `matched, overridden by forbid(...) of <モジュール>` | 一致して階層の判定を決めたが、`forbid` が優先された |
| `matched, lifted by allow(...)` | 一致した `deny` を、同じ階層のより具体的な `allow`・`allow_only`・`expect` が解除した |
| `matched, forbid cannot be overridden` | 最も近い階層の `forbid` に一致した。どの階層の許可や既定があっても禁止 |
| `matched` | 一致したが、同じ働きの規則が先にあった（2つめ以降の `allow`、遠い階層の `forbid` など） |
| `no explicit rule decides, default used` | 明示的な規則では決まらず、この規則（`default(...)` か `allow_only`）の既定で決まった |

- 階層が判定を決めた場合は `=> denied by ... at 位置`（許可なら `allowed by`、既定なら `by the default of ...`）と、規則に `reason` があればその理由を続けます。
  別の階層の `forbid` が優先された場合は `, but forbid(...) of <モジュール> denies` を付けます。
- 判定を決めた階層より上は `forbid` だけを調べます。その方向の規則がある上位のモジュールだけを
  `decided below: only forbid is checked here` として示し、一致した `forbid` がなければ `no matching forbid` です。
- 参照が部分木の内側で完結するために規則を適用しなかったモジュールは `skipped: reference stays inside this module's subtree`、
  `incoming(deep)` で deep でないために飛ばしたモジュールは `skipped: not a deep reference for this module` です。
  どちらも、その方向の規則があるモジュールだけを示します。
- `expect` が一致して検査を通った場合は、`expect` を全て外したときの結果を `expect:` の行に示します。
  外すと禁止になるなら `is needed here (fulfilled)`、ならないなら `is not needed here (unfulfilled)` です。
  `unfulfilled_expect` の警告は全ての参照を合わせて判断するので、この1件が不要でも警告が出るとは限りません。
- 利用元かその祖先の `deny_transitive` の対象に参照先が一致する場合は、最後に
  `Apart from the direct decision, rules forbid reaching the target over any path of references:` として列挙します。
  直接の判定（1行目）には含めません。`acyclic` は列挙しません。
- 利用元と定義元が同じモジュールなら、`References inside one module are not checked.` と表示して終わります。

規則の位置は、カレントディレクトリより下のファイルを相対パスで示します。

ライブラリからは `inspect` の結果に対して `Analysis::explain(&Query { source, target, assume })` を呼ぶと、同じ内容を `Explanation` として受け取れます。
宣言が無効な場合（`Analysis::valid` が `false`）、利用元のモジュールがない場合、パスや仮定が不正な場合は `Err` です。

## JSON

`--format json` は同じ内容を JSON で出力します（`import_guard_build::Explanation` の各フィールドに対応します）。

| キー | 内容 |
|---|---|
| `source`、`item`、`module`、`kind` | 利用元、判定したパス、定義元のモジュール（外部パスは `null`）、定義の種類（なければ `null`） |
| `guessed` | `--to` の解釈 3 で判定したか |
| `qualifier` | 関連項目やバリアントのパスで、その前の型・トレイト・列挙型が定義である場合、そのパス。なければ `null` |
| `also` | 同じパスを持つが説明しなかったもの。定義の種類の文字列か、モジュールを表す `null` |
| `same_module` | 利用元と定義元が同じモジュールか。`true` なら `checks` は空 |
| `usages`、`deep` | `--as` で仮定した利用の種類と `deep` |
| `decision` | `"DENY"`、`"ALLOW"`、`"UNCONSTRAINED"` |
| `checks` | 検査の配列。`direction`、`verdict`、`layers`、`expects`（一致して検査を通した `expect`）、`without_expects`（それらを外したときの判定。なければ `null`） |
| `transitive` | 該当する `deny_transitive` の規則 |

`layers` の各要素は `owner`、`declared`（その方向の規則があるか）、`above`（下の階層が決めた後で `forbid` だけを調べたか）、
`skipped`（`"subtree"`、`"not_deep"`、`null`）、`rules`、`outcome`（この階層の判定。なければ `null`）、`explained_by`（理由を持つ規則）を持ちます。
`rules` の各要素は `rule`、`target`（一致した対象。既定は `null`）、`effect`（`{"effect": "decided"}`、`"forbids"`、`"matched_only"`、`"default_used"`、
`{"effect": "overridden", "by": 規則}`、`{"effect": "lifted", "by": 規則}`）です。
判定は `{"verdict": "denied", "rule": 規則}`、`{"verdict": "allowed", "rule": 規則}`、`{"verdict": "unconstrained"}` のいずれかです。
規則は `{"id", "owner", "declaration", "location": {"file", "line", "column"}, "reason"}` に展開します。

## 終了コード

問い合わせなので、結果が `DENY` でも終了コードは 0 です。
引数の誤り、存在しない `--from`、無効な宣言（宣言エラーを標準エラーに出力します）は 2 です。
`cargo metadata` の失敗など対象を解決できない場合は、`graph` と同じく 1 です。

## 限界

- `--to` は定義そのもののパスです。再公開した名前（`pub use crate::data::Value;` に対する `crate::api::Value`）は定義ではないので、解釈 3 の扱いになります。
  コード中の `use crate::api::Value;` は定義 `crate::data::Value` への参照として検査されるので、`--to crate::data::Value` を指定してください。
- 同じパスを持つものが複数ある場合（同名の関数とマクロ、マクロとモジュールなど）は、規則が指定できる種類を持つ最初の定義
  （[種類の一覧](kinds.md#定義の種類)の順）を説明し、ほかは `Note: ... is also the path of ...` として注記します。選ぶ方法はありません。
- `--as implement`・`--as construct` は、定義の種類と合わなくても仮定どおりに検査します（関数への `construct` など、実際には起きない参照も問い合わせられます）。
- `--as deep` が仮定するのは、定義元のモジュールを通して書いたパスです。定義元より深いモジュールを通る再公開のパス
  （定義元が `domain` で、書いたパスが `crate::domain::internal::User`）で書いた参照は、`--to` に定義のパスを渡しても再現できません。
- `Type::member` の `Type` の部分（修飾子）としての検査は問い合わせられません。コードに `crate::b::S::new()` と書くと、`check` は `S::new` への参照とは別に
  `S` への参照も検査しますが、`--to crate::b::S::new` が示すのは前者だけです。この場合は
  `Note: a path written as ... also names crate::b::S, which check judges as a reference of its own` と注記するので、`--to crate::b::S` も確認してください。
  `--to` に型のパスを渡すと、型を直接参照したときの検査を示します。
  修飾子は `outgoing`・`incoming` の検査を受けず、`incoming(deep)` では member の定義元が宣言元の部分木の内側なら member の参照に任せますが、
  `incoming(deep)` は利用元だけで判定するので、member を `--to` に渡した結果と同じ判定になります。
- 解析範囲と Cargo の対象の扱いは `graph` と同じです。

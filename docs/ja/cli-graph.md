[English](../cli-graph.md)

# cargo import-guard graph

`cargo import-guard graph` は、宣言した規則、実際の参照、実効判定を Mermaid、Graphviz DOT、JSON で出力します。
build.rs の `check` と同じ解析・判定を `import_guard_build::inspect` 経由で使います。
利用者の build.rs や依存関係を変更する必要はありません。

```sh
cargo install --path cargo-import-guard   # このリポジトリから導入する
cd demo
cargo import-guard graph                                    # 規則（rules）を Mermaid で出力
cargo import-guard graph --view dependencies --format dot | dot -Tsvg > deps.svg
cargo import-guard graph --view effective --focus crate::data --format json
cargo import-guard graph --view effective --depth 1 --local-only   # 外部パスを除いて自クレート内だけ
```

矢印はどのビューでも **利用元から定義元** に向かいます。
`incoming` の規則は、許可・禁止された利用元から宣言元へ向かう矢印で描きます。
`incoming(item = ...)` の規則も同じ矢印で描き、ラベルに範囲を `incoming(item = crate::domain::User::new) allow_only` のように示します。

## ビュー

`--view` でビューを選びます。

| ビュー | 内容 |
|---|---|
| `rules`（既定） | 宣言した規則 |
| `dependencies` | 実際の参照。モジュールの組ごとの参照数と違反数を示します |
| `effective` | 参照の有無にかかわらず、全てのモジュールの組と外部パスのグループに対する実効判定 |

### rules

- どの参照にも一致しなかった規則には「(未使用)」を付けます。別の規則が先に判定した参照でも、対象に一致すれば使用済みです。
- `expect` は `allow` と同じ許可の線で描き、ラベルを `expect` とします。未充足なら「(未使用)」の代わりに「(未充足)」を付けます。
- `for(...)` は六角形のノードから選ばれたモジュールへの `selects` 線で示します。一致するモジュールがない `for` も表示します。
- `allow_only()` は、覆うパスの種類ごとに「(境界外の自クレート)」と（`outgoing` では）「(外部クレート)」への禁止の破線で描きます。
- `default(...)` は、パスの種類ごとに「(境界外の自クレート)」または「(外部クレート)」への許可の実線か禁止の破線で描きます。
- `acyclic()` と `acyclic(depth = N)` は、宣言どおりのノードの注記で示します。
- `forbid` は暗い赤の太い破線です（JSON の `style` は `forbid`）。`deny_transitive` は紫の太い破線です。

### dependencies

- 違反を含む組は赤の太線です。
- `acyclic()`、`acyclic(depth = N)`、`deny_transitive` の違反経路の各段にも注記を付けます。
- `acyclic(depth = N)` の段は、まとめた後の単位ではなく、段を作った実際の利用元と参照先のモジュールの組に付けます。

### effective

- outgoing、incoming、outgoing(種類)、incoming(種類) を親の規則と具体性を含めて判定し、組全体を「明示許可」「一部明示許可」「混在」「禁止」「制約なし」に分類します。
- 各方向の内訳（例 `[in:許可 out(fn):禁止 in(inherent):禁止]`）も表示します。分類ごとの内訳は `out(種類)` と `in(種類)` で向きを区別します。
- 利用の種類の内訳（`out(construct)`、`in(implement)` など）も表示しますが、組全体の分類には含めません。
- `incoming(item = ...)` は、定義に一致した範囲の判定をまとめて `in(item)` として表示し、組全体の分類に含めます（JSON の `direction` は `incoming(item)`）。
- `incoming(deep)` は、その宣言元の真の子孫を定義元とする組にだけ `in(deep)` として表示し、組全体の分類には含めません。
- `deny_transitive` の制約は紫の破線、`acyclic()` と `deny_transitive` の実際の違反経路は赤の太線で、直接の判定とは別の線です。

## effective の判定

`effective` では、定義元のモジュール自身と、そこに定義された項目（構造体、列挙型とバリアント、トレイトとその項目、型固有の関連項目、関数など）を
1つずつ参照したとみなして判定します。例えば型は使えても `User::new()` は禁止される組は「混在」です。
外部パスは、規則に書いた具体的な外部パスのうち最も長いもの（なければクレート名）でまとめます。
外部クレートは読み込まないため、外部パスとそのまとめ方は use とパスの綴りからのヒューリスティックな推定です。
そのパス自身、その配下の任意の名前（`exact` だけで書かれたパスを除く）、実際に参照したパスを判定します。
外部パスの既定（`default(external, ...)`、`default(deny)` など、外部パスを含む `allow_only`、`outgoing` の空の `allow_only()`）がある場合は、
規則にも参照にも現れないクレートを `::*` のグループとして判定します。
`default` による許可と禁止も、明示的な規則と同じく「明示許可」「禁止」などに数えます。
仮想的な参照には利用の種類がないので、`implement` と `construct` の規則は組全体の判定に含めません。
代わりに、定義元のモジュールに該当する定義がある組にだけ、利用の種類ごとの内訳を付けます。
`implement` はトレイト、`construct` は構造体・共用体・列挙型（とそのバリアント。バリアントのない列挙型を含む）が該当し、その定義をその形で利用したときの判定を示します。
`incoming(item = ...)` は、判定する定義ごとに、その定義に一致する範囲の判定を組全体の判定に含めます。
`--kind` を指定した場合も、その種類の定義に一致する範囲は含めます。
内訳の `in(item)` は、範囲がどれかの定義を許可または禁止した組にだけ付けます。
仮想的な参照には書かれたパスもないので、`incoming(deep)` の規則も組全体の判定に含めません。
代わりに、`incoming(deep)` の宣言元の真の子孫を定義元とする組に、内訳 `in(deep)` を付けます。
これは定義元のモジュールを名指しした参照（`定義元::名前`）に対する判定です。利用元が宣言元の部分木の内側にある組では「制約なし」です。
`--include-unconstrained` を付けない場合、制約がなく参照もない組は描きません。

## JSON

JSON の `rules` の各要素は、`default` に `{"action": "deny", "domains": ["local"]}` のような既定を持ちます。
`allow_only` は省略形として設定する `deny` の既定を、既定を持たない規則は `null` を示します。
`reason` は規則の `reason = "..."` の文字列で、なければ `null` です。Mermaid と DOT のラベルには理由を出しません。
`excused` はその `expect` が充足された検査の数で、`expect` 以外の規則では 0 です。
`depth` は `acyclic(depth = N)` の N で、`acyclic()` とほかの規則では `null` です。
違反経路（`paths` の各要素）は、`path` に経路（`acyclic(depth = N)` ではまとめた後の単位）、`steps` に各段の実際の利用元と参照先
（`{"from": ..., "to": ...}`）、`locations` に各段の参照位置を持ちます。
参照（dependencies の `samples` の各要素）は、`kind` に定義の種類、`usage` に利用の種類（`"implement"`、`"construct"`、なければ `null`）、
`named` に書かれたパスが名指ししたモジュールの配列（外側から順。なければ空）を持ちます。

## フィルタ

フィルタは元のパスで適用し、その後で `--depth` がモジュールをまとめます。
例えば `--focus crate::ui::editor --depth 1` は editor の線だけを残して `crate::ui` として描きます。

| オプション | 効果 |
|---|---|
| `--depth N` | `crate` から N 段より深いモジュールをまとめます。まとめた組の判定が異なる場合は「混在」です |
| `--focus crate::domain` | そのモジュールか子孫に接する線だけを残します |
| `--kind 分類` | 指定した分類に絞ります（下記） |
| `--deny-only` | 禁止を含む規則（`allow`、`expect`、`default(..., allow)` 以外）、違反のある参照、「禁止」「混在」の組と推移制約だけを示します |
| `--violations` | 実際に違反した規則、違反を含む組、違反経路だけを示します。違反は `--kind` と `--local-only` で絞った参照から数えます。dependencies では違反を含む組の参照数は違反以外も含む総数です |
| `--local-only` | 外部パスのノードと線を全てのビューから除きます。大きなクレートで Mermaid の線の上限（標準500本）に当たる場合に使います |
| `-o FILE` | 標準出力の代わりにファイルへ書きます |

### --kind

`--kind` には分類を指定します。`--kind inherent,macro` のように複数指定でき、いずれかの分類に一致するものを残します。

| 指定できる分類 | 値 |
|---|---|
| 定義の種類 | `trait`、`inherent`、`fn`、`struct`、`enum`、`union`、`type`、`const`、`static`、`macro` |
| 利用の種類 | `implement`、`construct` |
| その他 | `deep` |

どの分類でも、rules は分類なしの規則と、該当する分類の `incoming(...)`・`outgoing(...)` の規則を示します。`incoming(item = ...)` の規則は除きます。

定義の種類を指定した場合は次のとおりです。

- dependencies は、その種類の定義への参照だけを示します。
- effective は、その種類の定義に対する判定だけを示します。

利用の種類を指定した場合は次のとおりです。

- dependencies は、その利用の参照だけに絞ります。
- effective は、その利用に該当する種類の定義に対する判定を示します。`implement` は `trait`、`construct` は `struct`・`enum`・`union` です。

`deep` を指定した場合は次のとおりです。

- rules は `incoming(deep)` の規則を残します。
- dependencies は、`incoming(deep)` の検査を受けた参照（`checks` に `incoming(deep)` がある参照）だけに絞ります。
  子孫のモジュールを名指ししただけで、どの `incoming(deep)` も適用されなかった参照は含めません。
- `deep` は定義の種類を選ばないので、effective は `deep` だけを指定した場合は指定なしと同じ組を判定します。

## 解析する Cargo の対象

`cargo metadata` で対象を選びます。`--manifest-path`、`-p/--package`、`--lib`、`--bin NAME` を指定できます。
指定がなければカレントディレクトリのパッケージのライブラリ、なければ唯一のバイナリを解析します。
cfg は `rustc --print cfg`（`--target TRIPLE` で変更可）と、`--features`、`--all-features`、`--no-default-features` から求めた
パッケージ内の feature で決めます。build.rs から呼ぶ `check` と同じく test は除外します。

外部クレート名は、`cargo metadata --offline --locked`（指定した feature 付き）で解決した依存関係の
`resolve.nodes[].deps[].name`（別名を含む、コード中で使う名前）から、通常の依存だけを取ります。
ネットワークに接続せず Cargo.lock も書き換えません。Cargo.lock がない、更新が必要、
依存のソースが未取得などで解決できない場合は、宣言した依存の名前（別名、または `-` を `_` にしたパッケージ名）を使い、
その旨を標準エラーに出力します。この場合、パッケージ名とライブラリ名が異なる依存は外部クレートとみなされません。
バイナリを解析する場合は同じパッケージのライブラリも加えます。解決のための `cargo metadata` は数百 ms かかります。

## 限界

- 解析範囲と精度は `check` と同じです（単一クレートとして読み込む、外部クレートは読み込まない、マクロ展開を網羅しない等）。
  ただし外部クレート名を使って外部パスを絞り込むため、外部パスは `cargo import-guard check` と一致し、build.rs の `check` より少なくなることがあります。
- feature は対象パッケージの `[features]` 内の含意だけを解決します。依存先の feature や `dep:` の有効化は cfg に影響しません。
  プロファイル（`--release` 相当）は選べず、`debug_assertions` などは `rustc --print cfg` の既定値に従います。
- 宣言にエラーや競合がある場合、判定は表示できません。rules と dependencies は描きますが、判定と未使用の表示は省き、エラーを標準エラーに出力します。
- effective の判定は既存の定義と仮想的な参照に対するものです。マクロ・属性内のパスや再公開の経路そのものは区別しません。
  `--kind` で指定した種類の定義がないモジュールは、その種類の仮想的な定義で判定します。
- `deny_transitive` の紫の線は、経路があれば禁止されるという制約です。実際の違反は赤の違反経路で示します。
- `acyclic()` と `acyclic(depth = N)` は組ごとの判定を持たないため、ノードの注記（`acyclic()`、`acyclic(depth = 1)`）と違反経路だけで示します。`--kind` を付けると違反経路は表示しません。
- 大きなクレートで effective を全組描くと図が大きくなります。`--depth`、`--focus`、`--local-only` で絞ってください。

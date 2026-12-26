[English](../cli-diff.md)

# cargo import-guard diff

`check` は、宣言に違反した参照を見つけます。宣言そのものを緩めた変更は、違反がなければ通ります。
`diff` は、base のソースと現在の作業ツリーをそれぞれ解析し、制約が緩んだ箇所を報告します。
PR で制約が緩んだときに、マージは止めずに CI で警告する使い方を想定しています。

```sh
cargo import-guard diff --base origin/main          # git のリビジョンと比べる
cargo import-guard diff --base-dir ../base-checkout # 別の場所にあるソースツリーと比べる
```

```text
Compared with base 1a2b3c4 (merge base of origin/main and HEAD)
Target: host, features: default

Loosened: 1 cause, 2 module pairs, 4 questions

src/lib.rs:3
  was: outgoing deny(crate::stores, ::web_sys)   base:src/lib.rs:3
  now: no rule
  denied -> free: 4 questions in 2 pairs
    crate::ui -> ::web_sys
    crate::ui -> ::web_sys::*
    crate::ui::editor -> ::web_sys
    crate::ui::editor -> ::web_sys::*

Tightened: 1 cause, 2 module pairs, 2 questions
  src/lib.rs:3   outgoing forbid(crate::net)   free -> forbidden: 2 questions in 2 pairs

Changed: 1
  src/lib.rs:8   acyclic() -> acyclic(depth = 1) at crate::app

Modules added: 1
  crate::extra
```

`architecture!` の行の差分ではなく、判定の差で比べます。
`deny` のグループから対象を1つ消す、`for(...)` の対象を狭める、といった行が残ったまま緩む変更を報告し、
`deny` を同じ範囲の `allow_only` にまとめるような、判定の変わらない書き換えは報告しません。

| オプション | 意味 |
|---|---|
| `--base <REV>` | base の git リビジョン。`REV` と `HEAD` の merge-base と比べます |
| `--base-dir <PATH>` | base のソースツリー。カレントディレクトリに対応する base 側のディレクトリを指定します |
| `--format <text\|json\|markdown\|github>` | 既定は `text` |
| `-o, --output <FILE>` | 標準出力の代わりにファイルへ書きます |
| `--fail-on-loosened` | 緩んだものが1つでもあれば終了コード 3 で終わります |
| Cargo の対象 | `graph` と同じです（`--manifest-path`、`-p`、`--lib`、`--bin`、`--features`、`--all-features`、`--no-default-features`、`--target`）。両方の木に同じものを適用します |

`--base` と `--base-dir` は、どちらか1つが必須です。

## 比べるもの

`diff` は、[`explain`](cli-explain.md) に問い合わせられる内容を「質問」として、両方の木で同じ質問を判定し、答えを比べます。
質問は、利用元のモジュール、参照先、仮定の組です。判定には `check` と `explain` が使うのと同じ関数を使います。

自クレート内の質問は次のとおりです。

- 利用元は、両方の木にあるモジュールです。
- 参照先は、両方の木にあるモジュール自身と、そのモジュールの定義のうち、パスと定義の種類が両方の木で同じものです。利用元と定義元が同じ組は除きます。
- 仮定のない質問に加えて、`implement`・`construct` で利用できる定義にはその利用の種類を仮定した質問を、
  定義元の祖先がどちらかの木で `incoming(deep)` を宣言している場合は `deep` を仮定した質問を足します。

外部パスの質問は次のとおりです。

- 利用元は、両方の木にあるモジュールです。
- 参照先は、規則の対象に書いた具体的な外部パス（`*` を含まないもの）とその配下の任意の名前（`::web_sys::*` と表示します）、
  実際の参照が指す外部パスを、両方の木から集めたものです。どちらかの木に外部パスの既定があれば、規則にも参照にも現れないクレート（`::*`）も加えます。

外部パスの判定は利用元とパスの綴りだけで決まるので、片方の木にしか現れないパスも両方で判定します。
[`graph --view effective`](cli-graph.md) と違い、外部パスを規則の書き方でまとめません。

### 答えの強さ

質問の答えを、次の4段階の強さに分けます。強さが下がった質問が「緩んだ」（Loosened）、上がった質問が「強まった」（Tightened）です。

| 強さ | 条件 |
|---|---|
| `forbidden` | どれかの検査を [`forbid`](forbid.md) が禁止した |
| `denied` | どれかの検査が禁止した（`forbid` 以外） |
| `excused` | どの検査も禁止しないが、[`expect`](expect.md) を全て外すと禁止になる |
| `free` | 上のどれでもない（許可、制約なし） |

- 明示的な許可と制約なしは区別しません。`check` の結果が同じであるためです。
- 2つの検査が禁止していた質問で片方の規則だけを消した場合、強さは変わらないので報告しません。
- 仮定のある質問は、同じ利用元と参照先の仮定のない質問と強さの変化が同じなら報告しません。報告するときは `(as construct)` のように示します。

### 経路の制約

直接の判定とは別に、次の2つを宣言の有無で比べます。

- [`deny_transitive`](deny-transitive.md): 両方の木にあるモジュールの組ごとに、該当する規則があるかを比べます。あった組でなくなれば緩んだ、逆は強まったものです。
- [`acyclic`](acyclic.md): 両方の木にあるモジュールごとに、宣言があるかを比べます。`depth` だけが変わった場合は、緩んだとも強まったとも判定せず `Changed` に出します。
  まとめる単位が変わると、見つかる循環は増えることも減ることもあるためです。

### 片方にしかないモジュール

片方の木にしかないモジュールは、利用元としても定義元としても比べません。`Modules added` と `Modules removed` に名前を出し、緩みには数えません。
改名や移動をしたモジュールは、消えたモジュールと増えたモジュールとして出ます。

## base の指定

現在側は常に作業ツリーです。コミットしていない変更も含みます。

- `--base-dir <PATH>` は git を使いません。ほかの VCS や、CI で base を別の場所にチェックアウトする構成で使えます。
  `PATH` はカレントディレクトリに対応する base 側のディレクトリで、base 側の `cargo metadata` はそこで実行します。
  `--manifest-path` は相対パスだけを受け付け、base 側では `PATH` から解決します。
- `--base <REV>` は、`REV` と `HEAD` の merge-base を一時ディレクトリに取り出して比べます。
  base ブランチの先端ではなく merge-base と比べるのは、分岐後に base ブランチで強まった制約を「緩んだ」と報告しないためです。
  取り出しには専用の index ファイルを使うので、リポジトリの index、`HEAD`、作業ツリー、worktree の一覧は変わりません。submodule の中身は取り出しません。
- 両方の木を、実行中の版の解析と判定で比べます。cfg は `graph` と同じく `rustc --print cfg` と feature から求め、1回の実行で比べる構成は1つです。
- base 側に対象のパッケージやターゲットがなければ、`Nothing to compare` と表示して終了コード 0 で終わります。
  base 側に `architecture!` が1つもない場合は、制約のない木として比べます。

## 出力の読み方

- 1行目は base の説明、2行目は比べた構成です。`--target` がなければ `host` と表示します。
- 緩んだものは、原因ごとにまとめます。原因は、base 側で禁止していた規則（`was:`）と、現在側でその検査を決めた規則（`now:`。なければ `no rule`）の組です。
  1つの `for(...)` が複数のモジュールに展開した規則は、1つの原因にまとめます。原因は質問の数が多い順に並べます。
- 原因の見出しは、現在側のソースの位置です。現在側の規則の位置、同じ宣言元・操作・方向の規則のうち base 側の行に最も近いもの、
  base 側の規則を書いたモジュールにある `architecture!` の節、base 側と同じファイルの同じ行、の順で最初に決まるものを使います。
  どれも決まらなければ `(no position in the head)` です。base 側の位置には `base:` を付けます。
- 原因ごとに、強さの変化ごとの件数と、質問の例を5件まで示します。全件は JSON に入ります。
  組（pair）は、利用元と定義元のモジュールの組です。外部パスは利用元とクレートの組で数えます。
- 強まったものは原因ごとに1行で、位置、現在側の規則、件数を示します。
- 差がなければ `No change in constraints.` と表示します。

## 出力形式

- `text` は上の例の形式です。
- `markdown` は同じ内容の Markdown です。緩んだ原因を表にまとめ、質問の例を原因ごとの `<details>` に入れます。PR のコメントやジョブの要約に使えます。
- `github` は GitHub Actions のワークフローコマンドを出力し、その後に `text` と同じ内容を続けます。
  緩んだ原因ごとに `::warning` を1つ、`depth` だけが変わった `acyclic` ごとに `::notice` を1つ出します。
  `::warning` は10件までで、原因がそれより多いときは、10件目が残りの原因をまとめた位置のない注釈になります。
  GitHub は1ステップで表示する注釈の数を制限しますが、公式の文書に値がないため、10件はコミュニティで報告されている値です。
- `json` は全ての質問を含みます（下記）。

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0
- run: cargo import-guard diff --base "origin/${{ github.base_ref }}" --format github
- run: cargo import-guard diff --base "origin/${{ github.base_ref }}" --format markdown >> "$GITHUB_STEP_SUMMARY"
```

浅いクローンでは merge-base を求められません。`fetch-depth: 0` で履歴を取得するか、base を別の場所にチェックアウトして `--base-dir` に渡してください。

### JSON

| キー | 内容 |
|---|---|
| `format` | JSON の形式の版。現在は `1` |
| `base`、`configuration` | base の説明と、比べた構成（`target`、`features`、`all_features`、`no_default_features`） |
| `summary` | `loosened` と `tightened` のそれぞれの `causes`、`pairs`、`questions` の数 |
| `loosened`、`tightened` | 原因の配列 |
| `changed` | `depth` だけが変わった `acyclic`。`owner`、`base` と `head` の規則の配列 |
| `added_modules`、`removed_modules` | 片方の木にしかないモジュール |

原因は `subject`（`"direct"`、`"transitive"`、`"acyclic"`）、`base` と `head`（規則。なければ `null`）、`position`（`{"file", "line"}`。なければ `null`）、`pairs`、`changes` を持ちます。
規則は `{"side", "id", "owner", "declaration", "location": {"file", "line", "column"}, "reason"}` で、`side` は `"base"` か `"head"` です。`id` はその木の中だけで通用します。
`changes` の各要素は `source`、`target`、`module`（定義元。外部パスは `null`）、`kind`、`assume`（`"implement"`、`"construct"`、`"deep"`、なければ `null`）、
`before`、`after`（強さ）です。`transitive` では `target` が到達先のモジュール、`acyclic` では `source` と `target` が宣言元です。

ライブラリからは、`inspect` の結果2つに対して `import_guard_build::diff(&base, &head)` を呼ぶと、同じ内容を `Diff` として受け取れます。
どちらかの宣言が無効な場合（`Analysis::valid` が `false`）は `Err` です。

## 終了コード

| 値 | 場合 |
|---|---|
| 0 | 比べられた。緩んだものがあっても、`--fail-on-loosened` がなければ 0 です |
| 1 | 対象を解決できない（`cargo metadata` の失敗、`--base` の解決や取り出しの失敗、存在しない `--base-dir`） |
| 2 | 引数の誤り、どちらかの木の宣言が無効（どちらの木かと宣言エラーを標準エラーに出力します） |
| 3 | `--fail-on-loosened` を付けていて、緩んだものがある |

## 実行時間

モジュールの組が約5万あるクレートで、2回の解析と比較を合わせた `cargo import-guard diff --base HEAD` の実時間は約 2.7 秒、最大メモリは約 140 MB でした
（release ビルド、2回の測定。環境は[導入の方式とビルド時間](setup.md)の測定と同じです）。

## 限界

- 検出の範囲は `check` と同じです。再公開やマクロの引数を経由する参照のように `check` が検出できないものは、`diff` でも検出しません。
- 宣言の外の変更は見ません。build.rs の `check_strict` を `check` に変える、CI の引数から `--strict` を外す、といった変更は報告しません。
- 既存のモジュールを緩める代わりに、緩い宣言を持つモジュールを新しく足す変更は、`Modules added` にしか現れません。
- 改名・移動したモジュールの判定は比べません。
- 1回の実行で比べるのは、1つのクレートの1つの構成です。cfg で切り替わる宣言は、その構成で有効なものだけを比べます。
  ターゲットや feature で宣言が変わるクレートでは、`--target` と `--features` を変えて複数回実行してください。
- 外部パスは、規則と参照に現れたパスだけを比べます。
- 意図した緩みを承認して警告を消す仕組みはありません。
- 解析範囲と Cargo の対象の扱いは `graph` と同じです。

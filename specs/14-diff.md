# 14 cargo import-guard diff

Issue #6 の実装仕様。

## 目的

`check` は、宣言に違反した参照を見つける。宣言そのものを緩めた変更は、違反がなければ通る。
base のソースと現在のソースをそれぞれ判定し、制約が緩んだ箇所を報告するコマンドを追加する。
PR で制約が緩んだときに、マージは止めずに CI で警告する使い方を想定する。

```sh
cargo import-guard diff --base origin/main
cargo import-guard diff --base-dir ../base-checkout
```

`architecture!` の行の差分ではなく、判定の差で比べる。行が残ったまま緩む変更
（`deny` のグループから対象を1つ消す、`for(...)` の対象を狭めるなど）を拾い、
制約を強める書き換えを警告しないためである。

## 比較の定義

### 質問

`explain` に問い合わせられる内容を「質問」と呼ぶ。質問は、利用元のモジュール、参照先、仮定の組である。
両方の木で同じ質問を判定し、答えを比べる。

自クレート内の質問は次のとおり。

- 利用元は、両方の木にあるモジュール。
- 参照先は、両方の木にあるモジュール自身と、そのモジュールに定義された項目のうち、パスと定義の種類が両方の木で一致するもの。
  定義の一覧は `effective` が使うものと同じ。利用元と定義元が同じ組は除く。
- 仮定は「なし」に加えて、次のものを別の質問として足す。仮定を組み合わせた質問は作らない。
  - `implement`、`construct`: `effective` が利用の種類の内訳を付ける定義（トレイト、構造体、共用体、列挙型とバリアント）。
  - `deep`: 定義元の真の祖先が、どちらかの木で `incoming(deep)` を宣言している場合。

外部パスの質問は次のとおり。外部パスの判定は利用元とパスの文字列だけで決まるので、片方の木にしか現れないパスも両方で判定できる。

- 利用元は、両方の木にあるモジュール。
- 参照先は、次のものを **両方の木から集めた和集合**。
  - 規則の対象に書いた具体的な外部パス（`*` を含まないもの）と、その配下の任意の名前を表す仮想的なパス。
  - 実際の参照が指す外部パス。
  - どちらかの木に外部パスの既定がある場合は、規則にも参照にも現れないクレートを表す `::*` とその配下。
- 仮定は「なし」だけ。

`effective` は外部パスを規則の書き方でまとめるが、`diff` はまとめずにパスごとに比べる。
まとめ方が変わっただけの変更を差として報告しないためである。

### 答えの強さ

質問の答えを、次の4段階の強さに分ける。

| 強さ | 条件 |
|---|---|
| 3 forbidden | どれかの検査を `forbid` が禁止した |
| 2 denied | どれかの検査が禁止した（`forbid` 以外） |
| 1 excused | どの検査も禁止しないが、`expect` を全て外すと禁止になる |
| 0 free | 上のどれでもない（許可、制約なし） |

- 強さが下がった質問を「緩んだ」、上がった質問を「強まった」とする。
- 明示的な許可と制約なしは区別しない。`check` の結果が同じであるため。
- 方向ごとの内訳（`outgoing(fn)` など）は、区分には使わず原因の表示にだけ使う。
  2つの検査が禁止していた質問で片方の禁止だけを消した場合、強さは変わらないので報告しない。
- 仮定つきの質問は、同じ利用元と参照先の「仮定なし」の質問と強さの変化が同じなら報告しない。

### 経路の制約

直接の判定とは別に、次の2つを比べる。

- `deny_transitive`: 両方の木にあるモジュールの組ごとに、該当する `deny_transitive` の規則があるか（`EffectivePair::transitive` が空でないか）を比べる。
  あった組でなくなれば緩んだ、逆は強まった。
- `acyclic`: 両方の木にあるモジュールごとに、`acyclic` の宣言の有無と `depth` を比べる。
  宣言がなくなれば緩んだ、加われば強まった。`depth` だけが変わった場合は、どちらとも判定せず「変わった」として報告する
  （まとめる単位が変わると、見つかる循環が増えることも減ることもあるため）。

### 片方にしかないモジュール

片方の木にしかないモジュールは、利用元としても定義元としても比べない。
「増えたモジュール」「消えたモジュール」として名前を列挙する。緩みには数えない。
改名と移動は、消えたモジュールと増えたモジュールとして現れる。対応付けはしない。

片方の木にしかない定義（モジュール以外）は列挙しない。

## base の指定

`--base-dir` と `--base` のどちらか1つを必須とする。両方の指定はエラー。現在側は常に作業ツリー（コミットしていない変更を含む）である。

### --base-dir <PATH>

base のソースツリーを指定する。`PATH` は、現在側でコマンドを実行するカレントディレクトリに対応する base 側のディレクトリである。
git を使わないので、ほかの VCS や、CI で base を別の場所にチェックアウトする構成で使える。

- Cargo の対象の選択（`-p`、`--lib`、`--bin`、`--features` など）は、両側に同じものを適用する。
  base 側は `PATH` をカレントディレクトリとして `cargo metadata` を実行する。
- `--manifest-path` は相対パスだけを受け付け、base 側では `PATH` から解決する。絶対パスとの併用はエラー。

### --base <REV>

git のリビジョンを指定する。`--base-dir` の糖衣である。

- `REV` と `HEAD` の merge-base を求め、そのコミットを base とする。
  base ブランチの先端と比べると、分岐後に base ブランチで強まった制約が「緩んだ」と報告されるためである。
  GitHub Actions の `pull_request` イベントのマージコミットでは、merge-base は base ブランチの先端に一致する。
- merge-base のツリーを一時ディレクトリに取り出し、リポジトリのルートからカレントディレクトリまでの相対パスをたどった先を `--base-dir` として扱う。
  一時ディレクトリは終了時に消す。
- 取り出しはリポジトリの状態（index、`HEAD`、作業ツリー、worktree の記録）を変えない方法で行う。
  例えば一時的な index ファイルに `git read-tree` し、`git checkout-index --prefix` で展開する。方法は実装者が選んでよい。
- submodule の中身は取り出さない。
- `REV` を解決できない、merge-base がない（浅いクローンなど）場合はエラーで、`fetch-depth` を増やすか `--base-dir` を使うよう案内する。

### 両側の解析

- 両側とも、実行中の版の解析と判定を使う。保存した判定結果のファイルは受け取らない。
- cfg は `graph` と同じく `rustc --print cfg` と feature から求め、両側に同じ `--target` を使う。1回の実行で比べる構成は1つ。
  複数の構成を比べる場合は、`--target` と `--features` を変えて複数回実行する。
- 外部クレート名は、両側それぞれで `graph` と同じ方法で解決する。解決の方法が両側で異なった場合
  （片方だけ宣言した依存の名前に落ちた場合）は、その旨を標準エラーに出力する。
- どちらかの宣言が無効（`Analysis::valid == false`）なら比べない。どちら側かを示して宣言エラーを標準エラーに出力し、終了コード 2。
- base 側に対象のパッケージやターゲットがない場合は、比べる相手がない旨を表示して終了コード 0。
- base 側に `architecture!` が1つもない場合は、制約のない木として普通に比べる。

## 引数

| オプション | 意味 |
|---|---|
| `--base <REV>` | base の git リビジョン。merge-base と比べる |
| `--base-dir <PATH>` | base のソースツリー |
| `--format <text\|json\|markdown\|github>` | 既定は `text` |
| `-o, --output <FILE>` | 標準出力の代わりにファイルへ書く |
| `--fail-on-loosened` | 緩んだものが1つでもあれば終了コード 3 |
| Cargo の対象 | `graph` と同じ（`--manifest-path`、`-p`、`--lib`、`--bin`、`--features`、`--all-features`、`--no-default-features`、`--target`） |

## 原因のまとめ方

1つの宣言の変更で多くの質問の答えが変わるので、変化は原因ごとにまとめて報告する。

緩んだ質問の原因は、次の2つの組である。

- base 側で禁止した規則（強さ 1 の excused から下がった場合は、その `expect`）。複数の検査が禁止していた場合は、[検査の順序](../docs/ja/judgment.md#検査の順序)で最初のもの。
- 現在側で同じ方向の検査を決めた規則。許可した規則か、`expect` か、なければ「規則なし」。

規則は、宣言元、`RuleInfo::declaration` の文字列、位置で識別する。`for(...)` が複数のモジュールに展開した規則は、位置が同じなら1つの原因にまとめる。
強まった質問は、base 側と現在側を入れ替えて同じようにまとめる。
`deny_transitive` と `acyclic` の変化は、なくなった（加わった）規則ごとにまとめる。

原因ごとに、現在側のソースの位置を1つ決める。CI の注釈と表示の見出しに使う。次の順で最初に決まるものを使う。

1. 現在側の規則の位置。
2. base 側の規則と宣言元・操作・方向が同じ現在側の規則のうち、base 側の行に最も近いものの位置（規則を書き換えた場合に、その行を指すため）。
3. base 側の規則を書いたモジュールにある、現在側の `architecture!` の節の位置（`Block::location`）。複数あれば最初のもの。
4. base 側の規則と同じ相対パスのファイルが現在側にあれば、そのファイルと base 側の行番号（近似）。
5. 位置なし。

## 出力（text）

```text
Compared with base 1a2b3c4 (merge base of origin/main and HEAD)
Target: x86_64-unknown-linux-gnu, features: default

Loosened: 2 causes, 97 module pairs, 780 questions

src/widgets/mod.rs:8
  was: outgoing deny(crate::stores, ::web_sys)   base:src/widgets/mod.rs:8
  now: no rule
  denied -> free: 94 questions in 94 pairs
    crate::widgets::editor -> ::web_sys
    crate::widgets::panel -> ::web_sys
    ... 92 more

src/stores/mod.rs:3
  was: incoming(inherent, fn) allow_only(crate::app)   base:src/stores/mod.rs:3
  now: no rule
  denied -> free: 686 questions in 3 pairs
    crate::widgets::editor -> crate::stores::load (fn)
    ... 685 more

Tightened: 1 cause, 12 module pairs, 40 questions
  src/domain/mod.rs:5   outgoing forbid(crate::ui)

Changed: 1
  src/app/mod.rs:2   acyclic() -> acyclic(depth = 1) at crate::app

Modules added: 2
  crate::widgets::toolbar
  crate::widgets::toolbar::button
Modules removed: 0
```

- 1行目は base の説明。`--base` ではコミットと merge-base であること、`--base-dir` ではそのパス。2行目は比べた構成。
- 緩んだ原因は、質問の数が多い順に並べる。原因ごとに、現在側の位置、base 側の規則と位置（`base:` を付ける）、現在側の規則、
  強さの変化ごとの件数、質問の例を出す。例は原因ごとに5件までとし、残りは件数だけを出す。全件は JSON で出す。
- 仮定つきの質問は `(as construct)` のように示す。
- 強まった原因は1行ずつ、件数の合計と位置、現在側の規則だけを出す。
- 差がなければ `No change in constraints.` と、増えた・消えたモジュールだけを出す。

文言は英語でそろえる。上の例の字下げや桁はおおよそでよい。

## 出力（markdown）

text と同じ内容を、PR のコメントやジョブの要約（`$GITHUB_STEP_SUMMARY`）に貼れる Markdown で出す。
緩んだ原因は表（位置、base 側の規則、現在側の規則、組の数、質問の数）にまとめ、質問の例は原因ごとの `<details>` に入れる。
緩んだものがない場合も、1行の結果を出す。

## 出力（github）

GitHub Actions のワークフローコマンドを出す。その後に text と同じ内容を続ける。

```text
::warning file=src/widgets/mod.rs,line=8,title=import-guard: constraint loosened::outgoing deny(crate::stores, ::web_sys) no longer denies 94 questions in 94 pairs, such as crate::widgets::editor -> ::web_sys
```

- 緩んだ原因ごとに `::warning` を1つ出す。位置のない原因は `file` と `line` を省く。
- 注釈は10件までとし、超えた分は位置のない1件にまとめる（GitHub が1ステップで表示する注釈の数に上限があるため。公式の文書に値はなく、10件はコミュニティで報告されている値である）。
- `depth` だけが変わった `acyclic` は `::notice` で出す。強まったものと、増えた・消えたモジュールは注釈にしない。
- メッセージ中の `%`、改行、`file` などの値の `:` と `,` は、ワークフローコマンドの規則でエスケープする。

## JSON

`--format json` は `Diff`（下記）をそのまま JSON にする。規則は `explain` の JSON と同じく
`{"id", "owner", "declaration", "location", "reason"}` に展開し、base 側か現在側かを区別できるようにする。
比べた構成（ターゲット、feature）、base の説明、JSON の形式の版を先頭に入れる。質問は例に絞らず全件を入れる。

## ライブラリ側

比較は `import-guard-build` で行い、CLI は base の用意と表示だけを行う。判定ロジックを CLI に複製しない。

```rust
/// base と head はそれぞれ inspect の結果。どちらかが無効なら Err。
pub fn diff(base: &Analysis, head: &Analysis) -> Result<Diff, DiffError>;

pub struct Diff {
    pub loosened: Vec<Cause>,
    pub tightened: Vec<Cause>,
    pub changed: Vec<Reshaped>,          // depth だけが変わった acyclic
    pub added_modules: Vec<String>,
    pub removed_modules: Vec<String>,
}
pub struct Cause {
    pub base: Option<usize>,             // base.rules の添字
    pub head: Option<usize>,             // head.rules の添字
    pub subject: Subject,                // Direct、Transitive、Acyclic
    pub changes: Vec<Change>,
}
pub struct Change {
    pub source: String,
    pub target: String,                  // 定義のパス、モジュール、外部パス
    pub module: Option<String>,          // 定義元。外部パスは None
    pub kind: Option<Kind>,
    pub assume: Option<Scope>,
    pub before: Strength,
    pub after: Strength,
}
pub enum Strength { Free, Excused, Denied, Forbidden }
```

型の細部は実装者が調整してよい。条件は次のとおり。

- 質問の答えは `evaluate::verdict` など `check` と `explain` が使う判定関数で求め、別実装にしない。
  自クレート内の質問の強さが、同じ質問に対する `Analysis::explain` の `decision`・`without_expects` と一致すること。
- 原因の位置を決める処理（「原因のまとめ方」の 1〜5）は表示の都合なので、CLI 側に置いてよい。

## 終了コード

| 値 | 場合 |
|---|---|
| 0 | 比べられた。緩んだものがあっても、`--fail-on-loosened` がなければ 0 |
| 1 | 対象を解決できない（`cargo metadata` の失敗、`--base` の解決や取り出しの失敗） |
| 2 | 引数の誤り、どちらかの宣言が無効 |
| 3 | `--fail-on-loosened` を付けていて、緩んだものがある |

1 と 2 は `graph`・`explain` と同じ意味である。差の有無を 1 にすると解決の失敗と区別できないので、3 を使う。

## ドキュメント

`docs/cli-diff.md` と `docs/ja/cli-diff.md` を足し、`docs/README.md` と `docs/ja/README.md` の CLI の表に加える。`HELP` にも `diff` を足す。
記事には、GitHub Actions での使い方の例（`fetch-depth: 0` と `--base`、2回チェックアウトして `--base-dir` を使う形、
`--format markdown` をジョブの要約に書く形）と、下の限界を書く。

## 限界（記事に書く）

- 検出の範囲は `check` と同じ。再公開やマクロの引数を経由する参照のように `check` が検出できないものは、この機能でも検出しない。
- 宣言の外の変更は見ない。build.rs の `check_strict` を `check` に変える、CI の引数から `--strict` を外す、警告の設定を変える、などは報告しない。
- 既存のモジュールを緩める代わりに、緩い宣言を持つモジュールを新しく足す変更は、「増えたモジュール」にしか現れない。
- 改名・移動したモジュールは、消えたモジュールと増えたモジュールになり、判定は比べない。
- 1回の実行で比べるのは、1つのクレートの1つの構成である。cfg で切り替わる宣言は、その構成で有効なものだけを比べる。
- 外部パスは、規則と参照に現れたパスだけを比べる。

## 範囲外（今回は実装しない）

- `--workspace` と、複数のパッケージの指定。
- 複数の構成（ターゲット、feature）を1回で比べて結果をまとめること。
- 保存した判定結果のファイルとの比較、結果をリポジトリにコミットして比べる方式。
- merge-base を取らずに、指定したリビジョンそのものと比べるオプション。
- 改名・移動したモジュールの対応付け。
- 増えたモジュールの判定を、親のモジュールの base での判定と比べること。
- 意図した緩みを承認して警告を消す仕組み。

## 受け入れ条件

比較そのものは `import-guard-build/tests/diff.rs` に、base と現在の2つのフィクスチャの組で確認する。

Issue #6 で試した変更:

- `deny` のグループから外部パスを1つ消す: その外部パスへの質問が denied から free に緩む。原因は base 側のその `deny`。
- `for(**::x)` を `for(*::x)` にする: 選ばれなくなったモジュールの質問だけが緩む。
- `incoming(inherent, fn)` から `fn` を消す: 関数の定義への質問だけが緩む。同じ組のほかの定義は報告しない。
- `incoming` の `allow_only` に対象を足す: 足したモジュールからの質問が緩む。
- `deny(X)` を `deny(exact(X))` にする: `X` の配下への質問が緩み、`X` 自身への質問は変わらない。
- 子のモジュールに `outgoing { default(allow); }` を足す: 子からの質問が緩む。外部パスも比べられ、増えた・消えたものとして扱われない。
- `architecture!` に成り立たない `#[cfg(...)]` を付ける: その宣言が禁止していた質問が緩む。位置は「原因のまとめ方」の 4 で決まる。
- 宣言のないトップレベルのモジュールを足す: 緩んだものはなく、増えたモジュールに出る。

強さと経路の制約:

- `expect` を足して違反を許す: denied から excused に緩む。その `expect` を `allow` に変えると excused から free に緩む。
- `forbid` を `deny` に変える: forbidden から denied に緩む。
- `deny_transitive` を消す: 該当する組が緩んだものとして出る。
- `acyclic()` を消す: 緩んだものとして出る。`acyclic()` を `acyclic(depth = 1)` に変える: 「変わった」に出て、緩んだものには数えない。
- `deny` を消して同じ範囲を禁止する `allow_only` にまとめる: 差がない。
- 2つの検査が禁止していた質問で片方の規則だけを消す: 差がない。
- 規則を足して禁止を増やす: 強まったものだけが出る。`--fail-on-loosened` でも終了コード 0。
- `construct` だけを禁止する規則を消す: `(as construct)` の質問が緩む。仮定なしの質問は報告しない。
- モジュールを改名する: 消えたモジュールと増えたモジュールに出る。
- 全フィクスチャで、自クレート内の質問の強さが `Analysis::explain` の結果と一致する。
- 同じ木どうしを比べると差がない（全フィクスチャで確認する）。

CLI は `cargo-import-guard/tests/cli.rs` に追加する。

- `--base-dir` で、上の1件について text、json、markdown、github の出力を確認する。
- `--base`: テスト内で一時的な git リポジトリを作る。
  - 分岐後に base ブランチで制約を強めた場合、その差を緩んだものとして報告しない（merge-base と比べている）。
  - コミットしていない変更が現在側に反映される。
  - 実行の前後で `git status --porcelain` と `git worktree list` の出力が変わらない。
  - 存在しないリビジョンは終了コード 1。
- `--base` と `--base-dir` の両方、どちらもなし、絶対パスの `--manifest-path` は終了コード 2。
- base 側の宣言が無効なら終了コード 2 で、base 側であることが分かる。
- `--fail-on-loosened` は、緩んだものがあれば 3、なければ 0。
- `--format github` で、注釈が10件を超える場合に1件にまとまる。

実測（記事に結果を書く）:

- redmine-tui で `diff` を実行し、解析2回と比較にかかる時間と、Issue #6 の8つの変更での件数を記録する。
  件数は Issue の表と数え方が違う（内訳ごとではなく質問ごと、外部パスはまとめない）ので、一致しなくてよい。

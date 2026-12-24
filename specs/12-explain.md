# 12 cargo import-guard explain

## 目的

規則が増えると、ある参照がなぜ許可・禁止されるのかを優先順位の知識なしに追えなくなる。
利用元と参照先を指定して、判定の過程を表示するコマンドを追加する。

```sh
cargo import-guard explain --from crate::widgets::editor --to crate::stores::Store
```

## 引数

| オプション | 意味 |
|---|---|
| `--from <MODULE>` | 利用元モジュール（必須）。存在しなければエラー（終了コード 2）。候補として近い名前を示してよい |
| `--to <PATH>` | 参照先（必須）。`crate::` で始まるローカルのパスか、`::` で始まる外部パス |
| `--as <分類>` | 利用の種類・`deep` を仮定する。`implement`、`construct`、`deep`。複数指定可 |
| `--format <text\|json>` | 既定は `text` |
| Cargo の対象 | `graph` と同じ（`--manifest-path`、`-p`、`--lib`、`--bin`、`--features`、`--all-features`、`--no-default-features`、`--target`） |

`--to` の解釈:

1. 現在の構成の定義に一致すれば、その定義（定義元モジュールと種類が決まる）。
2. モジュールに一致すれば、そのモジュール自身への参照（種類なし）。
3. どちらでもないローカルのパスは、パスを含む最も内側のモジュールにある種類なしの定義とみなし、出力に「定義が見つからないため、パスだけで判定した」と注記する。
4. 外部パスは外部パスとして扱う（`outgoing` だけを調べる）。

`--as deep` は、参照先の定義元モジュールを名指ししたパスで書いたと仮定する（`named` に定義元モジュールとその祖先を入れる）。

利用元と定義元が同じモジュールなら「同一モジュール内の参照は検査しない」と表示して終わる。

## 出力（text）

```text
Decision: DENY

Source: crate::widgets::editor
Target: crate::stores::Store (struct, defined in crate::stores)

outgoing: DENY
  crate::widgets::editor
    no matching rule
  crate::widgets (src/widgets/mod.rs)
    allow_only(crate::stores, crate::domain)   matched      src/widgets/mod.rs:10
    deny(crate::stores::Store)                 matched, more specific   src/widgets/mod.rs:12
    => denied by deny(crate::stores::Store) at src/widgets/mod.rs:12
       reason: 状態の変更は Request を経由する

incoming: unconstrained
  crate::stores
    no rules

incoming(struct): unconstrained
  crate::stores
    no rules
```

- 1行目は総合の結果。どれかの検査が禁止なら `DENY`、禁止がなく許可が1つ以上あれば `ALLOW`、どれも判定しなければ `UNCONSTRAINED`。
- 検査は 06〜08・11 の判定フローの順に、その参照に該当するものをすべて並べる。
- 検査ごとに、たどった階層を子から親の順に並べる。各階層で:
  - 一致した `forbid`（一致すれば、どの階層にあっても最終結果は禁止）。
  - 一致した `allow`・`allow_only`・`expect`・`deny` と、採用・不採用の理由（`more specific`、`lifted by allow(...)` など）。
  - 明示的な規則で決まらず既定で決まった場合は、その既定。
  - 部分木の除外で適用しなかった階層は `skipped: reference stays inside this module's subtree`。
  - `incoming(deep)` で deep でないために飛ばした階層は `skipped: not a deep reference for this module`。
  - 判定が決まった階層より上は、`forbid` だけを調べたことが分かるように表示する（`forbid` がなければ省略してよい）。
- 判定した規則には位置と `reason` を出す。
- `expect` で許可された場合は、それを外すと禁止になるか（充足するか）も出す。
- 該当する `deny_transitive` があれば、最後に「直接の判定とは別に、到達を禁止する規則がある」として列挙する。`acyclic` は列挙しない。

文言は英語でそろえる（既存の診断と同じ）。上の例の字下げや桁はおおよそでよいが、階層・規則・結果・位置が1行ずつ読めること。

## ライブラリ側

判定の過程は `import-guard-build` で作り、CLI は表示だけを行う。判定ロジックを CLI に複製しない。

```rust
impl Analysis {
    pub fn explain(&self, query: &Query) -> Result<Explanation, String>;
}

pub struct Query { pub source: String, pub target: String, pub assume: Vec<Scope> }

pub struct Explanation {
    pub source: String,
    pub item: String,
    pub module: Option<String>,       // 外部パスは None
    pub kind: Option<Kind>,
    pub guessed: bool,                // 上の「解釈」3 の場合
    pub decision: Verdict,
    pub checks: Vec<CheckTrace>,
    pub transitive: Vec<usize>,
}
pub struct CheckTrace { pub direction: Direction, pub verdict: Verdict, pub layers: Vec<LayerTrace> }
pub struct LayerTrace { pub owner: String, pub skipped: Option<Skip>, pub rules: Vec<RuleTrace>, pub outcome: Option<Verdict> }
pub struct RuleTrace { pub rule: usize, pub target: Option<Target>, pub effect: Effect }
pub enum Effect { Decided, Overridden { by: usize }, Lifted { by: usize }, MatchedOnly, DefaultUsed }
```

型の細部は実装者が調整してよい。条件は次の2つ。

- `evaluate::verdict` と `Layer::decide`・`Layer::forbid` が実際に使う判定と、`explain` の結果が必ず一致すること。
  判定関数に追跡用の出力を足す形にし、別実装にしない。
- 宣言が無効（`Analysis::valid == false`）なら `Err` を返す。CLI は宣言エラーを表示して終了コード 2。

## JSON

`--format json` は `Explanation` をそのまま JSON にする。規則は id に加えて `declaration`、`location`、`reason` を展開して入れる。

## 終了コード

問い合わせなので、結果が `DENY` でも 0。引数の誤り・存在しない `--from`・無効な宣言は 2。

## README

「規則と依存を可視化する」の後に節を足す。`HELP` にも `explain` を足す。

## 受け入れ条件

`cargo-import-guard/tests/cli.rs` に追加する。

- 上の例に相当するフィクスチャで、`Decision: DENY`、判定した規則の位置、`reason` が出る。
- 親の `deny` を子の `allow` が解除する参照で、子の階層で決まったことと `ALLOW` が出る。
- `forbid` が祖先にある参照で、子の `allow` があっても `DENY` になり、`forbid` の階層が示される。
- 既定（`allow_only` の対象外）で禁止された参照で、既定で決まったことが分かる。
- 規則のない組で `UNCONSTRAINED`。
- `--to ::std::fs::read` で `outgoing` だけが表示される。
- `--to crate::domain::internal::User --as deep` で `incoming(deep)` の検査が表示される。`--as` なしでは表示されない。
- 存在しない `--from` は終了コード 2。存在しない `--to` は注記付きで判定される。
- `explain` の総合結果が、同じ参照を実際にコードに書いたときの `check` の結果と一致することを、既存フィクスチャの参照を使って確認する（全参照について `Reference::checks` と `explain` の `checks` を比べるテストを `import-guard-build` 側に1つ置く）。

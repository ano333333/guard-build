[English](../cli-check.md)

# cargo import-guard check

build.rs の `check` の代わりに、Cargo の rustc 呼び出しに割り込んで検査します。
build.rs やビルド依存の import-guard-build は不要です（通常の依存の import-guard は宣言マクロに必要です）。

```sh
cargo install --path cargo-import-guard
cargo import-guard check                       # cargo check と同時に検査
cargo import-guard check --strict              # 警告もエラーにする（check_strict 相当）
cargo import-guard check -- --workspace --features native
cargo import-guard check -p app --release --offline
```

`--strict` と `-h` 以外の引数（`--` の後は全て）はそのまま `cargo check` に渡します。
`--manifest-path`、`-p`、`--workspace`、`--features`、`--all-features`、`--no-default-features`、
`--target`、`--release`、`--profile`、`--offline`、`--locked`、`--frozen`、`--message-format` などが使えます。
終了コードは `cargo check` のものです。

`cargo check` を `RUSTC_WORKSPACE_WRAPPER` に自身を指定して実行し、ワークスペースのメンバーをコンパイルする
rustc 呼び出しを受け取ります。各呼び出しでは次のように動きます。

- 解析するのはワークスペースのメンバーのライブラリとバイナリだけです。`--test` のテストハーネス、
  examples、benches、結合テスト、ビルドスクリプト、proc-macro クレート、`-vV` や `--print` などの問い合わせは
  引数と入出力を変えずに rustc を実行するだけです。build.rs の `check` と同じく test は除外します。
- まず本物の rustc を同じ引数で実行します。コンパイルに失敗したら解析せず、その終了コードで終わります。
- 成功したら、コマンドラインの入力ファイル、`--crate-name`、`--crate-type`、`--cfg`（`feature="..."` を含む）、
  `--extern`、`--target`、`-C opt-level` などから解析の入力を決めます。ターゲットの cfg は同じオプションで
  `rustc --print cfg` を実行して求めるため、`--release` での `debug_assertions` の有無も反映します。
  応答ファイル（`@path`）も読みます。
- 違反は rustc と同じ JSON 形式の `error`、警告は `warning`（`--strict` では `error`）として出力します。
  Cargo が通常のコンパイラの診断と同じく表示・集計し、エディタは `spans` の位置に移動できます。
  `code.code` は `import_guard::outgoing` や `import_guard::unused_allow` のような診断の種類です。
  主スパンは診断の主位置（違反では参照）の行と列で、`byte_start` と `byte_end` はファイルを読んで求めます（読めなければ 0）。
  規則の位置と経路の各段は、`children` に `level: "note"` とスパン付きで入ります。
  規則の理由（`reason = "..."`）は、`children` に `level: "note"`、`message: "reason: ..."` でスパンなしで入り、
  表示では `= reason: ...` の行になります。表示は次の形です。

  ```text
  error[import_guard::outgoing]: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores)
    --> src/widgets/editor.rs:24:5
     = note: rule defined at src/widgets/mod.rs:8:9
     = reason: UIからの状態変更はRequestを経由すること
  ```

  解析自体の失敗（ターゲットの cfg を読めない、解析中の panic）は `code` のない `error: import-guard: ...` です。
  違反があればその rustc 呼び出しを失敗させるので、`cargo check` も失敗します。
- 宣言のないクレートは正常なメンバーとして扱い、`no_declarations` を報告しません。
  クレートのディレクトリ以下のどの `.rs` にも `architecture` という文字列がなければ解析を省きます（1クレートあたり 1 ms 未満）。

`IMPORT_GUARD_TIMINGS=1` を付けると、クレートごとの解析時間を出力します。

## キャッシュと再実行

- Cargo は更新のないクレートで rustc を呼び直さず、保存した診断を再表示します。
  警告は2回目以降の `cargo import-guard check` でも表示されます。
  違反のあるクレートはコンパイル失敗として扱われるため、変更がなくても毎回検査し直します。
- ソースを変更すると、そのクレートを再コンパイルして検査し直します。
- `--strict` の有無と import-guard の実行ファイル（版と更新時刻）は、rustc が書く dep-info に
  `env!` と同じ環境変数の依存として追記します。Cargo はこれを比較するため、`--strict` を付け外ししたときや
  import-guard を更新したときは自動で検査し直します。
- Cargo はワークスペースラッパーのパスをメンバーの成果物のハッシュに含めます。
  そのため `cargo import-guard check` の成果物は通常の `cargo check` や `cargo build`、`cargo clippy` とは別に保存され、
  互いに再コンパイルを起こしません（依存クレートの成果物は共有します）。初回はメンバーを別にコンパイルします。

## 限界

- `cargo check` だけを実行します。`cargo build` や `cargo test` では検査しません。
- `cargo clippy` も `RUSTC_WORKSPACE_WRAPPER` を使うため、clippy と同時には実行できません。
  既に `RUSTC_WORKSPACE_WRAPPER` が設定されている場合は警告して置き換えます。
- `RUSTC_WRAPPER`（sccache など）は外側で import-guard を rustc として呼び出します。
  sccache がキャッシュから結果を返すと検査も診断も再現されないことがあるため、併用は避けてください。
- rust-analyzer の保存時チェックは通常の `cargo check` なので検査しません。
  `rust-analyzer.check.overrideCommand` に `["cargo", "import-guard", "check", "--message-format=json"]` を指定すると検査できます。
- 解析は rustc の入力を使いますが、読み込み方は build.rs の `check` と同じです（ルートのディレクトリ以下を
  Edition 2024 の単一クレートとして読み込み、外部クレートやマクロ展開は読み込みません）。
  コマンドラインの `--edition` は解析に使いません。
- 動作を確認したのは Linux です。Windows では rustc を子プロセスとして実行し、終了コードを引き継ぎます。

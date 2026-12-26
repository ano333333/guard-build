[English](CONTRIBUTING.md)

# import-guard への貢献

## ワークスペースの構成

| パス | クレート | 内容 |
|---|---|---|
| `src/` | import-guard | 宣言マクロ `architecture!`。`#![no_std]` で、何にも展開しません |
| `import-guard-build/` | import-guard-build | 解析と判定のライブラリ。build.rs から呼ぶ `check` と、`analyze`、`inspect` を公開します |
| `cargo-import-guard/` | cargo-import-guard | CLI。`check`、`graph`、`explain`、`diff` のサブコマンドがあります |
| `demo/` | guard-demo | build.rs 方式の導入例 |
| `docs/`、`docs/ja/` | | 利用者向けのドキュメント（英語と日本語） |
| `specs/` | | 過去の実装仕様 |

import-guard-build は rust-analyzer のクレート（`ra_ap_*`）で検査対象のクレートを読み込みます。版は `import-guard-build/Cargo.toml` で固定しています。
参照を読み取るのは `extract.rs`、宣言のパースは `policy.rs`、判定は `evaluate.rs` です。多くのファイルは、冒頭のコメントで役割を説明しています。

## 開発環境

`flake.nix` の開発シェルが `rustc`、`cargo`、`rustfmt`、`clippy` を用意します。

```sh
nix develop
```

シェルに入らずに1つのコマンドを実行するには `nix develop -c` を付けます。

## テストと Clippy

変更を出す前に、次の2つを通してください。

```sh
nix develop -c cargo test --workspace
nix develop -c cargo clippy --workspace --all-targets -- -D warnings
```

`cargo test --workspace` は `demo` もビルドするので、build.rs 方式の検査も実行します。

## フィクスチャとスナップショット

振る舞いは、フィクスチャとスナップショットで確認します。

- フィクスチャは `import-guard-build/tests/<名前>/lib.rs` をルートにした小さなクレートです。
- `import-guard-build/tests/snapshots.rs` は、全てのフィクスチャを `inspect` に通し、結果を `import-guard-build/tests/snapshots/` と比べます。
  スナップショットは1つのケースに2つあります。`<ケース>.structured` は判定、`<ケース>.messages` はエラーと警告の文字列です。
- cfg や外部クレート名で結果が変わるフィクスチャは、`import-guard-build/tests/common/mod.rs` の `VARIANTS` に変種を足します。
  どのフィクスチャも、既定の構成で1回は実行します。

フィクスチャを足すか振る舞いを変えたら、スナップショットを作り直します。

```sh
nix develop -c env INSTA_UPDATE=always cargo test -p import-guard-build --test snapshots
```

作り直した後は `git diff` で差分を1件ずつ確認してください。意図しない変化は実装の誤りです。

ほかのテストは次の場所にあります。

| 確認する内容 | 場所 |
|---|---|
| 宣言のパースの受理と拒否 | `import-guard-build/src/policy.rs` の単体テスト（`parse(body)` ヘルパー） |
| 宣言の解決のエラー | `import-guard-build/src/declare.rs` の単体テスト（`raw(owner, body)` ヘルパー） |
| 特定の機能の判定 | `import-guard-build/tests/<名前>.rs`（多くは同名のフィクスチャを使います） |
| CLI | `cargo-import-guard/tests/cli.rs`（実際のバイナリを、一時的に作った Cargo パッケージに対して実行します） |
| ドキュメント | `import-guard-build/tests/docs.rs`（下記） |

## 守る約束事

- 診断は文字列ではなく `import_guard_build::Diagnostic` の値で作ります。`Diagnostic` は種類（`code`）、位置を含まない本文、`Location`（行と列）、規則、補足を持ちます。
  文字列にするのは出力の直前で、`display_lines` を通します。`display_lines` は同じ文字列を1回だけ出力します。
- 規則の位置は `policy.rs` の `Origin::locate(span)` で求めます。規則の位置は `architecture!` の呼び出し位置ではなく、操作名のトークンです。
  既に読み進めたトークンについてのパースエラーは、そのトークンの span を使います。`input.error` は次のトークンを指します。
- `check` と `explain` は `evaluate.rs` の同じ関数で判定します。`explain` は、その関数が判定しながら記録した過程（`LayerTrace`）を表示します。
  判定を変えるときは、`explain` 用に別の判定を書かず、この記録を更新してください。
  `diff` も、木ごと・質問ごとにこの関数を呼びます。
- 新しい書き方は、cargo-import-guard の `graph` と `check` が表示し、絞り込めるところまで実装します。

## ドキュメント

ドキュメントは英語と日本語の2つがあります。片方を変えたら、もう片方も同じ変更をしてください。

| 英語 | 日本語 |
|---|---|
| `README.md` | `README.ja.md` |
| `CONTRIBUTING.md` | `CONTRIBUTING.ja.md` |
| `docs/<名前>.md` | `docs/ja/<名前>.md` |

- 書き方ごとの仕様は `docs/` の記事に書きます。README には代表的な例と記事へのリンクだけを置きます。
- 用語は [docs/ja/README.md](docs/ja/README.md#用語) の表に従います。
- 宣言の例とコマンドの例は、実際のツールの挙動と一致させます。

`import-guard-build/tests/docs.rs` は次のことを確認します。

- `README*.md`、`CONTRIBUTING*.md`、`docs/` の相対リンクが、存在するファイルと見出しを指している。
- `docs/` と `docs/ja/` に同じ名前の記事がある。
- ドキュメントの中の `architecture!` の宣言が、宣言エラーにならない。
- 記事とその対になる記事で、見出しと、コードブロック、表の行、箇条書きの項目の数が同じである。

`import-guard-build/tests/siblings.rs` は、README と `docs/for.md` の兄弟モジュールの例が、`siblings` フィクスチャの宣言と実際の出力に一致することを確認します。
`cargo-import-guard/tests/cli.rs` は、`docs/cli-explain.md` の出力例が実際の出力と一致することを確認します。

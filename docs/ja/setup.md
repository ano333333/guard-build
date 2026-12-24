[English](../setup.md)

# 導入の方式とビルド時間

## 宣言マクロを追加する

検査するクレートの通常の依存に import-guard を追加します。`architecture!` マクロはこのクレートにあります。
各モジュールに宣言を書きます（[宣言の書き方](architecture.md)）。

## 2つの方式

検査を実行する方式は2つあります。宣言の書き方と判定は同じです。

| 方式 | 準備 | 検査のタイミング |
|---|---|---|
| build.rs | ビルド依存に import-guard-build を追加し、build.rs から `check` を呼ぶ | `cargo build`、`cargo check`、`cargo test` など、build.rs が動くたび |
| CLI | `cargo install --path cargo-import-guard` を1回実行する。build.rs とビルド依存は不要 | `cargo import-guard check` を実行したとき（[`cargo import-guard check`](cli-check.md)） |

build.rs 方式は、import-guard-build が依存する rust-analyzer のクレート（`ra_ap_*`）を、検査するプロジェクトのビルド依存としてコンパイルします。
初回のビルドと、`cargo clean` や依存の更新の後のビルドがその分だけ長くなります。
これを避けたい場合は CLI 方式を使います。CLI 方式では `ra_ap_*` を導入時に1回コンパイルするだけで、プロジェクトのビルドには加わりません。

## build.rs 方式

通常の依存に import-guard、ビルド依存に import-guard-build を追加し、build.rs の main で次のように呼び出します。

```rust
import_guard_build::check("src/lib.rs");
```

- クレートルートごとに1回呼びます。バイナリなら `"src/main.rs"` を渡します。
- 違反と宣言エラーがあればビルドが失敗します。警告は Cargo 警告として表示します。警告もエラーにするには `check_strict` を使います（[警告と厳格な検査](lints.md)）。
- ルートの親ディレクトリ以下の Rust ファイルを単一のクレートとして読み込みます。専用の src ディレクトリにルートを置いてください（[解析範囲と限界](analysis.md)）。
- 導入例は [demo](../../demo/) にあります。

## CLI 方式

```sh
cargo install --path cargo-import-guard
cargo import-guard check
```

build.rs とビルド依存の import-guard-build は不要です。通常の依存の import-guard は宣言マクロに必要です。
使い方は [`cargo import-guard check`](cli-check.md) にあります。

## 実測値

このリポジトリの [demo](../../demo/)（39 行、宣言2つ）で測った結果です。数値は測定日と環境に依存します。目安として読んでください。

| 項目 | 中央値 | 3回の範囲 |
|---|---|---|
| build.rs 方式の初回ビルド（`cargo build -p guard-demo`、142 クレート） | 30.4 s | 29.7〜30.8 s |
| build.rs なしの初回ビルド（比較の基準、2 クレート） | 0.11 s | 0.11〜0.12 s |
| build.rs 方式の再ビルド（`demo/src/lib.rs` を1行変更） | 0.09 s | 0.09〜0.55 s |
| build.rs なしの再ビルド（同じ変更） | 0.05 s | 0.05〜0.21 s |
| CLI の導入（`cargo install --path cargo-import-guard`、release、141 クレート） | 47.4 s | 47.0〜54.4 s |
| CLI 方式の初回の検査（`cargo import-guard check -p guard-demo`） | 0.17 s | 0.15〜0.18 s |
| CLI 方式の検査（1行変更の後） | 0.08 s | 0.08〜0.09 s |
| 通常の `cargo check -p guard-demo`（初回 / 1行変更の後） | 0.12 s / 0.05 s | 0.11〜0.12 s / 0.05 s |

- build.rs 方式の初回ビルドは、基準より約 30 秒長くなります。この差はほぼ全て `ra_ap_*` とその依存のコンパイルです。
  `cargo build --timings` で見ると、時間のかかるクレートは `ra_ap_hir_ty`（10.6 s）、`ra_ap_hir_def`（6.3 s）、`ra_ap_hir`（2.6 s）、
  `syn`（2.3 s）、`ra_ap_ide_db`（2.0 s）で、demo の build.rs のコンパイルとリンクに 2.2 s かかります。
  `ra_ap_hir_def` → `ra_ap_hir_ty` → `ra_ap_hir` → `ra_ap_ide_db` → import-guard-build → build.rs は、この順に依存しています。
  Cargo は前のクレートのメタデータができた時点で次を始めるので一部は重なりますが、
  この列の最初の開始から最後の終了までが、30 秒のうち約 22 秒を占めました。コア数を変えた場合の時間は測っていません。
- 再ビルドでは、build.rs の再実行（解析を含む）は 0.02 s でした（`--timings` で1回測った値）。demo が小さいためで、解析時間はクレートの大きさに応じて増えます（下の参考値）。
- CLI 方式の検査は、通常の `cargo check` より 0.03〜0.05 s 長いだけでした。`IMPORT_GUARD_TIMINGS=1` が出力した解析時間は、
  demo が 14〜19 ms、同時に検査されるワークスペースのルートのクレート（import-guard、7 行）が 11〜16 ms です。
- 大きめのクレートの参考として、このリポジトリの import-guard-build 自身（19 ファイル、約 9,300 行、宣言なし）を
  `cargo import-guard check -p import-guard-build` で検査すると、解析時間は 93 ms（3回の範囲 90〜94 ms）、
  1行変更の後のコマンド全体は 0.24 s でした。`cargo import-guard graph --manifest-path import-guard-build/Cargo.toml --format json` は 0.17 s です。

測定の条件は次のとおりです。

| | |
|---|---|
| 測定日 | 2026-12-25 |
| CPU | AMD Ryzen 9 9900X（12 コア 24 スレッド）、メモリ 60 GB |
| OS | NixOS 26.05、Linux 6.18.33 |
| ツールチェーン | rustc 1.99.1、cargo 1.99.0（`nix develop` の開発シェル） |
| プロファイル | dev（`cargo build`）。build.rs とビルド依存は Cargo の既定どおり最適化なしです。このワークスペースは `[profile.dev] debug = 0` を設定しています。`cargo install` は release です |
| 回数 | 各項目3回。表の値は実時間（コマンドの開始から終了まで）の中央値です |
| 対象外 | 依存クレートのダウンロード（取得済みの状態で、`CARGO_NET_OFFLINE=true` を付けて測定）、`RUSTC_WRAPPER` などのキャッシュ |
| 他の負荷 | 測定中、無関係なプロセスが1コア強を使っていました |

## 測定の手順

リポジトリの作業用のコピーを2つ作って測ります。1つはそのまま、もう1つは `demo/build.rs` と `demo/Cargo.toml` の `[build-dependencies]` を削除したものです。
どのコマンドも `nix develop` の中で、コピーのルートで実行します。

```sh
# build.rs 方式（そのままのコピー）
rm -rf target && time cargo build -p guard-demo           # 初回ビルド
echo '// edit' >> demo/src/lib.rs && time cargo build -p guard-demo   # 再ビルド
rm -rf target && cargo build -p guard-demo --timings      # 内訳（target/cargo-timings/cargo-timing.html）

# CLI の導入（そのままのコピー）
rm -rf target && time cargo install --path cargo-import-guard --root /tmp/import-guard-root
export PATH=/tmp/import-guard-root/bin:$PATH

# 基準と CLI 方式（build.rs を外したコピー）
rm -rf target && time cargo build -p guard-demo
rm -rf target && time env IMPORT_GUARD_TIMINGS=1 cargo import-guard check -p guard-demo
echo '// edit' >> demo/src/lib.rs && time env IMPORT_GUARD_TIMINGS=1 cargo import-guard check -p guard-demo

# 大きめのクレート（そのままのコピー。初回は依存の cargo check に約 19 秒かかります）
cargo import-guard check -p import-guard-build
echo '// edit' >> import-guard-build/src/lib.rs && time env IMPORT_GUARD_TIMINGS=1 cargo import-guard check -p import-guard-build
```

build.rs を残したまま `cargo import-guard check` を実行すると、`cargo check` が build.rs のために `ra_ap_*` をコンパイルします。
CLI 方式でビルド時間を避けるには、build.rs の `check` とビルド依存の import-guard-build を外してください。

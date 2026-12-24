# 13 README の使用例、名称の統一、コンパイル時間の実測

DSL の変更を伴わない4件（A〜D）。互いに独立しているので、別々のコミットにする。

## A. 兄弟モジュール間の依存禁止を使用例に追加

新しいディレクティブなしで書ける実用例を README に足す。

```rust
// features/mod.rs
import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "feature 同士は直接依存しない。共有するものは shared に置く");
        }
    }
}
```

- `for(*)` が `features` の各子モジュールを選び、`super::*` は選ばれたモジュールから解決されて `crate::features::*` になる。
- 自分自身の部分木は除外されるので、各 feature から他の feature への依存だけが禁止される。
- `crate::features::*` は `features/mod.rs` に直接定義した項目（`crate::features::Registry` など）にも一致する。
  それを許可する場合は `allow(direct(super));` を足す（04 の比較規則で `deny(super::*)` より具体的と判定される）。

作業:

1. フィクスチャ `guard-build/tests/siblings/lib.rs` を作り、次を確認する。
   - `features::auth → features::billing` が違反。
   - `features::auth → crate::shared` は許可。
   - `features::auth` の中の参照（`auth::a → auth::b`）は違反しない。
   - `features::auth → crate::features::Registry` が違反になり、`allow(direct(super));` を足すと許可される。宣言エラーにならない。
2. 確認できたら README の「複数のモジュールに同じ規則を適用する」に節を足す。ref.md の Mermaid の図（auth・billing・profile と shared）を付ける。
3. 確認の結果が上と違った場合は、README に書かずに報告する。

## B. 名称の統一

`guard-build`（ディレクトリ名、GitHub のリポジトリ名）と `import-guard`（パッケージ名、マクロのクレート名、CLI 名）が混在している。`import-guard` にそろえる。

| 対象 | 現在 | 変更後 |
|---|---|---|
| ビルド用クレートのディレクトリ | `guard-build/` | `import-guard-build/` |
| パッケージ名 | `import-guard`、`import-guard-build`、`cargo-import-guard` | 変更なし |
| README の見出し | `import-guard` | 変更なし |

作業:

1. `git mv guard-build import-guard-build`。
2. `Cargo.toml` の `members`・`default-members`、`cargo-import-guard/Cargo.toml` と `demo/Cargo.toml` の `path`、`flake.nix`、README、doc コメント、テスト内のパス、スナップショットの説明文（`inspect(...)` に出るパス）を直す。
3. `grep -rn "guard-build\|guard_build"` で、パッケージ名 `import-guard-build`・`import_guard_build` 以外の残りがないことを確認する。
4. スナップショットはパスの変化だけであることを確認して更新する。

範囲外:

- GitHub のリポジトリ名（`ano333333/guard-build`）の変更。リポジトリの所有者が GitHub 上で行う。作業の報告にその旨を書く。
- ローカルの作業ディレクトリ名（`rust-import-macro`）。

## C. コンパイル時間の実測

`ra_ap_*` をビルド依存に加えることによるビルド時間は、導入を検討する人が最初に気にする点。実測して README に載せる。

測るもの（`demo/` を対象にする）:

| 項目 | 手順 |
|---|---|
| build.rs 方式の初回ビルド | `cargo clean` の後、`cargo build -p demo`（`import-guard-build` とその依存のコンパイルを含む） |
| build.rs 方式の再ビルド | `demo/src/lib.rs` を1行変えて `cargo build -p demo`（build.rs の再実行と解析の時間） |
| build.rs なしの初回ビルド | `demo` から build.rs とビルド依存を外した場合の `cargo build`（比較の基準。作業用のコピーで測り、リポジトリの `demo` は変えない） |
| CLI 方式の導入 | `cargo install --path cargo-import-guard` の時間（1回だけ必要） |
| CLI 方式の検査 | `cargo import-guard check` の初回と、1行変えた後の時間。`IMPORT_GUARD_TIMINGS=1` の解析時間も記録する |

- それぞれ3回測り、中央値を載せる。`cargo build --timings` でビルド依存の内訳（上位のクレート）も確認する。
- 測定環境（CPU、コア数、OS、`rustc --version`、プロファイル）を併記する。
- debug と release の両方は不要。build.rs とビルド依存は既定で最適化なしでコンパイルされるので、`cargo build`（dev プロファイル）で測る。
- 大きなクレートでの解析時間の参考として、このリポジトリの `import-guard-build` 自身（宣言なしでもよい）を `inspect` したときの時間も1つ載せる。

README には「導入の方式とビルド時間」の節を作り、上の表の結果と、ビルド時間を避けたい場合は CLI 方式（`cargo import-guard check`）を使えることを書く。
数値は測定日と環境に依存することを明記する。

## D. README の移行記述の削除

外部利用者がいない前提なので、旧版との違いを説明する記述を README から削除する。

- 「旧版からの移行」の節全体。
- 「（旧版の `empty_allow_set` は廃止しました）」のような、廃止した機能への言及。
- 「従来どおり」「互換性のため」など、旧版を知らないと意味が取れない言い回しは、現在の挙動だけを述べる文に直す。
  ただし `::println` を `::std::println` と読み替える挙動自体は残っているので、挙動の説明は残す。

## 受け入れ条件

- D: README を `旧版`・`廃止`・`従来` で検索し、残ったものが現在の挙動の説明として必要なものだけである。
- A: フィクスチャとスナップショットがあり、README の例がフィクスチャと同じ宣言になっている。
- B: `cargo test --workspace`、Clippy、`cargo run -p cargo-import-guard -- import-guard graph --manifest-path demo/Cargo.toml` が通る。
- C: README に測定値・環境・測定日があり、手順が再現できる形で書かれている。

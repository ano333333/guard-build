# import-guard

Stable Rust 向けのクレート内依存チェッカーの試作です。
開発には `nix develop` を使い、`cargo test --workspace` で検証します。
導入例は [demo](demo/) にあります。

通常の依存に import-guard、ビルド依存に import-guard-build を追加し、
build.rs の main で次のように呼び出します。

```rust
import_guard_build::check("src/lib.rs");
```

各モジュールの冒頭に宣言を置きます。

```rust
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
    incoming { deny(crate::clients); }
    reexport { allow_only(exact(crate::components)); }
}
```

- outgoing はそのモジュールから参照する定義元を制限します。
- incoming はそのモジュールの定義を直接または再公開経由で参照する側を制限します。
- 可視性を明記した use は incoming の代わりに reexport で検査します。利用側の outgoing も適用します。
- 宣言はそのモジュールにだけ適用します。引数の crate パスは子孫を含み、exact は指定したモジュールだけに一致します。
- 複数の条件はすべて満たす必要があります。allow_only() は対象の依存をすべて禁止します。同一モジュール内の参照は除外します。

## 解析範囲

build.rs から Cargo を再起動せず、指定したルートの親ディレクトリ以下の
Rust ファイルを単一の Edition 2024 クレートとして読み込みます。
専用の src ディレクトリにルートを置いてください。宣言マクロ単体では検査しません。

rust-analyzer の HIR で解決できた明示的なパスが対象です。
Cargo の feature やターゲット別 cfg、外部依存、生成コードは読み込まず、
マクロ展開内の参照やメソッド呼び出し、ワイルドカードによる個別の再公開は網羅しません。
条件付きコードでは誤検出や見落としがあり得ます。未解決の参照は検査対象外で、
ルールに指定したモジュールの存在も検証しません。

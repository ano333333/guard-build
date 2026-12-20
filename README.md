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
- 宣言は子孫にも適用されます。宣言したモジュールの部分木の内部だけで完結する依存は、その宣言の対象外です。
- 依存ごとに近い宣言から順に判定します。自由に参照できるのは、どの規則にも禁止されていない場合です。同じモジュール内では禁止が優先されます。

## 親の制約と例外

```rust
mod ui {
    import_guard::architecture! {
        outgoing { deny(::std::fs, ::println, crate::stores); }
    }
    mod editor {
        import_guard::architecture! {
            outgoing {
                allow(::std::fs::read, super::super::stores::Draft);
                deny(exact(crate::stores::Draft::new));
            }
        }
    }
}
```

`allow` と `deny` は一致した場合だけ判定します。
`allow_only` は指定した種類のパスだけを制限します。
例えば `allow_only(crate::vos)` は外部依存を制限せず、`allow_only(::std)` は自クレート内の依存を制限しません。
空の `allow_only()` は自クレート内で境界を越える依存を禁止します。

パスは `crate::`、宣言位置からの `self::` と `super::`、外部の `::` で始めます。
モジュールや型は配下も含みます。`exact` でモジュールを指定すると直下の定義に限り、
型を指定すると関連関数などを除いて型そのものに一致します。

## 解析範囲

`check` は build.rs の `CARGO_CFG_*` から feature とターゲットを読み込み、test を除外します。
直接呼び出す場合は `analyze(root, &cfg)` に `CfgOptions` を渡します。

```rust
let cfg = import_guard_build::cargo_cfg([
    ("CARGO_CFG_FEATURE".into(), "native,logging".into()),
    ("CARGO_CFG_TARGET_OS".into(), "linux".into()),
]);
let issues = import_guard_build::analyze(std::path::Path::new("src/main.rs"), &cfg);
```

ルートの親ディレクトリ以下の Rust ファイルを単一の Edition 2024 クレートとして読み込みます。
専用の src ディレクトリにルートを置いてください。宣言マクロ単体では検査しません。

自クレートの定義は rust-analyzer の HIR で追跡します。外部クレートは読み込まず、
未解決のパスを同じファイル内の use に基づいて照合するため、誤検出や見落としがあり得ます。
マクロ名は検査しますが、展開結果、メソッド構文、ワイルドカードによる個別の再公開、
cfg_attr や生成コードは網羅しません。ルールのパスの存在確認は行いません。

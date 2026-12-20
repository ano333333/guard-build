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

## 依存の向きと判定

上の宣言を `crate::requests` に置いた場合を図示します。他のモジュールには規則がないとします。
矢印は **利用元から定義元** に向かいます。実線は許可、破線は禁止です。

### outgoing で依存先を絞る

`allow_only(crate::vos, crate::usecases)` は、指定した2つのモジュールとその子孫への依存を許可します。
この規則は外部パスを制限しません。

```mermaid
flowchart LR
    R["requests（宣言元）"] -->|許可| V["vos"]
    R -->|許可| U["usecases"]
    R -.->|禁止| S["stores"]
    R -->|許可・規則の対象外| F["std::fs"]
```

### incoming で利用元を制限する

`deny(crate::clients)` は、`clients` とその子孫からの参照を禁止します。
再公開された名前で参照しても、定義元が `requests` ならこの規則が適用されます。

```mermaid
flowchart LR
    C["clients"] -.->|禁止| R["requests（宣言元）"]
    A["app"] -->|許可| R
```

### reexport で再公開できるモジュールを指定する

`allow_only(exact(crate::components))` で再公開できるのは `components` 本体だけです。
子の `components::app` は通常の `use` で利用できますが、`pub use` で再公開すると違反になります。

```mermaid
flowchart LR
    C["components"] -->|pub use 許可| R["requests（宣言元）"]
    A["components::app"] -.->|pub use 禁止| R
    A -->|use 許可| R
```

### 複数の規則があるときの判定フロー

自クレート内の依存は、利用元と定義元の両方で判定します。
`pub use` や `pub(crate) use` など可視性を明記した場合、定義元では `reexport` を適用します。

```mermaid
flowchart TD
    O{"利用元の outgoing が禁止？"} -->|はい| N["禁止"]
    O -->|いいえ| P{"可視性を明記した use？"}
    P -->|はい| R{"定義元の reexport が禁止？"}
    P -->|いいえ| I{"定義元の incoming が禁止？"}
    R -->|はい| N
    I -->|はい| N
    R -->|いいえ| Y["許可"]
    I -->|いいえ| Y
```

各方向で、子から親へ順に規則を調べ、最初に許可か禁止が決まった階層を採用します。
同じ階層では禁止が優先されます。どの階層でも判定がなければ許可します。
宣言したモジュールの部分木の内部だけで完結する依存には、その宣言は適用しません。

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

上の例では、`editor` からファイルを読む操作だけを許可し、書き込みには親の禁止が引き続き適用されます。

```mermaid
flowchart LR
    E["ui::editor"] -->|子の allow で許可| R["std::fs::read"]
    E -.->|親の deny で禁止| W["std::fs::write"]
    E -->|子の allow で許可| D["stores::Draft"]
    E -.->|同じ階層の deny が優先| N["stores::Draft::new"]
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

## 複数のモジュールに同じ規則を適用する

```rust
import_guard::architecture! {
    for(**::widget) {
        outgoing { deny(crate::platform, crate::usecases, ::println); }
    }
    for(**::focus_state) {
        outgoing { deny(crate::stores, exact(super::widget::*::new)); }
    }
}
```

`for` は宣言位置からの相対モジュールパスに一致するモジュールを選びます。
`*` はちょうど1段、`**` は0段以上に一致します。選んだ各モジュールを起点に
`self` と `super` を解決し、通常の宣言と同様に子孫にも継承します。
規則の対象にもワイルドカードを使えます。

有効な構成でどの依存にも一致しなかった `allow(...)` は規則単位で
`check` が Cargo 警告として報告します。ビルドは失敗しません。
`analyze_with_warnings` は違反と警告の組を返します。
可視性指定は依存に含めません。解決できない単独の式名は、
外部からの import や明示的な絶対パスがない限り外部依存とみなしません。

### 複数のモジュールを選ぶ

```rust
import_guard::architecture! {
    for({components, widgets, stores, usecases, entities, vos}) {
        outgoing { deny(::tokio, ::std::fs, ::image); }
    }
    for({components, widgets}::**::{widget, panel}) {
        outgoing { deny(::println); }
    }
}
```

`{a, b}` は1段分のモジュール名の候補です。パスのどの段にも書けます。
規則の優先度は `for` が選んだモジュールを基準に決まります。
同じモジュールを選ぶ複数の規則とそこに直接書いた規則は同順位で、禁止が優先されます。
上の例で `stores::terminal_image` に `outgoing { allow(exact(::image::DynamicImage)); }`
と書くと、子の許可が優先されます。他の image の型には親の禁止が引き続き適用されます。

## テストの除外と厳格な検査

`#[test]`、`#[tokio::test]` など属性パスの末尾が `test` の項目は検査から除外します。
未使用の `allow` もビルド失敗にする場合は、build.rs で次の関数を使います。

```rust
import_guard_build::check_strict("src/main.rs");
```

通常の `check` では未使用の `allow` は警告です。特定の構成だけで使う例外には
宣言側にも対応する `#[cfg(...)]` を付けてください。

## マクロ・属性内の依存

マクロ引数に直接書いたパスと呼び出しをトークンから拾います。
serde 属性の `with`、`serialize_with`、`deserialize_with`、`default`、
`skip_serializing_if`、`getter` はパスとして、`from`、`try_from`、`into`、
`remote` は型として文字列を解析します。診断位置はマクロや属性の先頭です。

外部パスでは `r#` を取り除き、同じファイルの `extern crate ... as ...` も参照します。
外部の glob import は公開名の一覧を取得できないため、未解決のパスに
各 glob の接頭辞を付けた候補も照合します。マクロ固有の構文や複数の glob が
混在する場合は誤検出や見落としがあり得ます。

## 循環依存を禁止する

```rust
// src/components/mod.rs
import_guard::architecture! {
    acyclic();
}
```

宣言したモジュールとその子孫の間で、依存をたどって元のモジュールへ戻れる場合に違反になります。
例えば `app → issue → component_request → app` は違反です。
最後の参照を逆向きにして `app → component_request` にすると循環は解消されます。
クレート全体を検査するにはルートに置きます。`for(components) { acyclic(); }` でも範囲を指定できます。

通常の参照と再公開を含め、検出された定義元への依存を使います。
親子関係だけでは依存とみなしません。同一モジュール内の参照や範囲外を通る経路は除外します。
直接の依存が許可されていても検査し、相互に到達できるグループごとに循環の実例を1つ、各参照位置とともに報告します。

## 直接・間接の依存をまとめて禁止する

```rust
// src/lib.rs または src/main.rs
import_guard::architecture! {
    for(entities) {
        outgoing { deny_transitive(crate::clients); }
    }
}
```

`entities` とその子孫から `clients` やその子孫へ、1本以上の依存をたどって
到達できると違反になります。`entities → vos → clients` の場合、通常の
`deny(crate::clients)` は最初の依存先が `vos` なので通りますが、
`deny_transitive(crate::clients)` はこの経路を検出します。
直接の `entities → clients` があれば、短い方を報告します。

- `outgoing` にだけ書けます。対象は自クレート内のモジュールや item です。
  `exact(crate::clients::Client)` なら、最後の参照がその型に一致する経路を調べます。
- 起点は宣言範囲内の全モジュールです。再公開を含め、禁止先のモジュールごとに最短経路を1つ、各参照位置とともに報告します。
- 通常の直接依存の規則とは独立しています。子の `allow(crate::vos)` で経由先を許可しても、到達禁止は解除されません。
- モジュール単位で経路を調べます。実際に呼び出される関数や外部クレートの内部は追跡しません。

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

通常の `use`、`pub use`、`pub(crate) use` には同じ規則が適用されます。
例えば `clients` は `requests` の型を利用することも再公開することもできません。
Rust の可視性による制限も引き続き適用されます。

### incoming で定義の種類ごとに利用元を制限する

例えば `domain` の型は UI でも使えるようにし、型固有の操作はサービス層だけに、トレイトの利用はサービス層とアダプターに限定できます。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(impl) { allow_only(crate::service); }
    incoming(trait) { allow_only(crate::service, crate::adapter); }
    incoming(fn) { deny(crate::ui); }
    incoming(struct, enum) { deny(crate::infra); }
}
```

| 分類 | 検査対象 | 上の例での判定 |
|---|---|---|
| `trait` | トレイトの参照、境界、実装宣言、トレイト由来の関連項目 | adapter は `impl Repository for Db` を書ける |
| `impl` | 型固有の関連関数、メソッド、関連定数 | UI は `User` を受け取れるが `User::new()` や `user.save()` は禁止 |
| `fn` | 自由関数（関連関数・メソッドを除く） | UI は `domain::load()` を呼べない |
| `struct` | 構造体の定義への参照 | infra は `domain::User` を import できない |
| `enum` | 列挙型とバリアントへの参照 | infra は `Status::Ready` を参照できない |

`incoming(struct, enum)` のように複数指定すると、いずれかの分類に一致する参照に適用されます。
分類なしの `incoming` と分類ごとの規則は独立して判定し、両方で許可が必要です。
例えば `incoming` で禁止した利用元を `incoming(fn)` の `allow` だけで許可することはできません。
親からの継承とパスの具体性は、分類ごとに判定します。

型固有の操作は型の定義元、トレイト由来の操作はトレイトの定義元で検査します。
例えば `user.save()` がトレイトのメソッドなら `incoming(trait)` の対象です。
`User::new()` のように型名も明記した場合は、型への参照と関連関数への参照をそれぞれ検査します。
`incoming(impl)` だけでは構造体リテラルによる生成やフィールドの読み取りは制限しません。

### 複数の規則があるときの判定フロー

自クレート内の依存は、利用元と定義元の両方で判定します。

```mermaid
flowchart TD
    O{"利用元の outgoing が禁止？"} -->|はい| N["禁止"]
    O -->|いいえ| I{"定義元の incoming が禁止？"}
    I -->|はい| N
    I -->|いいえ| K{"該当する分類の incoming が禁止？"}
    K -->|はい| N
    K -->|いいえ| Y["許可"]
```

旧版の `reexport` は廃止しました。再公開を許可するモジュールも `incoming` の許可先に含めてください。
通常の利用と再公開を別々に制限することはできません。

各方向で、子から親へ順に規則を調べ、最初に許可か禁止が決まった階層を採用します。
同じ階層では、対象パスの集合がより狭い規則を優先します。どの階層でも判定がなければ許可します。
宣言したモジュールの部分木の内部だけで完結する依存には、その宣言は適用しません。

## 同じ階層で例外を指定する

```rust
import_guard::architecture! {
    outgoing {
        deny(::std);
        allow(::std::string);
        deny(exact(::std::string::String::new));
    }
}
```

この例では `std::fs::read` を禁止し、`std::string::String` は許可します。
その関連関数のうち `String::new` はさらに狭い禁止規則に一致します。
記述順は判定に影響しません。

同じモジュール・同じ方向の明示的な許可と禁止を、対象パスごとに比較します。
許可には `allow_only` の各引数も含みます。片方に一致するすべてのパスが
もう片方にも一致し、逆が成り立たないとき、前者をより具体的とみなします。
比較するのはパターンが表すパス全体です。通常は子孫も含め、`exact` は末尾で照合を止めます。

| 許可 | 禁止 | 結果 |
|---|---|---|
| `::std::string` | `::std` | string 以下を許可 |
| `crate::stores` | `crate::stores::store` | store 以下を禁止 |
| `crate::ui::*::widget` | `crate::ui::**::widget` | 中間が1段の widget 以下を許可 |
| `crate::x` | `crate::x::**` | 同じ集合なので宣言エラー |
| `crate::**::widget` | `crate::ui::**` | 一部だけ重なるので宣言エラー |

最後の例は `crate::ui::widget` で競合します。許可を `crate::ui::**::widget` に絞れば
禁止の部分集合になります。競合は実際の参照がなくても、現在の構成で有効な宣言を対象に報告します。
同じ結論の規則や、交わらない規則は競合しません。

`allow_only` の対象外を禁止する条件は独立して適用します。同じ種類の
`allow_only` が複数ある場合はすべてを満たす必要があり、同じ階層の `allow` では
その範囲を広げられません。`deny_transitive` と `acyclic` はこの優先順位の対象外です。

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
    E -.->|より具体的な deny が優先| N["stores::Draft::new"]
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
規則、参照、各方向の判定、実効判定を構造化して受け取るには `inspect(root, &cfg)` を使います（[可視化](#規則と依存を可視化するcargo-import-guard-graph)を参照）。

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
メソッド呼び出しは HIR で解決できる場合に検査します。型情報の不足や暗黙の呼び出しで見落としがあり得ます。
マクロ名は検査しますが、展開結果、ワイルドカードによる個別の再公開、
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
同じモジュールを選ぶ複数の規則とそこに直接書いた規則は同じ階層で比較します。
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

## 規則と依存を可視化する（cargo import-guard graph）

`cargo-import-guard` は宣言した規則、実際の参照、実効判定を Mermaid・Graphviz DOT・JSON で出力する独立した CLI です。
build.rs の `check` と同じ解析・判定を `import_guard_build::inspect` 経由で使います。
利用者の build.rs や依存関係を変更する必要はありません。

```sh
cargo install --path cargo-import-guard   # このリポジトリから導入する
cd demo
cargo import-guard graph                                    # 規則（rules）を Mermaid で出力
cargo import-guard graph --view dependencies --format dot | dot -Tsvg > deps.svg
cargo import-guard graph --view effective --focus crate::data --format json
cargo import-guard graph --view effective --depth 1 --local-only   # 外部パスを除いて自クレート内だけ
```

矢印はどのビューでも **利用元から定義元** に向かいます。
`incoming` の規則は、許可・禁止された利用元から宣言したモジュールへ向かう矢印で描きます。

| ビュー | 内容 |
|---|---|
| `rules`（既定） | 宣言した規則。どの参照にも一致しなかった規則には「(未使用)」を付けます。別の規則が先に判定した参照でも、対象に一致すれば使用済みです。`for(...)` は六角形のノードから選ばれたモジュールへの `selects` 線で示し、一致するモジュールがない `for` も表示します。`allow_only()` は「(境界外の自クレート)」への禁止の破線、`acyclic()` はノードの注記、`deny_transitive` は紫の太い破線です |
| `dependencies` | 実際の参照。モジュールの組ごとの参照数と違反数を示します。違反を含む組は赤の太線です。`acyclic()` や `deny_transitive` の違反経路の各段にも注記を付けます |
| `effective` | 参照の有無にかかわらず、全てのモジュールの組と外部パスのグループに対する実効判定。outgoing・incoming・incoming(種別) を親の規則と具体性を含めて判定し、組全体を「明示許可」「一部明示許可」「混在」「禁止」「制約なし」に分類します。各方向の内訳（例 `[in:許可 impl:禁止]`）も表示します。`deny_transitive` の制約は紫の破線、`acyclic()` と `deny_transitive` の実際の違反経路は赤の太線で、直接の判定とは別の線です |

`effective` では、定義元のモジュール自身と、そこに定義された項目（構造体、列挙型とバリアント、トレイトとその項目、型固有の関連項目、関数など）を
1つずつ参照したとみなして判定します。例えば型は使えても `User::new()` は禁止される組は「混在」です。
外部パスは、規則に書いた具体的な外部パスのうち最も長いもの（なければクレート名）でまとめます。
外部クレートは読み込まないため、外部パスとそのまとめ方は use とパスの綴りからのヒューリスティックな推定です。
そのパス自身、その配下の任意の名前（`exact` だけで書かれたパスを除く）、実際に参照したパスを判定します。
`--include-unconstrained` を付けない場合、制約がなく参照もない組は描きません。

### フィルタ

フィルタは元のパスで適用し、その後で `--depth` がモジュールをまとめます。
例えば `--focus crate::ui::editor --depth 1` は editor の線だけを残して `crate::ui` として描きます。

| オプション | 効果 |
|---|---|
| `--depth N` | `crate` から N 段より深いモジュールをまとめます。まとめた組の判定が異なる場合は「混在」です |
| `--focus crate::domain` | そのモジュールか子孫に接する線だけを残します |
| `--kind trait`（`impl`、`fn`、`struct`、`enum`、複数指定可） | rules は分類なしの規則と該当する `incoming(kind)` の規則、dependencies はその種類の定義への参照、effective はその種類の定義に対する判定だけを示します |
| `--deny-only` | 禁止を含む規則（`allow` 以外）、違反のある参照、「禁止」「混在」の組と推移制約だけを示します |
| `--violations` | 実際に違反した規則、違反を含む組、違反経路だけを示します。違反は `--kind` と `--local-only` で絞った参照から数えます。dependencies では違反を含む組の参照数は違反以外も含む総数です |
| `--local-only` | 外部パスのノードと線を全てのビューから除きます。大きなクレートで Mermaid の線の上限（標準500本）に当たる場合に使います |
| `-o FILE` | 標準出力の代わりにファイルへ書きます |

### 解析する Cargo の対象

`cargo metadata` で対象を選びます。`--manifest-path`、`-p/--package`、`--lib`、`--bin NAME` を指定できます。
指定がなければカレントディレクトリのパッケージのライブラリ、なければ唯一のバイナリを解析します。
cfg は `rustc --print cfg`（`--target TRIPLE` で変更可）と、`--features`、`--all-features`、`--no-default-features` から求めた
パッケージ内の feature で決めます。build.rs から呼ぶ `check` と同じく test は除外します。

### 限界

- 解析範囲と精度は `check` と同じです（単一クレートとして読み込む、外部クレートは読み込まない、マクロ展開を網羅しない等）。
- feature は対象パッケージの `[features]` 内の含意だけを解決します。依存先の feature や `dep:` の有効化は cfg に影響しません。
  プロファイル（`--release` 相当）は選べず、`debug_assertions` などは `rustc --print cfg` の既定値に従います。
- 宣言にエラーや競合がある場合、判定は表示できません。rules と dependencies は描きますが、判定と未使用の表示は省き、エラーを標準エラーに出力します。
- effective の判定は既存の定義と仮想的な参照に対するものです。マクロ・属性内のパスや再公開の経路そのものは区別しません。
  `--kind` で指定した種類の定義がないモジュールは、その種類の仮想的な定義で判定します。
- `deny_transitive` の紫の線は、経路があれば禁止されるという制約です。実際の違反は赤の違反経路で示します。
- `acyclic()` は組ごとの判定を持たないため、ノードの注記と違反経路だけで示します。`--kind` を付けると違反経路は表示しません。
- 大きなクレートで effective を全組描くと図が大きくなります。`--depth`、`--focus`、`--local-only` で絞ってください。

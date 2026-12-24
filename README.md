# import-guard

Stable Rust 向けのクレート内依存チェッカーの試作です。
開発には `nix develop` を使い、`cargo test --workspace` で検証します。
導入例は [demo](demo/) にあります。

通常の依存に import-guard、ビルド依存に import-guard-build を追加し、
build.rs の main で次のように呼び出します。

```rust
import_guard_build::check("src/lib.rs");
```

build.rs を使わずに、`cargo import-guard check` で `cargo check` と一緒に検査することもできます
（[cargo check で検査する](#cargo-check-で検査するcargo-import-guard-check)を参照）。
2つの方式の違いとビルド時間の実測値は[導入の方式とビルド時間](#導入の方式とビルド時間)にあります。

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

`incoming(...)` の括弧には、定義の種類（何を参照しているか）と利用の種類（どのように利用しているか）を書けます。
この2つは別の軸で、どちらも「分類」と呼びます。

#### 定義の種類

例えば `domain` の型は UI でも使えるようにし、型固有の操作はサービス層だけに、トレイトの利用はサービス層とアダプターに限定できます。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(inherent) { allow_only(crate::service); }
    incoming(trait) { allow_only(crate::service, crate::adapter); }
    incoming(fn) { deny(crate::ui); }
    incoming(struct, enum, union) { deny(crate::infra); }
    incoming(const, static) { deny(crate::ui); }
    incoming(type) { deny(crate::infra); }
    incoming(macro) { allow_only(crate::service); }
}
```

| 分類 | 検査対象 | 上の例での判定 |
|---|---|---|
| `trait` | トレイトの参照、境界、実装宣言、トレイト由来の関連項目 | adapter は `impl Repository for Db` を書ける |
| `inherent` | 型固有の関連関数、メソッド、関連定数 | UI は `User` を受け取れるが `User::new()`、`user.save()`、`User::LIMIT` は禁止 |
| `fn` | 自由関数（関連関数・メソッドを除く） | UI は `domain::load()` を呼べない |
| `struct` | 構造体の定義への参照 | infra は `domain::User` を import できない |
| `enum` | 列挙型とバリアントへの参照 | infra は `Status::Ready` を参照できない |
| `union` | 共用体の定義への参照 | infra は `domain::Bits` を参照できない |
| `type` | 型エイリアス（`type Id = User;`）への参照 | infra は `domain::Id` を参照できない |
| `const` | 定数（関連定数を除く）への参照 | UI は `domain::MAX` を参照できない |
| `static` | 静的変数への参照 | UI は `domain::COUNTER` を参照できない |
| `macro` | 自クレートの `macro_rules!` と `macro` の呼び出しと import | UI は `domain::build!()` を呼べない |

分類は参照先の定義で決まります。

- トレイトの関連定数と関連型は `trait`、型固有の関連定数は `inherent` です。どちらも `const` や `type` には入りません。
- 型エイリアスへの参照は `type` で、エイリアスの先の型は追いません。`type Id = User;` の `Id` への参照は `struct` ではありません。
  `Id::new()` は、エイリアス `Id` への参照（`type`）と `User::new` への参照（`inherent`）として検査します。
- マクロは、`#[macro_export]` を付けても、記述したモジュールの定義です。`defs` に書いた `m` は `crate::defs::m` で、
  `crate::m!()` と呼んでも `defs` の `incoming(macro)` で検査します。`defs::m!()`、`use` で取り込んだ `m!()`、
  `#[macro_use]` による `m!()` のどれも対象です。derive マクロ、属性マクロ、外部クレートのマクロは対象外です。
- マクロが関数や型と同じ名前を持つ場合、`name!(...)` はマクロへの参照、`name(...)` は関数への参照です。
  両方を取り込む `use` は、それぞれへの参照として検査します。
- `Alias::Variant` のように型エイリアス経由で列挙型のバリアントを書いた場合も、エイリアスへの参照（`type`）とバリアントへの参照（`enum`）として検査します。
- モジュールには分類がありません。`impl` という分類もありません（宣言エラー）。型固有の関連項目は `inherent`、トレイトの実装は利用の種類の `implement` です。

`incoming(struct, enum)` のように複数指定すると、いずれかの分類に一致する参照に適用されます。
分類なしの `incoming` と分類ごとの規則は独立して判定し、両方で許可が必要です。
例えば `incoming` で禁止した利用元を `incoming(fn)` の `allow` だけで許可することはできません。
親からの継承とパスの具体性は、分類ごとに判定します。

型固有の操作は型の定義元、トレイト由来の操作はトレイトの定義元で検査します。
例えば `user.save()` がトレイトのメソッドなら `incoming(trait)` の対象です。
`User::new()` のように型名も明記した場合は、型への参照と関連関数への参照をそれぞれ検査します。
`incoming(inherent)` は構造体リテラルによる生成を制限しません。生成を制限するには、次の[利用の種類](#利用の種類)の `construct` を使います。
フィールドの読み取りは、どの分類でも制限できません。

#### 利用の種類

利用の種類は、参照がその定義をどのように使っているかで決まります。
例えば「トレイトを使ってよいモジュール」と「トレイトを実装してよいモジュール」を分けられます。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(implement) { allow_only(crate::adapters); }
    incoming(construct) { allow_only(crate::factory); }
}
```

```rust
fn process(repo: &impl Repository) {}      // どこでも書ける
impl Repository for MyRepository {}        // adapters 以外では違反
let u = User { id: 1 };                    // factory 以外では違反
```

| 分類 | 検査対象 | 対象外 |
|---|---|---|
| `implement` | `impl Trait for Type` の `Trait`。`unsafe impl`、ジェネリックな impl、否定 impl（`impl !Trait for T`）を含みます | トレイト境界、`dyn Trait`、`impl Trait` 型、スーパートレイトの指定、トレイトメソッドの呼び出し、`#[derive(...)]`、マクロが生成した impl、型固有の `impl Type {}`。実装される型（`for Type` の側）も対象外です |
| `construct` | 式の位置で構造体・共用体・列挙型のバリアントの値を直接作る参照（下の表） | パターン（`let User { id } = u;`、`match` の腕、分配代入 `User { id } = u;` の左辺）、型の位置、ファクトリ関数経由の生成（`User::new()`）、マクロ引数の中の式（`vec![User { .. }]`）、型エイリアス経由のレコード式 |

`construct` の対象は次の形です。パス式は、呼び出していなくても（関数として渡すだけでも）生成とみなします。

| 形 | 例 | 規則が照合する定義 | 定義の種類 |
|---|---|---|---|
| レコード式 | `User { id: 1 }`、`User { ..base }`、`Bits { a: 1 }` | 構造体または共用体 | `struct`・`union` |
| レコード形式のバリアント | `Status::Failed { code }` | `Status::Failed` | `enum` |
| タプル構造体・ユニット構造体のパス式 | `Id(1)`、`Marker`、`map(Id)` | 構造体 | `struct` |
| タプル・ユニット形式のバリアントのパス式 | `Status::Ready`、`Status::Code(1)`、`map(Status::Code)` | `Status::Ready` など | `enum` |

- 利用の種類が付いた参照は、定義の種類の検査も受けます。`impl Repository for X` は
  `incoming(trait)` と `incoming(implement)` の両方で許可が必要です。例えば `incoming(trait) { allow_only(crate::service); }` と
  `incoming(implement) { allow_only(crate::adapters); }` を併記すると、`adapters` の impl は `incoming(trait)` で違反になります。
- `incoming(trait, implement)` のように定義の種類と並べて書けます。それぞれの分類に同じ規則を置いたのと同じです。
- 分類ごとに独立して判定する点と、継承・具体性・既定の扱いは、定義の種類と同じです。
- `Self { .. }` と `Self(..)`（関数として渡す `Self`、ユニット構造体の `Self` を含む）は、impl の対象型を定義したモジュールと
  impl を書いたモジュールが異なる場合に、対象型への `construct` の参照として検査します。
  例えば別モジュールに書いた `impl crate::domain::User { fn make() -> Self { Self { id: 0 } } }` の `Self { .. }` は違反になります。
  それ以外の `Self`（戻り値の型、パターン、`Self::new()` の修飾子）は参照として数えません。`Self::Ready` はバリアントへの参照です。
- `Alias::Failed { code }` のように型エイリアス経由でバリアントを書いた場合は、バリアントの生成として検査します。
  エイリアス自体をレコード式に使う `Alias { id: 1 }` はエイリアスへの参照（`type`）だけで、`construct` の対象外です。
- 修飾子（`User::new()` の `User`）とマクロ・属性内のトークンから読み取ったパスには、利用の種類が付きません。
- 外部クレートは読み込まないため、外部パスには利用の種類もありません。外部のトレイトの実装や外部の型の生成は判定しません。

### incoming で特定の定義の利用元を制限する

`incoming(item = 対象)` は、特定の定義を利用できるモジュールを、定義する側で指定します。
`item = ` に書く対象を「範囲」と呼びます。範囲に一致する定義への参照だけに、ブロック内の規則を適用します。

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(item = self::User::new) {
        allow_only(crate::factory, reason = "User の生成は factory に集約する");
    }
    incoming(item = self::User::delete) {
        allow_only(crate::usecases::delete_user);
    }
}
```

```rust
let u = User::new();     // factory 以外では違反
u.delete();              // usecases::delete_user 以外では違反（メソッド呼び出しも対象）
fn show(u: &User) {}     // どこでも書ける（User 型は範囲の外）
u.name();                // どこでも書ける（他のメソッドは範囲の外）
```

違反は `crate::ui -> crate::domain::User::new violates incoming(item = crate::domain::User::new) allow_only(crate::factory) at ...` と報告します。

範囲の書き方は `outgoing` の規則の対象と同じです。`exact(...)`、`direct(...)`、`*`、`**`、`{...}` のグループを使えます。

| 範囲 | 一致する定義 |
|---|---|
| `item = self::User` | `User` とその関連項目（`User::new` など） |
| `item = exact(self::User)` | `User` 型そのもの。関連項目は含みません |
| `item = self::User::{new, delete}` | `User::new` と `User::delete` |
| `item = self::internal` | 子モジュール `internal` とその配下の全ての定義 |
| `item = direct(self)` | 宣言したモジュールが直接定義する項目。子モジュールの定義は含みません |

- ブロックの中には `incoming` と同じ操作（`allow`、`expect`、`allow_only`、`deny`、`forbid`、`default`）を書けます。操作の対象は利用元のモジュールです。
- 範囲は宣言したモジュールの部分木の内側の定義だけを指せます。`self`・`super`・`for` を解決した後のパスのうち、
  最初の `*`・`**` より前の部分が宣言元かその配下でない対象（`item = crate::other::X`、`domain` で書いた `item = crate::*::User`）と、
  外部パス（`item = ::std::fs`）は宣言エラーです。規則のない空のブロックでも検査します。
- `item = ` は1つの `incoming(...)` に1つだけ書けます。定義の種類や利用の種類とは併記できません（`incoming(item = self::A, fn)` は宣言エラー）。
  複数の定義を1つの範囲にまとめるにはグループを使います。
- `outgoing(item = ...)` は宣言エラーです。`outgoing` は規則の対象そのものが定義を指すので、`outgoing { deny(exact(crate::domain::User::new)); }` と書きます。
- 範囲ごとに独立した検査です。分類なしの `incoming`、`incoming(種類)`、他の範囲の `incoming(item = ...)` とは別々に判定し、全てで許可が必要です。
  例えば `incoming { allow(crate::ui); }` があっても、`incoming(item = self::User::new) { allow_only(crate::factory); }` は `ui` の `User::new()` を違反にします。
- 1つの定義に複数の範囲が一致する場合（`item = self::User` と `item = self::User::new`）は、それぞれの範囲で判定します。
- 修飾子（`User::new()` の `User`）も、範囲に一致すれば検査します。`item = exact(self::User)` は `User::new()` の `User` に一致します。
- 継承と具体性、既定の扱いは他の方向と同じで、範囲が同じブロック同士を子から親へたどります。
  範囲が同じとは、`self`・`super`・`for` を解決してグループを展開し、並べ替えて重複を除いた対象の列が等しいことです。
  書き方が違っても解決後が同じなら同じ範囲です（`domain` の `item = self::user::User::new` と `domain::user` の `item = self::User::new`）。
  対象の列が違えば、一致する定義が同じでも別の範囲です（`item = self::User` と `item = self::User::**`）。
  同じモジュールに同じ範囲のブロックを複数書くと、1つの階層にまとめます。
- 診断と `graph` は、範囲を解決後のパスで表示します。グループは展開して並べ替え、`incoming(item = crate::domain::User::delete, crate::domain::User::new)` のように示します。
- `for(*) { incoming(item = self::Id) { deny(crate::ui); } }` は、選ばれた各モジュールの `Id` に適用します。
- 生識別子（`r#type`）は `r#` を除いた名前として扱います。`mod r#type` の定義は `item = crate::r#type::User` と書け、`crate::type::User` と表示します。
  規則の対象と `for(...)` のセレクタでも同じです。
- 範囲の対象が現在の構成のモジュールにも定義にも一致しなければ、`unknown_target` を警告します（`item = self::User::neww`、`Id` のないモジュールに適用した上の `for`）。

宣言したモジュールの部分木の内側からの参照には、他の規則と同じく適用しません。
`domain` で宣言した範囲は、`domain::service` のような `domain` の中のモジュールからの利用を制限しません。
同じ `domain` の中の兄弟モジュールからの利用も制限するには、その定義があるモジュール（例 `domain/user.rs`）で宣言します。
同一モジュール内の参照は、どこで宣言しても検査しません。

解析には見落としがあり得ます（[解析範囲](#解析範囲)を参照）。マクロの展開結果や型推論に失敗したメソッド呼び出しなどは参照として読み取れません。
認可などの安全性に関わる制限は、この規則だけに頼らず、型と Rust の可視性でも確保してください。

### incoming で公開窓口を強制する（incoming(deep)）

`incoming(deep)` は、宣言したモジュールのサブモジュールを名指しして書かれた参照だけを制限します。
宣言したモジュール自身を経由した参照（再公開された名前）は対象外なので、「外からは窓口の名前で参照する」という方針を利用元ごとに指定できます。

```rust
mod domain {
    import_guard::architecture! {
        incoming(deep) {
            allow_only(crate::service, reason = "domain の型は crate::domain から import する");
        }
    }
    pub mod internal { pub struct User; }
    pub use internal::User;
}
```

```rust
// crate::ui
use crate::domain::User;            // OK（deep ではない）
use crate::domain::internal::User;  // 違反
// crate::service
use crate::domain::internal::User;  // OK（allow_only の対象）
```

```mermaid
flowchart LR
    U["ui"] -->|許可| D["domain（宣言元）"]
    D --> I["domain::internal"]
    S["service"] -->|許可| I
    U -.->|禁止| I
```

違反は `crate::ui -> crate::domain::internal::User violates incoming(deep) allow_only(crate::service) at ...` と報告し、`reason` があれば続けて示します。
利用元に書く `outgoing { deny(crate::domain::internal); }` は定義元で照合するので、上の2つの `use` を区別できません。

| 宣言（`domain/mod.rs`） | 意味 |
|---|---|
| `incoming(deep) { default(deny); }` | 外からは必ず `crate::domain::名前` で参照する |
| `incoming(deep) { allow_only(crate::service); }` | `service` だけはサブモジュールを直接参照してよい |
| `incoming(deep) { deny(crate::ui); }` | `ui` だけ窓口を強制する |

参照ごとに、書かれたパスが名指ししたモジュールを記録します。パスの接頭辞（パス全体を含む）のうち、モジュールに解決されるもの全てです。
名指ししたモジュールの中に宣言元の真の子孫が1つでもあれば、その参照は宣言元に対して deep です。

| 書き方 | 名指ししたモジュール |
|---|---|
| `crate::domain::internal::User::new()` | `crate`、`crate::domain`、`crate::domain::internal` |
| `use crate::domain::internal;` | 同上 |
| `use crate::domain::internal::*;`、`use crate::domain::internal::{*};` | 同上（glob の前のパスを全体として扱います） |
| `use crate::domain::{internal::User, Other};` の `internal::User` | 同上（入れ子の `use` は外側のパスを連結します） |
| `use crate::domain::internal as i;` の後の `i::User` | `crate::domain::internal`（別名、`self`、`super` は解決先のモジュールで記録します） |
| `use crate::domain::User;` | `crate`、`crate::domain`（deep ではない） |
| `use` で取り込んだ名前（`User`、`User::new()`） | なし（その `use` 自体を検査済みです） |

- `incoming(deep) { ... }` だけを書けます。`outgoing(deep)` は宣言エラーです（どのモジュールに対して deep かが決まらないため）。
- ブロックの中には `incoming` と同じ操作（`allow`、`expect`、`allow_only`、`deny`、`forbid`、`default`）を書けます。操作の対象は利用元のモジュールです。
- `incoming(deep, construct)` のように定義の種類・利用の種類と並べて書けます。それぞれの分類に同じ規則を置いたのと同じです。`item = ...` とは併記できません。
- 判定は他の `incoming(分類)` と同じく、定義元のモジュールから祖先へ階層をたどります。違いは、参照が deep でない階層を飛ばすことだけです。
  継承・具体性・既定・`forbid` の扱いは変わりません。
- 対象になるのは、定義元が宣言元の部分木にある参照です。`domain::internal` が他のモジュールの定義を再公開していて、
  それを `crate::domain::internal::X` と書いた場合は、定義元が `domain` の外なので `domain` の `incoming(deep)` では検査しません。
- 宣言元の部分木の内側からの参照には適用しません。`domain` 自身の `pub use internal::User;` は違反になりません。
- 分類なしの `incoming`、`incoming(種類)`、`incoming(item = ...)` とは独立した検査です。
  `incoming { allow(crate::ui); }` を併記しても、`incoming(deep)` の違反は解除されません。
- 入れ子にもできます。`domain` と `domain::internal` の両方が `incoming(deep)` を持つ場合、`crate::domain::internal::sub::X` は両方に対して deep で、
  子（`internal`）の階層が先に判定します。`crate::domain::internal::X` は `internal` に対しては deep ではないので、`domain` の階層だけが判定します。
- `expect` も使えます。`incoming(deep) { expect(crate::ui); default(deny); }` は、`ui` に deep な参照があれば充足し、なければ `unfulfilled_expect` です。
- サブモジュールのないモジュールでは deep な参照があり得ないので、`incoming(deep)` の規則は [`ineffective_rule`](#宣言の警告) の警告になります。
  `incoming(deep, construct)` のように他の分類と併記した規則は、`incoming(deep)` の分だけを警告します。

次の参照は書かれたパスを持たないか、パスを解決できないため、`incoming(deep)` の対象になりません。

- メソッド呼び出し（`user.save()`）。書かれたパスがありません。
- マクロの引数と属性の中のパス（`vec![crate::domain::internal::User::new()]`、`#[derive(...)]`、serde の文字列）。
  トークンから読み取った参照なので、名指ししたモジュールを記録しません。
- 未解決のパスと外部パス。
- 修飾子（`crate::domain::internal::User::new()` の `User`）。同じパスの本体の参照（`User::new`）を検査するので、重複して報告しません。
  ただし本体の定義元が宣言元の部分木の外にある場合は、本体の参照が宣言元の階層を通らないので、代わりに修飾子を検査します。
  他のモジュールのトレイトのメソッド（`crate::domain::internal::User::make()` の `make` が `crate::traits::Make` のメソッド）、
  外部クレートのトレイトのメソッドなど解決できない関連項目（`crate::domain::internal::User::default()`）、
  型エイリアス経由で書いた他のモジュールの列挙型のバリアント（`crate::domain::internal::Alias::Variant`）が該当します。
  違反は `crate::ui -> crate::domain::internal::User violates incoming(deep) ...` と、型への参照として報告します。
  修飾子が名指ししたモジュールは、型までのパス（`crate::domain::internal::User`）から求めます。

全ての利用元に同じ経路を強制するだけなら、Rust の可視性で足ります（`mod internal` を非公開にして `pub use` する）。
`incoming(deep)` が役立つのは、上の例のように利用元によって通ってよい経路が違う場合です。`pub(in path)` は祖先のモジュールしか指定できません。

### outgoing で定義の種類ごとに参照先を制限する

`outgoing(種類)` は `incoming(種類)` の対になる書き方で、利用元の側から、参照先の定義の種類ごとに制限します。
例えば UI から `domain` の型やトレイトは参照してよいが、ロジックの実行は禁止できます。

```rust
// src/ui/mod.rs
import_guard::architecture! {
    outgoing(inherent, fn) {
        deny(crate::domain, reason = "ドメインロジックは UseCase 経由で実行する");
    }
}
```

| `ui` の中の参照 | 種類 | 判定 |
|---|---|---|
| `fn show(user: &domain::User)`、`T: domain::Repository` | `struct`、`trait` | 許可（規則の対象外） |
| `User::new()`、`user.save()` | `inherent` | 禁止 |
| `domain::load()` | `fn` | 禁止 |

- 種類は `incoming(種類)` と同じ10種類で、分類の決まり方も同じです。空の `outgoing()` と種類の重複は宣言エラーです。
- 規則は、利用元が宣言元の部分木にあり、指定した種類の定義を指す参照に適用します。
  対象の書き方と照合は分類なしの `outgoing` と同じで、定義のパスと定義元のモジュールで照合します。`exact(...)` と `direct(...)` も書けます。
- 書ける操作は `allow`、`expect`、`allow_only`、`deny`、`forbid`、`default` です。
  経路には種類がないので、`deny_transitive` は分類なしの `outgoing` だけに書けます。
- `outgoing(inherent, fn)` のように複数指定すると、それぞれの分類に同じ規則を置いたのと同じです。
- 分類なしの `outgoing` と各 `outgoing(種類)` は独立して判定し、すべてで許可が必要です。
  例えば `outgoing { allow(crate::domain); }` があっても、`outgoing(fn) { deny(crate::domain); }` は `domain::load()` を禁止し、
  診断には `outgoing(fn) deny(crate::domain)` と表示します。
- 親からの継承とパスの具体性は、分類ごとに判定します。親の `outgoing(fn) { deny(crate::domain); }` は、
  子の `outgoing(fn) { allow(crate::domain::load); }` で解除できますが、子の分類なしの `outgoing` の `allow` では解除できません。
- `User::new()` の `User` のような型名の部分（修飾子）も、その種類の `outgoing(種類)` で検査します。
  関連項目を解決できない場合（外部クレートのトレイトのメソッドを呼ぶ `User::default()` など）も、型が解決できれば修飾子として検査します。
  例えば `outgoing(struct) { deny(crate::domain); }` は `User::new()` の `User` を禁止します。
  分類なしの `outgoing` は修飾子を検査しません。

`outgoing(...)` の括弧にも、[利用の種類](#利用の種類)の `implement` と `construct` を書けます。定義の種類と並べて書くこともできます。
例えば `outgoing(construct) { deny(crate::domain); }` は、宣言元の部分木から `domain` の値を直接作る参照を禁止します。
修飾子には利用の種類がないので検査しません。それ以外（対象の照合、書ける操作、継承と具体性）は `outgoing(種類)` と同じです。

外部クレートは読み込まないため、外部パスには定義の種類も利用の種類もありません。`outgoing(種類)` と `outgoing(利用の種類)` は自クレート内の定義だけを判定します。

- `default(deny)`、`default(allow)`、空の `allow_only()` は自クレート内のパスだけを対象にします。
- `default(external, ...)` は宣言エラーです。
- 外部パスを対象にした `allow`・`deny`・`forbid` と、外部パスだけを対象にした `allow_only(::std)` は何にも一致せず、
  [`ineffective_rule`](#宣言の警告) の警告になります。

### 複数の規則があるときの判定フロー

1つの参照は次の検査を受け、どれか1つでも禁止なら違反です。

| 検査 | 階層をたどる起点 | 条件 |
|---|---|---|
| `outgoing` | 利用元 | 修飾子（`User::new()` の `User`）を除く |
| `incoming` | 定義元 | 自クレート内の定義。修飾子を除く |
| `outgoing(種類)` | 利用元 | 参照先の定義の種類が一致する |
| `incoming(種類)` | 定義元 | 参照先の定義の種類が一致する |
| `outgoing(利用の種類)` | 利用元 | 参照の利用の種類が一致する |
| `incoming(利用の種類)` | 定義元 | 参照の利用の種類が一致する |
| `incoming(item = ...)` | 定義元 | 参照先の定義が範囲に一致する。一致する範囲ごとに1回 |
| `incoming(deep)` | 定義元 | 参照が、`incoming(deep)` を宣言したモジュール（定義元かその祖先）のどれかに対して deep である |

```mermaid
flowchart TD
    O{"利用元の outgoing が禁止？"} -->|はい| N["禁止"]
    O -->|いいえ| I{"定義元の incoming が禁止？"}
    I -->|はい| N
    I -->|いいえ| OK{"利用元の、該当する種類の outgoing が禁止？"}
    OK -->|はい| N
    OK -->|いいえ| K{"定義元の、該当する種類の incoming が禁止？"}
    K -->|はい| N
    K -->|いいえ| OU{"利用元の、該当する利用の種類の outgoing が禁止？"}
    OU -->|はい| N
    OU -->|いいえ| U{"定義元の、該当する利用の種類の incoming が禁止？"}
    U -->|はい| N
    U -->|いいえ| R{"定義元の、参照先に一致する範囲の incoming(item = ...) のどれかが禁止？"}
    R -->|はい| N
    R -->|いいえ| D{"定義元かその祖先の incoming(deep) が、deep な参照を禁止？"}
    D -->|はい| N
    D -->|いいえ| Y["許可"]
```

利用の種類の検査を受けるのは、`implement` か `construct` に当たる参照だけです。
外部パスへの参照は定義の種類も利用の種類もなく定義元もないので、分類なしの `outgoing` だけで判定します。
違反は検査ごとに報告するので、1つの参照が複数の検査で禁止なら、それぞれの規則の診断が出ます。
`incoming(item = ...)` は、定義元とその祖先（利用元を部分木に含むものを除く）が宣言した範囲のうち、参照先の定義に一致するものを全て検査します。
`Reference::checks` にはこの順で結果が入ります。範囲の検査は範囲の表示の辞書順に並び、`incoming(deep)` の検査が最後です。

各方向で、まず宣言元とその祖先の [`forbid`](#上書きできない禁止forbid) を調べ、一致すれば禁止します。
次に子から親へ順に規則を調べ、最初に許可か禁止が決まった階層を採用します。
1つの階層では、まず明示的な `allow` と `deny` を比べ、対象パスの集合がより狭い規則を優先します。
どれにも一致しなければその階層の[既定](#対象外のパスの既定defaultallow_only)を使い、既定もなければ親の階層へ進みます。
どの階層でも判定がなければ許可します。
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

`direct(...)` が一致する範囲は、どこまでがモジュールでどこからが定義かで決まります。
そのため `direct` を含む比較は、パターンだけでなく現在の構成のモジュールと定義も使います。

- `direct(P)` 同士は、P と Q をモジュールのパターンとして `exact(P)` と `exact(Q)` のように比べます。
- `direct(P)` と `direct` でない対象 Q では、Q が P の部分木全体を含むなら `direct(P)` がより具体的です。
  それ以外は、現在の構成のモジュールと定義のうち、それぞれに一致するものの集合を比べます。
  共通のものがなければ競合しません。Q の集合が `direct(P)` の集合に含まれる（同じ集合を含む）なら Q がより具体的、
  `direct(P)` の集合が Q の集合に真に含まれるなら `direct(P)` がより具体的です。
  どちらでもなければ宣言エラーで、両方に一致するもののうち最小のパスを例として示します。

| 許可 | 禁止 | 結果 |
|---|---|---|
| `direct(crate::domain)` | `crate::domain` | 直下の定義を許可。`domain` 自身と子モジュールの配下は禁止 |
| `direct(crate::domain)` | `crate::domain::User` | `User` とその関連項目を禁止。直下の他の定義は許可 |
| `direct(crate::domain)` | `crate::domain::sub` | 重ならない（`sub` は子モジュール） |
| `direct(crate::**)` | `crate::**::sub` | 一部だけ重なれば宣言エラー（例 `sub` 直下の定義 `crate::domain::sub::f`） |

2行目は `User` とその関連項目がすべて `domain` の直下の定義に含まれるので、禁止の方が具体的です。
定義の有無で結果が変わるため、cfg で定義が変わると比較の結果も変わることがあります。
比較に使う集合は、モジュール、定義の一覧（モジュール直下の宣言、マクロ、トレイトの項目、列挙型のバリアント、
型固有の関連項目。ブロックの中に書いた `impl` の項目も含みます）、それに現在の構成の参照が指す自クレート内のパスです。
最後のものは、マクロの引数の中に書いた `crate::facade::User::NAME` のように、再公開を経由していて定義の一覧にないパスです。
規則はこうしたパスも判定するので、比較にも含めます。例えば `deny(direct(crate::facade))` と
`allow(crate::facade::User::NAME)` は、このパスへの参照があれば `allow` の方が具体的です（`forbid` との重なりの検査でも同じです）。
そのため `direct` を含む比較に限り、参照の追加で結果が変わることがあります。
同じ結論の規則や、交わらない規則は競合しません。

`forbid`、`deny_transitive`、`acyclic` はこの優先順位の対象外です。

## 一時的な例外を指定する（expect）

本来は違反になる依存がまだ残っているときは、`allow` の代わりに `expect` で例外を書きます。
その例外を必要とする参照がなくなると警告するので、例外の消し忘れを防げます。

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::legacy);
        expect(crate::legacy::session, reason = "Issue #123 の移行完了まで一時的に許可");
    }
}
```

- `allow` は恒久的な許可です。
- `expect` は、それがなければ違反になる参照が存在することを期待した例外です。

`expect(対象, ..., reason = "...")` は `allow` を書ける場所すべて（`outgoing`、`incoming`、分類付きの `outgoing(...)`・`incoming(...)`、
`incoming(item = ...)`、`incoming(deep)`）に書けます。対象は1つ以上必要で、`expect()` は宣言エラーです。`reason` は任意です。

判定では `allow` と同じに扱います。

- 一致した参照を許可します。
- 同じ階層の `deny` との[具体性の比較](#同じ階層で例外を指定する)に `allow` と同じく加わります。
  `deny` より狭ければ例外になり、同じ集合や一部だけ重なる場合は宣言エラーです。
- `forbid` と重なれば宣言エラーです。`forbid` は `expect` でも解除できません。
- `deny_transitive` と `acyclic` は解除しません。

`expect` は、次の両方を満たす検査（1つの参照の1つの方向の判定）が1つでもあれば「充足」です。

1. その `expect` が参照に一致し、検査の結果が許可である。
2. 全ての `expect` を無いものとして同じ検査をやり直すと、結果が禁止になる。

2 では1つだけでなく全ての `expect` を外します。同じ参照を覆う `expect` が2つあるとき、どちらも充足とするためです。

| 状況 | 結果 |
|---|---|
| 親が `deny(crate::legacy)`、子が `expect(crate::legacy)`、参照あり | 充足 |
| 同じ階層に `allow_only(crate::a)` と `expect(crate::legacy)`、参照あり | 充足（外すと既定で禁止） |
| どこも禁止していないのに `expect(crate::legacy)`、参照あり | 未充足（外しても禁止にならない） |
| `deny(crate::legacy)` と `expect(crate::legacy::x)`、`x` への参照なし | 未充足 |
| 同じ階層に `allow(crate::legacy)` と `expect(crate::legacy)`、上位で禁止、参照あり | 未充足（外しても `allow` が許可する） |
| 親に `expect`、子に同じ対象の `allow`、参照あり | 親の `expect` は未充足（子で判定が決まり、親は調べない） |

未充足の `expect` は `unfulfilled_expect` として警告します（[宣言の警告](#宣言の警告)）。`check_strict` と `--strict` ではエラーです。
理由があれば次の行に表示します。

```text
unfulfilled_expect: src/ui/mod.rs:9: expect(crate::legacy::session) in crate::ui: no reference needs this exception
  reason: Issue #123 の移行完了まで一時的に許可
```

充足した `expect` は違反も `unfulfilled_expect` も出しません。宣言そのものへの警告（対象の一部が存在しない `unknown_target`、同じ `expect` を2つ書いた `redundant_rule` など）は、充足していても報告します。
`inspect` が返す `RuleInfo::excused` は、その `expect` が充足された検査の数です
（`expect` 以外の規則では 0）。1つの参照が複数の方向で `expect` を必要とすれば、方向ごとに数えます。
`for(...)` の `expect` は選ばれたモジュールごとに判定するので、例外が要らなくなったモジュールごとに警告します。

## 対象外のパスの既定（default、allow_only）

```rust
import_guard::architecture! {
    outgoing {
        default(local, deny);
        default(external, allow);
        allow(crate::vos, crate::usecases);
        deny(::std::fs);
    }
    incoming { default(deny); allow(crate::app); }
}
```

`default` は、同じ階層の明示的な `allow` と `deny` のどれにも一致しなかったパスの判定です。
パターンではないため、具体性の比較には加わらず、明示的な規則より常に後に使います。
上の例では `vos` と `usecases` 以外の自クレート内のモジュール、および `std::fs` を禁止し、それ以外の外部パスを許可します。

| 書き方 | 対象 |
|---|---|
| `default(deny)`、`default(allow)` | `outgoing` では自クレート内と外部の両方。`outgoing(種類)` では自クレート内の定義。`incoming` では利用元のモジュール |
| `default(local, deny)`、`default(local, allow)` | 自クレート内のパス |
| `default(external, deny)`、`default(external, allow)` | 外部パス。分類なしの `outgoing` だけに書けます |

`incoming` と `incoming(種類)` の利用元は常に自クレートのモジュールなので、`default(external, ...)` は宣言エラーです。
`outgoing(種類)` も自クレート内の定義だけを照合するので、`default(external, ...)` は宣言エラーです。
引数は上の形だけを受け付けます。分類なしの `incoming` と各 `incoming(種類)`、分類なしの `outgoing` と各 `outgoing(種類)` の既定は互いに独立です。利用の種類（`implement`、`construct`）の既定も同じです。

既定はパスの種類（自クレート内・外部）ごとに階層を決めます。例えば子が `default(local, allow)` だけを持つ場合、
自クレート内のパスは子の既定で許可し、外部パスは親の階層の規則と既定で判定します。

同じモジュール・同じ方向（`outgoing` と `incoming` は分類ごと）・同じパスの種類に、異なる既定を宣言すると宣言エラーです。
実際の参照がなくても、別の `architecture!` 呼び出しや `for(...)` で選ばれた規則同士でも報告します。同じ既定の重複は許します。

### allow_only は既定の省略形

`allow_only(a, b)` は、対象に含まれるパスの種類ごとの `default(..., deny)` と `allow(a, b)` を合わせた省略形です。

| 書き方 | 同じ意味 |
|---|---|
| `allow_only(crate::vos)` | `default(local, deny); allow(crate::vos);` |
| `allow_only(::std)` | `default(external, deny); allow(::std);` |
| `allow_only(crate::vos, ::std)` | `default(deny); allow(crate::vos, ::std);` |
| `allow_only()` | `default(deny);`（`outgoing` では外部パスも禁止。`outgoing(種類)` では自クレート内の定義だけ。`incoming` では利用元のモジュール） |

そのため `allow_only(a); allow_only(b);` や `allow_only(a); allow(b);` は記述順や宣言の分け方にかかわらず
`a` と `b` の両方を許可します。同じ種類のパスに明示的な `default(..., allow)` を書くと、省略形の `deny` と競合して宣言エラーです。
`rules` ビューや `inspect` では `allow_only` の名前のまま表示し、対象外として禁止した参照もその規則の判定として数えます。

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
`allow_only` と `default` は指定した種類のパスだけを制限します。
例えば `allow_only(crate::vos)` は外部依存を制限せず、`allow_only(::std)` は自クレート内の依存を制限しません。
`outgoing` の空の `allow_only()` は、境界を越える自クレート内の依存と外部依存をすべて禁止します（`default(deny)` と同じ）。
子の `editor` に `outgoing { default(local, allow); }` を加えると、子の明示的な規則に一致しない自クレート内の依存は、
親の `deny(crate::stores)` ではなく子の既定で許可されます。外部パスは引き続き親の規則で判定します。

パスは `crate::`、宣言位置からの `self::` と `super::`、外部の `::` で始めます。
`use` と同じ `{...}` でパスの末尾をまとめて書けます（[複数のモジュールを選ぶ](#複数のモジュールを選ぶ)）。
モジュールや型は配下も含みます。`exact(...)` はパスの完全一致で、`direct(...)` はモジュール直下の定義を表します。

| 記述 | 一致する対象 |
|---|---|
| `crate::domain` | `domain` とその配下すべて |
| `exact(crate::domain)` | `domain` モジュールそのもの（`use crate::domain;` など） |
| `direct(crate::domain)` | `domain` の直下で定義された定義と、その関連項目・バリアント |
| `exact(crate::domain::User)` | `User` 型そのもの。関連関数などは含まない |
| `crate::domain::User::*` | `User` の関連項目 |
| `exact(crate::domain::User::new)` | `new` そのもの |

`crate::domain` に一致するものは、`exact(crate::domain)`、`direct(crate::domain)`、子モジュールの配下の3つに重なりなく分かれます。

- `direct(M)` は M 自身にも、M の子モジュールにも、子モジュールの中の定義にも一致しません。
  M 直下の型の関連項目（`M::User::new`）とバリアントには一致します。
- `direct` の中にも `*`・`**`・グループを書けます。`direct(crate::*)` は各トップレベルモジュールの直下の定義です。
  パターンはモジュールと照合するので、型を指す `direct(crate::domain::User)` は何にも一致しません。
- `direct` は定義を指すので、`outgoing` と `outgoing(種類)` の `allow`・`expect`・`allow_only`・`deny`・`forbid`、および `deny_transitive` にだけ書けます。
  `incoming` の対象は利用元のモジュールなので、`incoming` の `direct(...)` は宣言エラーです。
- 外部クレートのモジュール構造は読み込まないため、`direct(::std::fs)` のような外部パスも宣言エラーです。

std のマクロは `::std::println` のように std のパスで照合します。規則の対象に書いた `::println` は
`::std::println` と読み替えます（`exact(::println)` も同様）。std に同名のモジュールがある `::vec`、`::panic`、`::env` は
モジュールを含まないよう `exact(::std::vec)` などとして扱います。宣言の表示や警告には読み替えた後のパスが出ます。
読み替えるのは std のマクロ名1段だけのパスなので、`matches` など同名のクレートは `::matches` 全体ではなく
`::matches::assert_matches` のように2段以上で指定してください。

## 上書きできない禁止（forbid）

`deny` は同じ階層のより狭い `allow` や子の規則で例外を作れます。
`forbid` は例外を作れない禁止で、宣言したモジュールとその全ての子孫に適用します。

```rust
mod app {
    import_guard::architecture! {
        outgoing { forbid(crate::stores, ::std::fs); }
        incoming { forbid(crate::plugins); }
        incoming(fn) { forbid(crate::ui); }
    }
    mod editor {
        import_guard::architecture! {
            outgoing { default(allow); allow(crate::vos); }
        }
    }
}
```

```mermaid
flowchart LR
    E["app::editor"] -.->|親の forbid で禁止（既定より先）| S["stores"]
    E -->|子の allow で許可| V["vos"]
    P["plugins"] -.->|forbid で禁止| A["app（宣言元）"]
```

- `outgoing`（自クレート内と外部）、`outgoing(種類)`（自クレート内の定義）、`incoming`、`incoming(種類)` に書けます。対象の書き方は `allow` や `deny` と同じで、`exact`、`*`、`**` も使えます（`direct` は `outgoing` と `outgoing(種類)` だけ）。
- 空の `forbid()`、`default(forbid)`、推移的な版はありません。到達の禁止には `deny_transitive` を使います。
- 判定では、宣言元と祖先の `forbid` を明示的な規則や既定より先に調べます。一致すれば、より狭い `allow`、子の `allow`、`allow_only`、`default(allow)` に関係なく禁止です。
  複数の階層の `forbid` に一致した場合は、最も近い階層の規則を判定として表示し、他も使用済みとして数えます。
- `forbid` を宣言したモジュールの部分木の内側だけで完結する依存には、他の規則と同じく適用しません。
- `incoming` と各 `incoming(種類)` は独立しています。例えば `incoming(fn)` の `forbid` は、分類なしの `incoming` の `allow` と競合しません。
  `outgoing` と各 `outgoing(種類)` も同じです。

### 宣言時の検査

同じ階層または祖先の `forbid` と、同じ方向の明示的な `allow` や `allow_only` の対象を比べます。
`for(...)` と `self::`・`super::` を解決した後のパスで、`forbid` を宣言したモジュールの部分木の外に
両方に一致するパスが1つでもあれば宣言エラーです。実際の参照がなくても報告します。
狭い、広い、同じ、一部だけ重なる、のいずれも競合です。エラーには両方の宣言位置と、重なるパスの例を示します。

| `forbid` を置く場所 | `allow` を置く場所 | 例 | 結果 |
|---|---|---|---|
| `app` | `app` | `forbid(crate::stores)` と `allow(crate::stores::cache)` | 宣言エラー |
| `app` | `app::editor` | `forbid(crate::stores)` と `allow_only(crate::stores)` | 宣言エラー |
| `app` | `app::editor` | `forbid(::std::fs)` と `allow(::std)` | 宣言エラー（`::std::fs` で重なる） |
| `app` | `app::editor` | `forbid(crate::plugins::*)` と `incoming { allow(crate::**::extra); }` | 宣言エラー（`crate::plugins::extra`） |
| `app` | `app::editor` | `forbid(crate::**::secret)` と `allow(crate::app::**)` | 許可（重なりは `app` の内側だけ） |
| `app::editor` | `app` | `forbid(crate::stores::cache)` と `allow(crate::stores)` | 許可（子の `forbid` が優先） |
| `app` | 兄弟の `web` | `forbid(crate::stores)` と `allow(crate::stores)` | 許可（`web` には適用しない） |
| `app` | `app` | `forbid(crate::stores)` と `default(allow)` | 許可（既定は代替の判定で、`forbid` を解除しない） |

どちらかの対象が `direct(...)` の場合は、パターンではなく現在の構成の定義と、参照が指す自クレート内のパスで重なりを調べます
（[具体性の比較](#同じ階層で例外を指定する)と同じ集合です）。
`forbid` を宣言したモジュールの部分木の外で定義され、両方に一致するものが1つでもあれば宣言エラーで、
そのうち最小のパスを例として示します。例えば `forbid(direct(crate::infra))` と子の `allow(crate::infra::query)` は、
`infra` の直下に `query` があれば宣言エラーです。両方に一致する定義がまだなければエラーにしません。

通常の `deny` の具体性の比較や、子の規則による例外は変わりません。`forbid` は `deny` の具体性の比較にも加わりません。

## 規則に理由を付ける（reason）

規則に `reason = "..."` を付けると、その規則の違反に理由を表示します。違反した人に、代わりにどう書けばよいかを伝えるために使います。

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::stores, reason = "UIからの状態変更はRequestを経由すること");
        forbid(::reqwest, ::hyper, reason = "HTTP通信はclients層に集約する");
        default(local, deny, reason = "依存先は明示的に許可する");
    }
    acyclic(reason = "components は一方向に依存させる");
}
```

- `allow`、`expect`、`allow_only`、`deny`、`forbid`、`deny_transitive`、`default`、`acyclic` に書けます。
- 値は空でない文字列リテラルです。通常の文字列と raw 文字列（`r"..."`、`r#"..."#`）が使えます。
  バイト文字列、C 文字列、接尾辞付きのリテラル、文字列以外の値は宣言エラーです。
- 引数の最後に1つだけ書けます。後ろのカンマは任意です。`deny(reason = "...", crate::a)` のように対象より前に書いた場合や、
  `reason` を2つ書いた場合は宣言エラーです。
  `acyclic` だけは引数が全て名前付きなので、`acyclic(reason = "...", depth = 1)` のように `depth` より前にも書けます。
- 対象のない `allow_only(reason = "...")`、`default(deny, reason = "...")`、`acyclic(reason = "...")` も書けます。
- 1つの規則に1つの理由で、規則の全ての対象で共有します。判定には影響しません。
  規則の表示（`deny(crate::stores)` など）にも含めないので、理由だけが違う同じ規則は `redundant_rule` として報告します。

理由は、違反の1行目の次に2スペースの字下げで `reason: 文字列` と表示します。理由のない規則には理由の行を表示しません。

```text
src/widgets/editor.rs:24: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores) at src/widgets/mod.rs:8
  reason: UIからの状態変更はRequestを経由すること
```

| 診断 | 表示する理由 |
|---|---|
| 直接の違反 | 判定した規則（`deny`、`forbid`、`allow_only`、`default(..., deny)`）の理由。親の階層の規則で決まった場合は親の規則の理由 |
| `deny_transitive`、`acyclic` の経路の違反 | その規則の理由。経路の各段より前に表示します |
| `unused_allow` | その `allow` の理由 |
| `unfulfilled_expect` | その `expect` の理由 |
| 競合・宣言エラー・その他の警告 | 表示しません |

- `allow` と `expect` の理由は違反には表示しません。`unused_allow` と `unfulfilled_expect` のほかは `cargo import-guard graph --format json` の `rules` で確認できます。
- 同じモジュール・同じ方向で同じ既定を複数の規則が宣言している場合（`default(local, deny)` が2つ、`allow_only` が2つ、
  `allow_only` と `default(deny)` など）、違反に表示する規則は最初の規則のままで、理由は宣言順で最初に理由を持つ規則のものです。
- 1つの節に `acyclic` を複数書いた場合は、それぞれが別の規則で、理由も規則ごとです。
- 文字列に改行を含めた場合、2行目以降は4スペースの字下げで続けます。ソース上の改行が CRLF でも、理由の中の改行は LF として扱います。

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
for issue in &issues {
    println!("{issue}");
}
```

`analyze` は違反と宣言エラーを `Vec<Diagnostic>` で返します。`analyze_with_warnings` はエラーと警告の組
`(Vec<Diagnostic>, Vec<Diagnostic>)` を返します。どちらもファイル、行、列、本文の順に並び、同じ内容の診断は1件にまとめます。
`inspect` の `Analysis::errors`、`Analysis::warnings` も同じ診断です。

`Diagnostic` は次の情報を持ちます。

| フィールド | 内容 |
|---|---|
| `level` | `Level::Error` または `Level::Warning` |
| `code` | 診断の種類。`Code::name()` は `outgoing`、`incoming`、`acyclic`、`deny_transitive`、`declaration`（パースと解決の失敗）、`conflict`（規則同士の競合）、または lint 名を返します。`outgoing(種類)` の違反は `outgoing`、`incoming(種類)` の違反は `incoming` です。利用の種類の違反も向きで決まります。`incoming(item = ...)` の違反は `incoming` です |
| `message` | 位置を含まない本文。競合と `redundant_rule` だけは、相手の規則を `ファイル:行` 付きで本文に含みます |
| `location` | 主位置。違反では参照、経路の違反では最初の段の参照、宣言エラーではエラーのあるトークン、競合では本文で先に挙げた規則、警告では規則です |
| `rule` | 対応する規則の `Analysis::rules` の添字 |
| `notes` | 補足。`rule`（規則の宣言と位置）、`reason`（規則の `reason = "..."` の文字列。位置なし）、`step`（経路の各段。その段を作った参照の位置と、参照元と参照先のモジュール）があります。`reason` は対応する `rule` の直後に入ります |

`Location` はファイル、開始の行と列、終了の行と列を持ちます。行と列は 1 始まりで、列は文字数、終了位置は範囲に含みません。
参照の位置は、参照の最初のトークンからその構文の終わりまでです。
規則の位置は `architecture!` の呼び出し位置ではなく、規則の操作名（`deny`、`default`、`acyclic` など）です。
複数行の宣言でも規則ごとの行を指し、同じ行に並べた規則は列で区別できます。
`for(...)` で複数のモジュールに展開した規則は、どのモジュールでも同じ位置です。`for(...)` 自体の位置は `for` キーワードです。
同じ行に同じ定義への参照が2つあれば、列の違う2件の `Diagnostic` として返します。JSON のスパンと `rendered` の列で区別できます。
`Display` は列を出力しないため2件は同じ文字列になります。文字列を並べる出力（`check` の panic と `cargo:warning`、
`cargo import-guard graph` の標準エラーと JSON の `errors`・`warnings`、JSON でない `cargo import-guard check`）は、
`display_lines` を通して同じ行を1回だけ出力します。

`Display` は `check` が出力する文字列で、1行目は種類ごとに次の形です。位置は `ファイル:行` で、列は出力しません。
2行目以降には、2スペースの字下げで `reason` の補足を `reason: 文字列`、`step` の補足を `参照位置: 参照元 -> 参照先` と並べます
（[規則に理由を付ける](#規則に理由を付けるreason)を参照）。
build.rs の `check` は警告を1行ごとに `cargo:warning=` として出力するので、理由の行も別の Cargo 警告になります。

| 種類 | 1行目 |
|---|---|
| 直接の違反 | `参照位置: 参照元 -> 参照先 violates 規則の宣言 at 規則位置` |
| 経路の違反 | `a -> b -> ... violates 規則の宣言 at 規則位置` |
| 宣言エラー | `位置: 本文` |
| 競合 | `本文` |
| 警告 | `lint名: 規則位置: 本文` |

規則の宣言は `outgoing deny(crate::stores)`、`outgoing(inherent, fn) deny(crate::domain)`、`incoming(struct, enum) allow_only(crate::a)`、`outgoing default(local, deny)`、
`acyclic()`、`acyclic(depth = 1)` のように、方向と操作と対象を宣言どおりに示します。
`acyclic(depth = N)` の経路はまとめた後のモジュールの列で、各段の `step` は実際の参照元と参照先のモジュールです
（[循環依存を禁止する](#循環依存を禁止する)を参照）。
`deny_transitive` の経路は、最後の要素をモジュールではなく規則に一致した定義にします
（例 `crate::entities -> crate::vos -> crate::clients::Client violates outgoing deny_transitive(crate::clients) at src/lib.rs:4`）。

外部パスとみなす範囲は呼び出し方で変わります。

| 呼び出し方 | cfg | 外部クレート名 | 未解決のパスの扱い |
|---|---|---|---|
| build.rs の `check`、`check_strict` | build.rs の `CARGO_CFG_*` | 不明（Cargo は build.rs に渡しません） | 先頭が自クレートの名前でなければ外部パスとして照合 |
| `analyze`、`inspect` | 引数の `CfgOptions` | 不明 | 同上 |
| `inspect_with` の `Options::externs` | 引数の `CfgOptions` | 呼び出し側が指定 | 下記の絞り込みを適用 |
| `cargo import-guard check` | rustc の実際のコマンドライン | rustc の `--extern` | 下記の絞り込みを適用 |
| `cargo import-guard graph` | `rustc --print cfg` と feature | `cargo metadata` の依存関係 | 下記の絞り込みを適用 |

外部クレート名が分かる場合、未解決のパスは use の展開、自クレートの名前、prelude とマクロの表、glob の候補を
調べた後、先頭がリンクするクレートの名前であるときだけ外部パスとして照合します。リンクするクレートは
`--extern` の名前（`alias = { package = "..." }` なら別名）、`core`、`alloc`、`proc_macro`、`test`、
`#![no_std]` でなければ `std`、およびクレートルートの `extern crate` です。
例えば derive が生成した型（`ConfigBuilder::new`）、自クレートのモジュールから glob import した名前、
`use std::*;` の後の `fs::metadata` の `::fs::metadata` は外部依存とみなしません。
glob の候補も同じく、先頭がクレートでない候補を除きます（`use std::collections::*;` の候補は `std` から始まるので残ります）。
例外が2つあります。`::name::...` と絶対パスで書いたパスは、クレートを指定する意図とみなし、
知らない名前でも外部パスとして照合します。1段だけのマクロ名・属性名（`legacy!` など）は
`#[macro_use]` で読み込んだマクロの可能性があり、クレート名を持たないため、`::name` として照合します。

ルートの親ディレクトリ以下の Rust ファイルを単一の Edition 2024 クレートとして読み込みます。
専用の src ディレクトリにルートを置いてください。宣言マクロ単体では検査しません。

自クレートの定義は rust-analyzer の HIR で追跡します。外部クレートは読み込まず、
未解決のパスを同じファイル内の use に基づいて照合するため、誤検出や見落としがあり得ます。
標準ライブラリも読み込みません。代わりに Edition 2024 の prelude の名前（`Option`、`Some`、`Vec`、`String`、
`Into`、`drop` など）を表で持ち、import していない prelude の名前を `std` の公開パスとして照合します。
例えば `Vec::new` は `::std::vec::Vec::new`、`Option<String>` は `::std::option::Option` と `::std::string::String` です。
`u16::MAX` のようにプリミティブ型から始まるパスと、ジェネリック引数（`T::from`、`F::Output`）や
自クレートの型・モジュールから始まる未解決のパス（derive で実装した `AppConfig::default` など）は外部依存とみなしません。
同じ名前の use や自クレートの定義は prelude より優先します。
`#![no_std]`（有効な `cfg_attr` 内を含む）のクレートでは core の prelude の名前とマクロを `::core::...` として照合し、
`Vec` や `println!` などの alloc と std の名前は prelude とみなしません。規則の `::assert` も `::core::assert` と読み替えます。
パターンに1段だけで書いた `None` は束縛として解析されるため照合しません。
メソッド呼び出しは HIR で解決できる場合に検査します。型情報の不足や暗黙の呼び出しで見落としがあり得ます。
マクロ名は検査しますが、展開結果、ワイルドカードによる個別の再公開、
cfg_attr や生成コードは網羅しません。規則の対象のパスの存在確認は[警告](#宣言の警告)として行います。

可視性指定は依存に含めません。解決できない1段だけの名前（式、型、パターン、serde 属性の関数名と型名）は、
外部からの import、glob import の候補、prelude の名前のいずれでもない限り外部依存とみなしません。
prelude の名前は位置によらず std への依存です。`Option<String>` も式の `Some(x)` や `drop(x)` も `::std::...` として照合します。
マクロ名と、`tokio::spawn(..)` のように use なしで書いた2段以上のパスは外部依存とみなします。
import していない std のマクロ（`println!`、`vec!`、`assert!` など std の直下にあるもの）は `::std::println` などの
std のパス、それ以外のマクロ（`#[macro_use]` で取り込んだ `info!` など）は `::info` として照合します。
use で取り込んだマクロや自クレートの `macro_rules!` は std のマクロより優先します。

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

有効な構成でどの依存にも一致しなかった `allow(...)` は、規則ごと（`for(...)` では選ばれたモジュールごと）に
`check` が `unused_allow` 警告として報告します。他の警告は[宣言の警告](#宣言の警告)を参照してください。

### 兄弟モジュール同士の依存を禁止する

`for(*)` と `super::*` を組み合わせると、同じ親を持つモジュールが互いに依存することを禁止できます。
例えば `features` の下の各 feature は `shared` を使ってよいが、他の feature を直接使ってはいけない、という方針です。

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

```mermaid
flowchart TD
    A["features::auth"] --> S["shared"]
    B["features::billing"] --> S
    C["features::profile"] --> S
    A -. 禁止 .-> B
    B -. 禁止 .-> C
    C -. 禁止 .-> A
```

図の破線は例です。どの feature からどの feature への依存も禁止します。

- `for(*)` は `features` の子モジュール（`auth`、`billing`、`profile`）をそれぞれ選びます。
  `super::*` は選ばれたモジュールから解決するので、どの子でも `crate::features::*` になります。
- 宣言元の部分木の内側で完結する参照には規則を適用しません。`auth` に適用した `deny(crate::features::*)` は `auth` 自身とその配下
  （`auth::a` から `auth::b` など）を制限せず、他の feature への依存だけを禁止します。
- 規則は子孫にも継承するので、`auth::b` から `crate::features::profile` への依存も違反です。
- `crate::features::*` は `features` 直下の名前1段とその配下です。`features` モジュール自身（`use crate::features;`）と
  `crate::shared` には一致しません。

| 参照 | 判定 |
|---|---|
| `features::auth` → `crate::features::billing::Invoice` | 違反 |
| `features::auth::b` → `crate::features::profile::load` | 違反 |
| `features::auth` → `crate::shared::Clock` | 許可 |
| `features::auth::a` → `features::auth::b::help` | 許可（`auth` の部分木の内側） |
| `features::auth` → `crate::features::Registry` | 違反（下記） |

```text
src/features/mod.rs:26: crate::features::auth -> crate::features::billing::Invoice violates outgoing deny(crate::features::*) at src/features/mod.rs:4
  reason: feature 同士は直接依存しない。共有するものは shared に置く
```

`crate::features::*` は、`features/mod.rs` に直接定義した項目（`crate::features::Registry` とその関連項目）にも一致します。
これを許可するには、同じ `outgoing` に `allow(direct(super));` を足します。
`direct(super)` は `features` 直下の定義だけを指し、`deny(super::*)` より具体的なので、競合の宣言エラーにはなりません。

```rust
// features/mod.rs
import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "feature 同士は直接依存しない。共有するものは shared に置く");
            allow(direct(super));
        }
    }
}
```

`for(...)` の `allow` が使われたかどうかは、選ばれたモジュールごとに調べます。`features` 直下の定義を使わない feature があると、
その feature について `unused_allow: ...: unused allow(direct(crate::features)) in crate::features::profile` を警告します。
警告を避けるには、`for({auth, billing}) { outgoing { allow(direct(super)); } }` のように、必要な feature だけを選んで許可します。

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

`for(...)` の `{...}` は候補を並べるグループです。パスのどの段にも書け、後ろにパスを続けられます。
グループの中には `infra::{db, cache::{hot, cold}}` のようにパスや入れ子のグループも書けます。
`for(...)` のパスは宣言位置からの相対パスです。`crate`、`self`、`super`、`::` で始めると宣言エラーになります
（グループの中のパスも同じです。グループの中で単独の `self` は、下の対象と同じくグループの直前までのパスを表します）。
`for(...)` はグループを展開した glob のどれかに一致するモジュールを選びます。
`unmatched_selector` は、展開した glob がどれも一致しないときだけ報告します。

規則の対象にも `use` と同じグループを書けます。

```rust
import_guard::architecture! {
    outgoing {
        deny(
            crate::infra::{db, http, filesystem},
            ::std::{fs, net, process},
            ::tokio::{fs, net},
        );
        allow_only(crate::{
            domain::{entities, value_objects},
            application::ports,
            shared,
        });
    }
}
```

- 対象のグループはパスの最後にだけ書けます。`crate::{a, b}::c` は宣言エラーです。
- グループの前には接頭辞（`crate`、`self`、`super`、`::`）が必要です。`::{std, tokio}` は書けますが、
  `{crate::a, ::std}` は宣言エラーです。グループの中のパスを `crate`、`super`、`::` で始めることはできません。
- グループの中の `self` は、グループの直前までのパスを表します。`crate::a::{self, b}` は `crate::a` と `crate::a::b` です。
  `self` の後ろにパスは続けられません。直前のパスがない `::{self}` や `for({self, a})` は宣言エラーです。
- 空のグループ `{}` は宣言エラーです。
- `exact(crate::a::{b, c})` は `exact(crate::a::b)` と `exact(crate::a::c)` です。`direct(...)` も同じです。
- グループは宣言を読む時点で、左から順に深さ優先で複数の対象に展開します。上の `deny` は
  `deny(crate::infra::db, crate::infra::http, crate::infra::filesystem, ::std::fs, ...)` と書いたのと同じ1つの規則です。
  判定、具体性の比較、`forbid` との重なりの検査、警告、診断や `graph` の表示は、展開後の対象ごとに行います。
  `self` と `super` は展開した後に宣言元から解決します。
- 1つの規則の中で同じ対象が重なった場合は1つにまとめます（`self::a` と `crate::m::a` のように、解決後に同じになる対象も含みます）。
  グループで書いた規則と、同じ対象を個別に書いた別の規則は `redundant_rule` になります。

規則の優先度は `for` が選んだモジュールを基準に決まります。
同じモジュールを選ぶ複数の規則とそこに直接書いた規則は同じ階層で比較します。
上の例で `stores::terminal_image` に `outgoing { allow(exact(::image::DynamicImage)); }`
と書くと、子の許可が優先されます。他の image の型には親の禁止が引き続き適用されます。

## テストの除外と厳格な検査

`#[test]`、`#[tokio::test]` など属性パスの末尾が `test` の項目は検査から除外します。
未使用の `allow` や未充足の `expect` を含む警告もビルド失敗にする場合は、build.rs で次の関数を使います。

```rust
import_guard_build::check_strict("src/main.rs");
```

通常の `check` では警告として報告し、ビルドは失敗しません。特定の構成だけで使う例外には
宣言側にも対応する `#[cfg(...)]` を付けてください。

## 宣言の警告

効果のない宣言を、`lint名: 規則位置: 内容` の形式で報告します。
`check` は Cargo 警告として出力し、`check_strict` はエラーにします。
`analyze_with_warnings` はエラーと警告の組を、`inspect` は `warnings` を、どちらも `Diagnostic` で返します（[解析範囲](#解析範囲)を参照）。
警告の `code` は `Code::Lint("unused_allow")` のように lint 名を持ちます。
`cargo import-guard graph` は標準エラーに `warning:` として出力します。
規則位置はその規則の操作名の行です。`unmatched_selector` は `for` キーワードの行を指します。
`incoming(item = ...)` の範囲への `unknown_target` は、`item = ` の直後の対象の行を指します。
`no_declarations` はクレート全体への警告なので位置を持たず、内容の先頭にクレートルートのパスを示します。
同じ `architecture!` の中で同じ対象を複数の規則に書いた場合、`unknown_target` は最初の規則だけに報告します。

| lint | 報告する条件 |
|---|---|
| `unused_allow` | 有効な構成でどの参照にも一致しなかった `allow(...)` |
| `unfulfilled_expect` | 有効な構成でどの参照にも必要とされなかった `expect(...)`（[一時的な例外を指定する](#一時的な例外を指定するexpect)）。一致する参照がない場合も含みます |
| `unknown_target` | 自クレート内の対象に一致するモジュールも定義もない。`incoming` と `direct(...)` の対象はモジュールだけと照合します |
| `unmatched_selector` | `for(...)` が選ぶモジュールがない |
| `ineffective_rule` | 構造上どの参照にも適用されない規則（下記） |
| `no_declarations` | 有効な `architecture!` 呼び出しが1つもない |
| `redundant_rule` | 同じモジュール・方向・操作で、対象の集合（`default` ではパスの種類と判定）が同じ規則が重複している |

`unknown_target` は関連項目、列挙型のバリアント、`exact`、`*`、`**` を含めて、
`self`・`super`・`for` を解決した後のパスで照合します。外部パスは照合しません。
存在するが使われていない対象への `deny` は正常な宣言として扱います。
`direct(P)` は P に一致するモジュールがなければ報告します。モジュールがあれば、直下に定義がなくても報告しません。
`incoming(item = ...)` の範囲の対象は、`outgoing` の対象と同じくモジュールと定義の両方と照合します。
宣言元のモジュールごとに、規則のない空のブロックでも報告します。範囲に一致するものがなくても、ブロックの中の規則には他の警告を通常どおり適用します。
cfg で無効なモジュールや定義は存在しないものとして扱うため、構成によって警告が変わります。

`ineffective_rule` は次の場合に報告します。

- モジュール自身の部分木内の依存には、その宣言は適用されません。そのため、部分木の内側だけを対象にした `allow`、`deny`、`forbid`
  （例えばクレートルートの `outgoing { deny(crate::domain); }` や `deny(self::inner)`）は効果がありません。
  `direct(P)` が部分木の内側かどうかは、P の部分木全体で判定します。
- `incoming` の利用元は常に自クレートのモジュールなので、外部パスを対象にしても効果がありません。
- `outgoing(種類)` は自クレート内の定義だけを照合するので、外部パスを対象にしても効果がありません
  （例 `outgoing(fn) { deny(::std::fs); }`、`outgoing(fn) { allow_only(::std); }`）。
- `default` と `allow_only` は対象外のパスも判定するため、対象が部分木の内側でも境界外への依存を制限します。
  効果がないと判定するのは、既定を持つパスの種類が全くない場合だけです（例 クレートルートの `default(local, deny)`、
  `incoming { default(deny); }`、自クレート内だけを対象にした `allow_only`、`incoming` で外部パスだけを対象にした `allow_only`）。
  ルートの `outgoing` で外部パスの既定を持つ規則（`default(deny)`、`default(external, ...)`、`allow_only(::std)`、空の `allow_only()`）は有効です。
- `incoming(deep)` はサブモジュールのないモジュールでは適用される参照があり得ません。他の分類と併記した規則（`incoming(deep, construct)`）は、
  `incoming(deep)` の分だけを報告し、残りの分類にはほかの警告を通常どおり適用します。
- `acyclic()` と `acyclic(depth = N)` はサブモジュールのないモジュールでは循環を作れません。`deny_transitive` は経路が部分木を出入りできるため報告しません。

`redundant_rule` は対象の順序や `crate::x` と `crate::x::**` のような同じ集合の書き分けを同一とみなします。
`direct(P)` 同士は P のパターンが同じ集合を表すとき同一とみなします。`direct(...)` とそれ以外の対象は、
現在の構成で同じ定義に一致していても同一とみなしません。
選ぶモジュールの集合が同じ宣言同士だけを比較します。
`acyclic` は深さが同じもの同士だけを比較します（`acyclic()` と `acyclic(depth = 1)` は重複ではありません）。
同じ規則を3つ以上書いた場合は、2つ目以降のそれぞれを、最初に重複した規則を相手として1件ずつ報告します。
`incoming(item = ...)` の規則は、範囲が同じ規則同士だけを比較します。
`allow_only` 同士は和集合なので、対象が交わらなくても警告しません。
`default` と `allow_only` は `unused_allow` の対象外で、対象を持たない `default` は `unknown_target` にもなりません。
`expect` にも `unused_allow` は出しません。一致する参照がない `expect` は `unfulfilled_expect` です。
`redundant_rule` は `expect` 同士も比べます。`allow` と `expect` は別の操作なので、対象が同じでも重複とはみなしません。

1つの規則には最も根本的な警告だけを出します。例えば対象が存在しない規則は `ineffective_rule` と
`redundant_rule` の対象から外します（`unused_allow` は報告します）。
`unknown_target` か `ineffective_rule` を報告した `expect` には、`unfulfilled_expect` を重ねて出しません。
`unfulfilled_expect` と `redundant_rule` は別の事柄なので、両方に当たる `expect` には両方を報告します。
宣言にエラーや競合がある場合は、どの警告も出しません。

### 限界

- 判定は現在の構成の宣言と定義だけに基づきます。実際の参照の有無からは推測しません。
  他の構成でだけ存在する対象は、その構成でだけ解析すれば警告されません。
- フィールドと再公開した名前は定義として数えません。
  再公開した名前を対象にした規則は、通常のコードの参照が定義元で照合されるため実際にも一致しません。
  マクロの引数の中に書いたパスは書いたとおりに照合するので、再公開した名前の規則が一致することがあります。
  その場合も `unknown_target` は報告します。
- `redundant_rule` は2つの規則の組だけを調べます。親モジュールの規則との重複や、
  `default(deny)` に含まれる `default(local, deny)` のような包含は報告しません。

## 宣言マクロの別名

```rust
use import_guard::architecture as arch;
arch! { outgoing { deny(::std::process); } }

mod domain {
    use import_guard::{architecture as rules, other};
    rules! { incoming { deny(crate::ui); } }
}
```

`architecture!` とパスの末尾が `architecture` の呼び出しに加え、同じモジュールで
`import_guard::architecture` を別名で import した名前を宣言として扱います。グループ化した `use` も使えます。
別名はそのモジュールだけで有効です。子や兄弟のモジュール、他のクレートの `architecture` の別名、
同じグループの他の名前は宣言とみなしません。`architecture` を別名にする `use` 自体は依存に含めません。

## マクロ・属性内の依存

マクロ引数に直接書いたパスと呼び出しをトークンから拾います。
`.` の直後の名前（`v.len()` などのメソッド呼び出しやフィールド）は拾いません。
1段だけの `name(...)` 呼び出しは通常のコードと同じく、import した名前、glob import の候補、prelude の名前だけを照合します。
prelude の型・トレイト・列挙子（`Vec`、`None` など）は呼び出しでなくても照合します。
先頭がプリミティブ型、またはマクロの呼び出し位置から見えるジェネリック引数や自クレートの定義であるパスは外部依存とみなしません。
`name!` はマクロ名として、std のマクロなら `::std::name`、それ以外は `::name` を照合します。
外部クレート名が分かる場合も、1段だけのマクロ名は `::name` のまま照合します。
serde 属性の `with`、`serialize_with`、`deserialize_with`、`default`、
`skip_serializing_if`、`getter` はパスとして、`from`、`try_from`、`into`、
`remote` は型として文字列を解析します。`with` の1段だけの名前（`with = "serde_bytes"`）は
クレート名の可能性があるため外部パスとして照合します。診断位置はマクロや属性の先頭です。

外部パスでは `r#` を取り除き、同じファイルの `extern crate ... as ...` も参照します。
外部の glob import は公開名の一覧を取得できないため、未解決のパスに
各 glob の接頭辞を付けた候補も照合します。マクロ固有の構文や複数の glob が
混在する場合は誤検出や見落としがあり得ます。

マクロ引数の中の自クレートのパスは解決せず、書いたとおりのパスで照合します。定義の一覧にあるパスと一致すれば、
その定義の種類（`outgoing(種類)` と `incoming(種類)`）で検査します。`path!` の形ならマクロ、それ以外はマクロ以外の定義と照合します。再公開を経由したパスや、`#[macro_export]` のマクロを
`vec![crate::m!()]` のようにクレートルートのパスで呼んだものは、定義の一覧にないため種類がなく、
`outgoing(macro)` や `incoming(macro)` などの対象になりません。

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

### モジュールのまとまりの単位で循環を調べる（acyclic(depth = N)）

`acyclic()` はモジュールを1つずつ調べます。次の依存では、どのモジュールも循環していませんが、
`a` と `b` は互いに依存しています。

```mermaid
flowchart LR
    subgraph A[Layer A]
        A1[a::one]
        A2[a::two]
    end
    subgraph B[Layer B]
        B1[b::one]
        B2[b::two]
    end
    A1 --> B1
    B2 --> A2
```

`acyclic(depth = N)` は、宣言したモジュールから N 段目までのモジュールに、それより深いモジュールをまとめてから循環を調べます。

```rust
// src/lib.rs
import_guard::architecture! {
    acyclic(depth = 1);
}
```

```text
crate::a -> crate::b -> crate::a violates acyclic(depth = 1) at src/lib.rs:2
  src/a/one.rs:3: crate::a::one -> crate::b::one
  src/b/two.rs:5: crate::b::two -> crate::a::two
```

- N は 1 以上の整数リテラルです。`depth = 0`、負の数、接尾辞付きのリテラル（`1usize`）、整数以外は宣言エラーです。
- `reason` と併記できます。順序は問いません（`acyclic(depth = 1, reason = "...")`、`acyclic(reason = "...", depth = 1)`）。
  同じ名前を2回書くと宣言エラーです。
- 調べる単位は、宣言したモジュール自身、その子孫のうち N 段目までの各モジュール、N 段目のモジュールにまとめた
  それより深いモジュールです。ルートで `depth = 1` なら `crate`、`crate::a`（`crate::a::one` と `crate::a::two` を含む）、`crate::b` です。
- 両端が宣言したモジュールの部分木にある参照だけを使います。まとめた結果、両端が同じ単位になる参照は使いません。
  それ以外は `acyclic()` と同じで、直接の依存が許可されていても数え、再公開も含めます。
- 1行目の経路はまとめた後の単位です。各段には、その段を作った実際の参照を1つ、参照元と参照先のモジュールとともに示します。
  同じ段に参照が複数あれば、位置（ファイル、行、列の順）が最も前のものを示します。`acyclic()` でも同じ基準で選びます。
- `acyclic()` と `acyclic(depth = N)` は別の検査で、どちらも他方を含みません。1つの単位の中の循環（`a::one → a::two → a::one`）は
  `depth = 1` では見えず、上の図のような単位の間の循環は `acyclic()` では見えません。
  両方を調べるには `acyclic(); acyclic(depth = 1);` のように並べます。1つの宣言に複数書いた `acyclic` はそれぞれ別の規則です。
- 宣言したモジュール自身も1つの単位です。ルートに置いた場合、`lib.rs` の `pub use a::X;` と `a` の中からの `crate::Error` の参照は
  循環になります。`acyclic()` でも同じです。
- `for(features) { acyclic(depth = 1); }` は `features` の子同士の循環を調べます。`features` の外を通る経路は数えません。

`inspect` の `RuleInfo::depth` は N（`acyclic()` と他の規則では `None`）です。`PathViolation::path` はまとめた後の単位の列、
`PathViolation::steps` は各段の実際の参照元と参照先のモジュールの組で、`acyclic()` と `deny_transitive` では `path` の隣り合う組と同じです。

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

- `outgoing` にだけ書けます。対象は自クレート内のモジュールや定義です。
  `exact(crate::clients::Client)` なら、最後の参照がその型に一致する経路を調べます。
  `direct(crate::clients)` なら、最後の参照が `clients` 直下の定義に一致する経路を調べます。
- 起点は宣言範囲内の全モジュールです。再公開を含め、禁止先のモジュールごとに最短経路を1つ、各参照位置とともに報告します。
- 通常の直接依存の規則とは独立しています。子の `allow(crate::vos)` で経由先を許可しても、到達禁止は解除されません。
- モジュール単位で経路を調べます。実際に呼び出される関数や外部クレートの内部は追跡しません。

## 導入の方式とビルド時間

検査を実行する方式は2つあります。宣言の書き方と判定は同じです。

| 方式 | 準備 | 検査のタイミング |
|---|---|---|
| build.rs | ビルド依存に import-guard-build を追加し、build.rs から `check` を呼ぶ | `cargo build`、`cargo check`、`cargo test` など、build.rs が動くたび |
| CLI | `cargo install --path cargo-import-guard` を1回実行する。build.rs とビルド依存は不要 | `cargo import-guard check` を実行したとき（[cargo check で検査する](#cargo-check-で検査するcargo-import-guard-check)） |

build.rs 方式は、import-guard-build が依存する rust-analyzer のクレート（`ra_ap_*`）を、検査するプロジェクトのビルド依存としてコンパイルします。
初回のビルドと、`cargo clean` や依存の更新の後のビルドがその分だけ長くなります。
これを避けたい場合は CLI 方式を使います。CLI 方式では `ra_ap_*` を導入時に1回コンパイルするだけで、プロジェクトのビルドには加わりません。

### 実測値

このリポジトリの [demo](demo/)（39 行、宣言2つ）で測った結果です。数値は測定日と環境に依存します。目安として読んでください。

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

### 測定の手順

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

## cargo check で検査する（cargo import-guard check）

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

### キャッシュと再実行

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

### 限界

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
`incoming(item = ...)` の規則も同じ矢印で描き、ラベルに範囲を `incoming(item = crate::domain::User::new) allow_only` のように示します。

| ビュー | 内容 |
|---|---|
| `rules`（既定） | 宣言した規則。どの参照にも一致しなかった規則には「(未使用)」を付けます。別の規則が先に判定した参照でも、対象に一致すれば使用済みです。`expect` は `allow` と同じ許可の線で描いてラベルを `expect` とし、未充足なら「(未使用)」の代わりに「(未充足)」を付けます。`for(...)` は六角形のノードから選ばれたモジュールへの `selects` 線で示し、一致するモジュールがない `for` も表示します。`allow_only()` は覆うパスの種類ごとに「(境界外の自クレート)」と（`outgoing` では）「(外部クレート)」への禁止の破線、`default(...)` はパスの種類ごとに「(境界外の自クレート)」または「(外部クレート)」への許可の実線か禁止の破線、`acyclic()` と `acyclic(depth = N)` は宣言どおりのノードの注記、`forbid` は暗い赤の太い破線（JSON の `style` は `forbid`）、`deny_transitive` は紫の太い破線です |
| `dependencies` | 実際の参照。モジュールの組ごとの参照数と違反数を示します。違反を含む組は赤の太線です。`acyclic()`、`acyclic(depth = N)`、`deny_transitive` の違反経路の各段にも注記を付けます。`acyclic(depth = N)` の段は、まとめた後の単位ではなく、段を作った実際の参照元と参照先のモジュールの組に付けます |
| `effective` | 参照の有無にかかわらず、全てのモジュールの組と外部パスのグループに対する実効判定。outgoing・incoming・outgoing(種類)・incoming(種類) を親の規則と具体性を含めて判定し、組全体を「明示許可」「一部明示許可」「混在」「禁止」「制約なし」に分類します。各方向の内訳（例 `[in:許可 out(fn):禁止 in(inherent):禁止]`）も表示します。分類ごとの内訳は `out(種類)` と `in(種類)` で向きを区別します。利用の種類の内訳（`out(construct)`、`in(implement)` など）も表示しますが、組全体の分類には含めません。`incoming(item = ...)` は、定義に一致した範囲の判定をまとめて `in(item)` として表示し、組全体の分類に含めます（JSON の `direction` は `incoming(item)`）。`incoming(deep)` は、それを宣言したモジュールの真の子孫を定義元とする組にだけ `in(deep)` として表示し、組全体の分類には含めません。`deny_transitive` の制約は紫の破線、`acyclic()` と `deny_transitive` の実際の違反経路は赤の太線で、直接の判定とは別の線です |

`effective` では、定義元のモジュール自身と、そこに定義された項目（構造体、列挙型とバリアント、トレイトとその項目、型固有の関連項目、関数など）を
1つずつ参照したとみなして判定します。例えば型は使えても `User::new()` は禁止される組は「混在」です。
外部パスは、規則に書いた具体的な外部パスのうち最も長いもの（なければクレート名）でまとめます。
外部クレートは読み込まないため、外部パスとそのまとめ方は use とパスの綴りからのヒューリスティックな推定です。
そのパス自身、その配下の任意の名前（`exact` だけで書かれたパスを除く）、実際に参照したパスを判定します。
外部パスの既定（`default(external, ...)`、`default(deny)` など、外部パスを含む `allow_only`、`outgoing` の空の `allow_only()`）がある場合は、
規則にも参照にも現れないクレートを `::*` のグループとして判定します。
`default` による許可と禁止も、明示的な規則と同じく「明示許可」「禁止」などに数えます。
仮想的な参照には利用の種類がないので、`implement` と `construct` の規則は組全体の判定に含めません。
代わりに、定義元のモジュールに該当する定義がある組にだけ、利用の種類ごとの内訳を付けます。
`implement` はトレイト、`construct` は構造体・共用体・列挙型（とそのバリアント。バリアントのない列挙型を含む）が該当し、その定義をその形で利用したときの判定を示します。
`incoming(item = ...)` は、判定する定義ごとに、その定義に一致する範囲の判定を組全体の判定に含めます。
`--kind` を指定した場合も、その種類の定義に一致する範囲は含めます。
内訳の `in(item)` は、範囲がどれかの定義を許可または禁止した組にだけ付けます。
仮想的な参照には書かれたパスもないので、`incoming(deep)` の規則も組全体の判定に含めません。
代わりに、`incoming(deep)` を宣言したモジュールの真の子孫を定義元とする組に、内訳 `in(deep)` を付けます。
これは定義元のモジュールを名指しした参照（`定義元::名前`）に対する判定です。利用元が宣言元の部分木の内側にある組では「制約なし」です。
`--include-unconstrained` を付けない場合、制約がなく参照もない組は描きません。

JSON の `rules` の各要素は、`default` に `{"action": "deny", "domains": ["local"]}` のような既定を持ちます。
`allow_only` は省略形として設定する `deny` の既定を、既定を持たない規則は `null` を示します。
`reason` は規則の `reason = "..."` の文字列で、なければ `null` です。Mermaid と DOT のラベルには理由を出しません。
`excused` はその `expect` が充足された検査の数で、`expect` 以外の規則では 0 です。
`depth` は `acyclic(depth = N)` の N で、`acyclic()` とほかの規則では `null` です。
違反経路（`paths` の各要素）は、`path` に経路（`acyclic(depth = N)` ではまとめた後の単位）、`steps` に各段の実際の参照元と参照先
（`{"from": ..., "to": ...}`）、`locations` に各段の参照位置を持ちます。
参照（dependencies の `samples` の各要素）は、`kind` に定義の種類、`usage` に利用の種類（`"implement"`、`"construct"`、なければ `null`）、
`named` に書かれたパスが名指ししたモジュールの配列（外側から順。なければ空）を持ちます。

### フィルタ

フィルタは元のパスで適用し、その後で `--depth` がモジュールをまとめます。
例えば `--focus crate::ui::editor --depth 1` は editor の線だけを残して `crate::ui` として描きます。

| オプション | 効果 |
|---|---|
| `--depth N` | `crate` から N 段より深いモジュールをまとめます。まとめた組の判定が異なる場合は「混在」です |
| `--focus crate::domain` | そのモジュールか子孫に接する線だけを残します |
| `--kind trait`（分類を指定します。定義の種類は `trait`、`inherent`、`fn`、`struct`、`enum`、`union`、`type`、`const`、`static`、`macro`、利用の種類は `implement`、`construct`、ほかに `deep`。`--kind inherent,macro` のように複数指定可） | rules は分類なしの規則と該当する分類の `incoming(...)`・`outgoing(...)` の規則（`incoming(item = ...)` の規則は除きます）、dependencies はその種類の定義への参照、effective はその種類の定義に対する判定だけを示します。利用の種類を指定すると、dependencies はその利用の参照だけに絞り、effective はその利用に該当する種類の定義（`implement` は `trait`、`construct` は `struct`・`enum`・`union`）に対する判定を示します。`deep` を指定すると、rules は `incoming(deep)` の規則を残し、dependencies は `incoming(deep)` の検査を受けた参照（`checks` に `incoming(deep)` がある参照）だけに絞ります。サブモジュールを名指ししただけで、どの `incoming(deep)` も適用されなかった参照は含めません。`deep` は定義の種類を選ばないので、effective は `deep` だけを指定した場合は指定なしと同じ組を判定します。複数指定した場合は、いずれかの分類に一致するものを残します |
| `--deny-only` | 禁止を含む規則（`allow`、`expect`、`default(..., allow)` 以外）、違反のある参照、「禁止」「混在」の組と推移制約だけを示します |
| `--violations` | 実際に違反した規則、違反を含む組、違反経路だけを示します。違反は `--kind` と `--local-only` で絞った参照から数えます。dependencies では違反を含む組の参照数は違反以外も含む総数です |
| `--local-only` | 外部パスのノードと線を全てのビューから除きます。大きなクレートで Mermaid の線の上限（標準500本）に当たる場合に使います |
| `-o FILE` | 標準出力の代わりにファイルへ書きます |

### 解析する Cargo の対象

`cargo metadata` で対象を選びます。`--manifest-path`、`-p/--package`、`--lib`、`--bin NAME` を指定できます。
指定がなければカレントディレクトリのパッケージのライブラリ、なければ唯一のバイナリを解析します。
cfg は `rustc --print cfg`（`--target TRIPLE` で変更可）と、`--features`、`--all-features`、`--no-default-features` から求めた
パッケージ内の feature で決めます。build.rs から呼ぶ `check` と同じく test は除外します。

外部クレート名は、`cargo metadata --offline --locked`（指定した feature 付き）で解決した依存関係の
`resolve.nodes[].deps[].name`（別名を含む、コード中で使う名前）から、通常の依存だけを取ります。
ネットワークに接続せず Cargo.lock も書き換えません。Cargo.lock がない、更新が必要、
依存のソースが未取得などで解決できない場合は、宣言した依存の名前（別名、または `-` を `_` にしたパッケージ名）を使い、
その旨を標準エラーに出力します。この場合、パッケージ名とライブラリ名が異なる依存は外部クレートとみなされません。
バイナリを解析する場合は同じパッケージのライブラリも加えます。解決のための `cargo metadata` は数百 ms かかります。

### 限界

- 解析範囲と精度は `check` と同じです（単一クレートとして読み込む、外部クレートは読み込まない、マクロ展開を網羅しない等）。
  ただし外部クレート名を使って外部パスを絞り込むため、外部パスは `cargo import-guard check` と一致し、build.rs の `check` より少なくなることがあります。
- feature は対象パッケージの `[features]` 内の含意だけを解決します。依存先の feature や `dep:` の有効化は cfg に影響しません。
  プロファイル（`--release` 相当）は選べず、`debug_assertions` などは `rustc --print cfg` の既定値に従います。
- 宣言にエラーや競合がある場合、判定は表示できません。rules と dependencies は描きますが、判定と未使用の表示は省き、エラーを標準エラーに出力します。
- effective の判定は既存の定義と仮想的な参照に対するものです。マクロ・属性内のパスや再公開の経路そのものは区別しません。
  `--kind` で指定した種類の定義がないモジュールは、その種類の仮想的な定義で判定します。
- `deny_transitive` の紫の線は、経路があれば禁止されるという制約です。実際の違反は赤の違反経路で示します。
- `acyclic()` と `acyclic(depth = N)` は組ごとの判定を持たないため、ノードの注記（`acyclic()`、`acyclic(depth = 1)`）と違反経路だけで示します。`--kind` を付けると違反経路は表示しません。
- 大きなクレートで effective を全組描くと図が大きくなります。`--depth`、`--focus`、`--local-only` で絞ってください。

## 判定の過程を表示する（cargo import-guard explain）

規則が増えると、ある参照がなぜ許可・禁止されるのかを追いにくくなります。
`explain` は、利用元のモジュールと参照先のパスを受け取り、その参照に該当する検査と、検査ごとにたどった階層・一致した規則・結果を表示します。
コードに参照を書く必要はありません。判定には `check` が実際の参照に使うのと同じ関数を使うので、同じ参照をコードに書いたときの `check` の結果と一致します。

```sh
cargo import-guard explain --from crate::widgets::editor --to crate::stores::Store
```

```text
Decision: DENY

Source: crate::widgets::editor
Target: crate::stores::Store (struct, defined in crate::stores)

outgoing: DENY
  crate::widgets::editor
    no rules
  crate::widgets
    allow_only(crate::stores, crate::domain)   matched, overridden by deny(crate::stores::Store)   src/widgets/mod.rs:3
    deny(crate::stores::Store)                 matched, more specific                              src/widgets/mod.rs:4
    => denied by deny(crate::stores::Store) at src/widgets/mod.rs:4
       reason: 状態の変更は Request を経由する

incoming: unconstrained
  crate::stores
    no rules

outgoing(struct): unconstrained
  crate::widgets::editor
    no rules
  crate::widgets
    no rules

incoming(struct): unconstrained
  crate::stores
    no rules
```

| オプション | 意味 |
|---|---|
| `--from <MODULE>` | 利用元のモジュール（必須）。`crate` から書きます。存在しなければエラーで、同じ名前のモジュールか、存在する祖先の子モジュールを候補として示します |
| `--to <PATH>` | 参照先（必須）。`crate` で始まるローカルのパスか、`::` で始まる外部パス。`self`・`super` は利用元から解決し、`r#type` は `type` と読みます（規則の対象と同じ） |
| `--as <分類>` | 利用の種類（`implement`、`construct`）と `deep` を仮定します。`--as construct,deep` や繰り返しで複数指定できます。分類のない `--as=` はエラーです |
| `--format <text\|json>` | 既定は `text` |
| Cargo の対象 | `graph` と同じです（`--manifest-path`、`-p`、`--lib`、`--bin`、`--features`、`--all-features`、`--no-default-features`、`--target`） |

`--to` は次の順で解釈します。

1. 現在の構成にある定義のパスなら、その定義です。定義元のモジュールと種類が決まり、`outgoing(種類)`・`incoming(種類)` の検査も行います。
   `Type::new` のような関連項目や列挙型のバリアントも定義です。
2. モジュールのパスなら、そのモジュール自身への参照です（種類なし）。
3. どちらでもないローカルのパスは、パスを含む最も内側のモジュールにある種類のない定義とみなして判定し、
   `Note: no definition found for ...; judged by the path alone` と注記します。
4. 外部パスは `outgoing` だけを調べます。

`--as` の仮定は次のとおりです。

- `implement`・`construct` は、定義の種類にかかわらず、その利用の参照とみなして `outgoing(利用の種類)`・`incoming(利用の種類)` の検査を加えます。
- `deep` は、定義元のモジュールを名指ししたパスで書いたとみなします（[`named`](#incoming-で公開窓口を強制するincomingdeep) に定義元のモジュールとその祖先が入ります）。
  `incoming(deep)` の検査は、この仮定があり、定義元の祖先に `incoming(deep)` を宣言したモジュールがあるときだけ表示します。
  `--as deep` がなければ、`use` した名前だけで書いた参照と同じく、どのモジュールも名指ししない参照です。
- 外部パスには利用の種類も書かれたモジュールもないので、`--as` を付けるとエラーです。

### 出力の読み方

- 1行目は総合の結果です。禁止した検査が1つでもあれば `DENY`、なければ許可した検査が1つ以上あれば `ALLOW`、どの検査も判定しなければ `UNCONSTRAINED` です。
- 検査は[判定フロー](#複数の規則があるときの判定フロー)の順（`outgoing`、`incoming`、`outgoing(種類)`、`incoming(種類)`、`outgoing(利用の種類)`、`incoming(利用の種類)`、
  定義に一致する `incoming(item = ...)`、`incoming(deep)`）に、その参照に該当するものを全て並べます。
- 検査ごとに、たどったモジュールを子から親の順に並べます。`outgoing` 側は利用元から、`incoming` 側は定義元から上にたどります。
  その方向の規則がないモジュールは `no rules`、規則はあるがどれも一致せず既定もないモジュールは `no matching rule` です。
- 一致した規則は1行ずつ、規則・何が起きたか・位置の順に示します。複数の対象が一致した規則も1行です
  （`deny` は、解除されなかった対象があればその対象で、なければ解除された対象で示します。JSON の `target` がその対象です）。

| 表示 | 意味 |
|---|---|
| `matched, decides` | この規則が階層の判定を決めた |
| `matched, more specific` | 同じ階層のより広い規則より具体的なので、この規則が決めた |
| `matched, not lifted by an allow` | 一致した `allow` があるが、この `deny` を解除しなかった。定義のないパス（`--to` の解釈 3）でだけ表示します。対象の具体性は存在する定義で比べるので、どちらが具体的とも言えない場合があるためです |
| `matched, overridden by deny(...)` | 一致したが、同じ階層のより具体的な `deny` が優先された |
| `matched, overridden by forbid(...) of <モジュール>` | 一致して階層の判定を決めたが、`forbid` が優先された |
| `matched, lifted by allow(...)` | 一致した `deny` を、同じ階層のより具体的な `allow`・`allow_only`・`expect` が解除した |
| `matched, forbid cannot be overridden` | 最も近い階層の `forbid` に一致した。どの階層の許可や既定があっても禁止 |
| `matched` | 一致したが、同じ働きの規則が先にあった（2つめ以降の `allow`、遠い階層の `forbid` など） |
| `no explicit rule decides, default used` | 明示的な規則では決まらず、この規則（`default(...)` か `allow_only`）の既定で決まった |

- 階層が判定を決めた場合は `=> denied by ... at 位置`（許可なら `allowed by`、既定なら `by the default of ...`）と、規則に `reason` があればその理由を続けます。
  別の階層の `forbid` が優先された場合は `, but forbid(...) of <モジュール> denies` を付けます。
- 判定を決めた階層より上は `forbid` だけを調べます。その方向の規則がある上位のモジュールだけを
  `decided below: only forbid is checked here` として示し、一致した `forbid` がなければ `no matching forbid` です。
- 参照が部分木の内側で完結するために規則を適用しなかったモジュールは `skipped: reference stays inside this module's subtree`、
  `incoming(deep)` で deep でないために飛ばしたモジュールは `skipped: not a deep reference for this module` です。
  どちらも、その方向の規則があるモジュールだけを示します。
- `expect` が一致して検査を通った場合は、`expect` を全て外したときの結果を `expect:` の行に示します。
  外すと禁止になるなら `is needed here (fulfilled)`、ならないなら `is not needed here (unfulfilled)` です。
  `unfulfilled_expect` の警告は全ての参照を合わせて判断するので、この1件が不要でも警告が出るとは限りません。
- 利用元かその祖先の `deny_transitive` の対象に参照先が一致する場合は、最後に
  `Apart from the direct decision, rules forbid reaching the target over any path of references:` として列挙します。
  直接の判定（1行目）には含めません。`acyclic` は列挙しません。
- 利用元と定義元が同じモジュールなら、`References inside one module are not checked.` と表示して終わります。

規則の位置は、カレントディレクトリより下のファイルを相対パスで示します。

ライブラリからは `inspect` の結果に対して `Analysis::explain(&Query { source, target, assume })` を呼ぶと、同じ内容を `Explanation` として受け取れます。
宣言が無効な場合（`Analysis::valid` が `false`）、利用元のモジュールがない場合、パスや仮定が不正な場合は `Err` です。

### JSON

`--format json` は同じ内容を JSON で出力します（`import_guard_build::Explanation` の各フィールドに対応します）。

| キー | 内容 |
|---|---|
| `source`、`item`、`module`、`kind` | 利用元、判定したパス、定義元のモジュール（外部パスは `null`）、定義の種類（なければ `null`） |
| `guessed` | `--to` の解釈 3 で判定したか |
| `qualifier` | 関連項目やバリアントのパスで、その前の型・トレイト・列挙型が定義である場合、そのパス。なければ `null` |
| `also` | 同じパスを持つが説明しなかったもの。定義の種類の文字列か、モジュールを表す `null` |
| `same_module` | 利用元と定義元が同じモジュールか。`true` なら `checks` は空 |
| `usages`、`deep` | `--as` で仮定した利用の種類と `deep` |
| `decision` | `"DENY"`、`"ALLOW"`、`"UNCONSTRAINED"` |
| `checks` | 検査の配列。`direction`、`verdict`、`layers`、`expects`（一致して検査を通した `expect`）、`without_expects`（それらを外したときの判定。なければ `null`） |
| `transitive` | 該当する `deny_transitive` の規則 |

`layers` の各要素は `owner`、`declared`（その方向の規則があるか）、`above`（下の階層が決めた後で `forbid` だけを調べたか）、
`skipped`（`"subtree"`、`"not_deep"`、`null`）、`rules`、`outcome`（この階層の判定。なければ `null`）、`explained_by`（理由を持つ規則）を持ちます。
`rules` の各要素は `rule`、`target`（一致した対象。既定は `null`）、`effect`（`{"effect": "decided"}`、`"forbids"`、`"matched_only"`、`"default_used"`、
`{"effect": "overridden", "by": 規則}`、`{"effect": "lifted", "by": 規則}`）です。
判定は `{"verdict": "denied", "rule": 規則}`、`{"verdict": "allowed", "rule": 規則}`、`{"verdict": "unconstrained"}` のいずれかです。
規則は `{"id", "owner", "declaration", "location": {"file", "line", "column"}, "reason"}` に展開します。

### 終了コード

問い合わせなので、結果が `DENY` でも終了コードは 0 です。
引数の誤り、存在しない `--from`、無効な宣言（宣言エラーを標準エラーに出力します）は 2 です。
`cargo metadata` の失敗など対象を解決できない場合は、`graph` と同じく 1 です。

### 限界

- `--to` は定義そのもののパスです。再公開した名前（`pub use crate::data::Value;` に対する `crate::api::Value`）は定義ではないので、解釈 3 の扱いになります。
  コード中の `use crate::api::Value;` は定義 `crate::data::Value` への参照として検査されるので、`--to crate::data::Value` を指定してください。
- 同じパスを持つものが複数ある場合（同名の関数とマクロ、マクロとモジュールなど）は、規則が指定できる種類を持つ最初の定義
  （[種類の一覧](#incoming-で定義の種類ごとに利用元を制限する)の順）を説明し、ほかは `Note: ... is also the path of ...` として注記します。選ぶ方法はありません。
- `--as implement`・`--as construct` は、定義の種類と合わなくても仮定どおりに検査します（関数への `construct` など、実際には起きない参照も問い合わせられます）。
- `--as deep` が仮定するのは、定義元のモジュールを通して書いたパスです。定義元より深いモジュールを通る再公開のパス
  （定義元が `domain` で、書いたパスが `crate::domain::internal::User`）で書いた参照は、`--to` に定義のパスを渡しても再現できません。
- `Type::member` の `Type` の部分（修飾子）としての検査は問い合わせられません。コードに `crate::b::S::new()` と書くと、`check` は `S::new` への参照とは別に
  `S` への参照も検査しますが、`--to crate::b::S::new` が示すのは前者だけです。この場合は
  `Note: a path written as ... also names crate::b::S, which check judges as a reference of its own` と注記するので、`--to crate::b::S` も確認してください。
  `--to` に型のパスを渡すと、型を直接参照したときの検査を示します。
  修飾子は `outgoing`・`incoming` の検査を受けず、`incoming(deep)` では member の定義元が宣言元の部分木の内側なら member の参照に任せますが、
  `incoming(deep)` は利用元だけで判定するので、member を `--to` に渡した結果と同じ判定になります。
- 解析範囲と Cargo の対象の扱いは `graph` と同じです。

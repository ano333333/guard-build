[English](../architecture.md)

# 宣言の書き方

規則は、モジュールの中に置いた `import_guard::architecture!` の呼び出しに書きます。
宣言を置いたモジュールが宣言元になり、規則は宣言元とその子孫に適用します。

```rust
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
    incoming { deny(crate::clients); }
}
```

マクロ自体は何にも展開しません。検査は build.rs の `check` か `cargo import-guard check` が行います（[導入の方式とビルド時間](setup.md)）。

## 節

`architecture!` の直下には次の節を書けます。

| 節 | 内容 |
|---|---|
| [`outgoing { ... }`](outgoing.md) | 宣言元から出る参照を、参照先で制限します |
| [`incoming { ... }`](incoming.md) | 宣言元の定義への参照を、利用元で制限します |
| [`outgoing(分類) { ... }`、`incoming(分類) { ... }`](kinds.md) | 定義の種類または利用の種類が一致する参照だけを制限します |
| [`incoming(item = 対象) { ... }`](incoming-item.md) | 範囲に一致する定義への参照だけを制限します |
| [`incoming(deep) { ... }`](incoming-deep.md) | 宣言元の子孫のモジュールを名指しした参照だけを制限します |
| [`for(セレクタ) { ... }`](for.md) | 選んだモジュールを宣言元として、中の節を適用します |
| [`acyclic(...)`](acyclic.md) | 宣言元の部分木の中の循環依存を禁止します |

`for(...)` の中には `outgoing`、`incoming`、`acyclic` を書けます。`for` の入れ子は宣言エラーです。

## 操作

`outgoing` と `incoming` のブロックの中には操作を書きます。

| 操作 | 書ける場所 |
|---|---|
| [`allow`](allow.md)、[`deny`](deny.md)、[`allow_only`](allow-only.md)、[`forbid`](forbid.md)、[`expect`](expect.md)、[`default`](default.md) | `outgoing`、`incoming`、分類付きの `outgoing(...)` と `incoming(...)`、`incoming(item = ...)`、`incoming(deep)` |
| [`deny_transitive`](deny-transitive.md) | 分類なしの `outgoing` |

どの操作にも [`reason = "..."`](reason.md) を付けられます。対象の書き方は[規則の対象](targets.md)にあります。
1つの参照に複数の規則が関わるときの決まりは[参照の判定](judgment.md)にあります。

## 図の読み方

各記事の図では、矢印は **利用元から定義元** に向かいます。実線は許可、破線は禁止です。

## 複数の宣言

1つのモジュールに `architecture!` を複数書けます。同じモジュール・同じ方向の規則は、呼び出しを分けても1つの階層として判定します。
`#[cfg(...)]` を付けた宣言は、その構成でだけ有効です。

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
同じグループの他の名前は宣言とみなしません。`architecture` を別名にする `use` 自体は参照に含めません。

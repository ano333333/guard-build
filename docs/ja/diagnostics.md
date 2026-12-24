[English](../diagnostics.md)

# 診断の形式とライブラリ API

## 関数

import-guard-build は次の関数を公開します。

| 関数 | 用途 |
|---|---|
| `check(root)` | build.rs から呼びます。違反と宣言エラーがあれば panic し、警告を `cargo:warning=` として出力します |
| `check_strict(root)` | `check` と同じですが、警告もエラーにします（[警告と厳格な検査](lints.md)） |
| `analyze(root, &cfg)` | 違反と宣言エラーを `Vec<Diagnostic>` で返します |
| `analyze_with_warnings(root, &cfg)` | エラーと警告の組 `(Vec<Diagnostic>, Vec<Diagnostic>)` を返します |
| `inspect(root, &cfg)` | 規則、参照、各方向の判定、実効判定を `Analysis` として返します |
| `inspect_with(root, &cfg, &options)` | `inspect` に `Options` を加えます。`Options::externs` に外部クレート名を渡せます（[外部パスとみなす範囲](analysis.md#外部パスとみなす範囲)） |
| `cargo_cfg(vars)` | `CARGO_CFG_*` の組から `CfgOptions` を作ります |
| `Analysis::explain(&query)` | 1つの参照の判定の過程を `Explanation` として返します（[`cargo import-guard explain`](cli-explain.md)） |

`check` は build.rs の `CARGO_CFG_*` から feature とターゲットを読み込み、test を除外します。
直接呼び出す場合は `analyze(root, &cfg)` に `CfgOptions` を渡します。
`inspect` の結果は [`cargo import-guard graph`](cli-graph.md) が使います。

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

`analyze` と `analyze_with_warnings` の結果は、どちらもファイル、行、列、本文の順に並び、同じ内容の診断は1件にまとめます。
`inspect` の `Analysis::errors`、`Analysis::warnings` も同じ診断です。

## Diagnostic

`Diagnostic` は次の情報を持ちます。

| フィールド | 内容 |
|---|---|
| `level` | `Level::Error` または `Level::Warning` |
| `code` | 診断の種類。`Code::name()` は `outgoing`、`incoming`、`acyclic`、`deny_transitive`、`declaration`（パースと解決の失敗）、`conflict`（規則同士の競合）、または lint 名を返します。`outgoing(種類)` の違反は `outgoing`、`incoming(種類)` の違反は `incoming` です。利用の種類の違反も向きで決まります。`incoming(item = ...)` の違反は `incoming` です |
| `message` | 位置を含まない本文。競合と `redundant_rule` だけは、相手の規則を `ファイル:行` 付きで本文に含みます |
| `location` | 主位置。違反では参照、経路の違反では最初の段の参照、宣言エラーではエラーのあるトークン、競合では本文で先に挙げた規則、警告では規則です |
| `rule` | 対応する規則の `Analysis::rules` の添字 |
| `notes` | 補足。`rule`（規則の宣言と位置）、`reason`（規則の `reason = "..."` の文字列。位置なし）、`step`（経路の各段。その段を作った参照の位置と、利用元と参照先のモジュール）があります。`reason` は対応する `rule` の直後に入ります |

`Location` はファイル、開始の行と列、終了の行と列を持ちます。行と列は 1 始まりで、列は文字数、終了位置は範囲に含みません。
参照の位置は、参照の最初のトークンからその構文の終わりまでです。
規則の位置は `architecture!` の呼び出し位置ではなく、規則の操作名（`deny`、`default`、`acyclic` など）です。
複数行の宣言でも規則ごとの行を指し、同じ行に並べた規則は列で区別できます。
`for(...)` で複数のモジュールに展開した規則は、どのモジュールでも同じ位置です。`for(...)` 自体の位置は `for` キーワードです。
同じ行に同じ定義への参照が2つあれば、列の違う2件の `Diagnostic` として返します。JSON のスパンと `rendered` の列で区別できます。
`Display` は列を出力しないため2件は同じ文字列になります。文字列を並べる出力（`check` の panic と `cargo:warning`、
`cargo import-guard graph` の標準エラーと JSON の `errors`・`warnings`、JSON でない `cargo import-guard check`）は、
`display_lines` を通して同じ行を1回だけ出力します。

## 文字列の形式

`Display` は `check` が出力する文字列で、1行目は種類ごとに次の形です。位置は `ファイル:行` で、列は出力しません。
2行目以降には、2スペースの字下げで `reason` の補足を `reason: 文字列`、`step` の補足を `参照位置: 利用元 -> 参照先` と並べます
（[`reason`](reason.md)を参照）。
build.rs の `check` は警告を1行ごとに `cargo:warning=` として出力するので、理由の行も別の Cargo 警告になります。

| 種類 | 1行目 |
|---|---|
| 直接の違反 | `参照位置: 利用元 -> 参照先 violates 規則の宣言 at 規則位置` |
| 経路の違反 | `a -> b -> ... violates 規則の宣言 at 規則位置` |
| 宣言エラー | `位置: 本文` |
| 競合 | `本文` |
| 警告 | `lint名: 規則位置: 本文` |

規則の宣言は `outgoing deny(crate::stores)`、`outgoing(inherent, fn) deny(crate::domain)`、`incoming(struct, enum) allow_only(crate::a)`、`outgoing default(local, deny)`、
`acyclic()`、`acyclic(depth = 1)` のように、方向と操作と対象を宣言どおりに示します。
`acyclic(depth = N)` の経路はまとめた後のモジュールの列で、各段の `step` は実際の利用元と参照先のモジュールです
（[`acyclic`](acyclic.md)を参照）。
`deny_transitive` の経路は、最後の要素をモジュールではなく規則に一致した定義にします
（例 `crate::entities -> crate::vos -> crate::clients::Client violates outgoing deny_transitive(crate::clients) at src/lib.rs:4`）。

## inspect の結果

各記事は `Analysis` の次の項目に触れています。

| 項目 | 内容 | 記事 |
|---|---|---|
| `Reference::checks` | 1つの参照が受けた検査の結果。[検査の順序](judgment.md#検査の順序)の順に入ります | [参照の判定](judgment.md) |
| `RuleInfo::excused` | その `expect` が充足された検査の数 | [`expect`](expect.md) |
| `RuleInfo::depth` | `acyclic(depth = N)` の N | [`acyclic`](acyclic.md) |
| `PathViolation::path`、`PathViolation::steps` | 経路の違反の経路と各段 | [`acyclic`](acyclic.md) |
| `Analysis::valid` | 宣言にエラーや競合がないか | [`cargo import-guard explain`](cli-explain.md) |

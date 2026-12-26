[English](../README.md)

# import-guard のドキュメント

import-guard の宣言の書き方、判定の規則、ツールの使い方を記事ごとに説明します。
概要と代表的な例は[リポジトリの README](../../README.ja.md) にあります。

## 導入

| 記事 | 内容 |
|---|---|
| [導入の方式とビルド時間](setup.md) | build.rs 方式と CLI 方式、ビルド時間の実測値 |
| [宣言の書き方](architecture.md) | `architecture!` の構造、書ける場所、マクロの別名 |

## 節

| 記事 | 内容 |
|---|---|
| [`outgoing`](outgoing.md) | 宣言元から出る参照を、参照先で制限する |
| [`incoming`](incoming.md) | 宣言元の定義への参照を、利用元で制限する |
| [分類](kinds.md) | `incoming(trait)`、`outgoing(fn)`、`incoming(construct)` など、定義の種類と利用の種類 |
| [`incoming(item = ...)`](incoming-item.md) | 特定の定義の利用元を制限する |
| [`incoming(deep)`](incoming-deep.md) | 公開窓口を経由しない参照を制限する |
| [`for(...)`](for.md) | 複数のモジュールに同じ規則を適用する |
| [`acyclic`](acyclic.md) | 循環依存を禁止する。`depth` でモジュールのまとまりの単位にする |

## 操作

| 記事 | 内容 |
|---|---|
| [`allow`](allow.md) | 一致した参照を許可する |
| [`deny`](deny.md) | 一致した参照を禁止する |
| [`allow_only`](allow-only.md) | 挙げた対象だけを許可し、同じ種類の他のパスを禁止する |
| [`default`](default.md) | 明示的な規則に一致しなかったパスの判定 |
| [`forbid`](forbid.md) | 例外を作れない禁止 |
| [`expect`](expect.md) | 必要でなくなると警告する一時的な例外 |
| [`deny_transitive`](deny-transitive.md) | 直接・間接の依存をまとめて禁止する |

## 共通の事項

| 記事 | 内容 |
|---|---|
| [規則の対象](targets.md) | パスの書き方、`exact`、`direct`、`*`、`**`、グループ |
| [`reason`](reason.md) | 規則に理由を付ける |
| [参照の判定](judgment.md) | 検査の順序、階層、親の規則と子の例外、具体性の比較、部分木の除外 |
| [警告と厳格な検査](lints.md) | 宣言の警告の一覧、`check_strict` と `--strict` |
| [解析範囲と限界](analysis.md) | 何を参照として読み取るか、外部パスの扱い、見落としと誤検出 |
| [診断の形式とライブラリ API](diagnostics.md) | `Diagnostic`、出力の形式、`analyze`、`inspect` |

## CLI

| 記事 | 内容 |
|---|---|
| [`cargo import-guard check`](cli-check.md) | `cargo check` と一緒に検査する |
| [`cargo import-guard graph`](cli-graph.md) | 規則、参照、実効判定を図と JSON で出力する |
| [`cargo import-guard explain`](cli-explain.md) | 1つの参照の判定の過程を表示する |
| [`cargo import-guard diff`](cli-diff.md) | base と比べて、制約が緩んだ箇所を報告する |

## 用語

各記事は次の用語を使います。英語の列は[英語版](../README.md)で使う語です。

| 日本語 | English | 意味 |
|---|---|---|
| 宣言元 | owner | 規則が適用されるモジュール。`for(...)` では選ばれた各モジュール |
| 節 | section | `outgoing { ... }`、`incoming { ... }`、`for(...) { ... }`、`acyclic(...)` |
| 操作 | operation | `allow`、`deny` など、節の中に書く規則の種類 |
| 対象 | target | 規則の引数に書くパス |
| 参照 | reference | コードから読み取った1つの利用。利用元のモジュールから参照先の定義へ向かいます |
| 依存 | dependency | モジュールの間の関係。1つ以上の参照が作ります |
| 利用元 | source module | 参照を書いたモジュール |
| 定義元 | defining module | 参照先の定義があるモジュール |
| 修飾子 | qualifier | `Type::member` の `Type` の部分 |
| 階層 | layer | 1つの宣言元、1つの方向（分類を含む）の規則の集まり |
| 部分木の除外 | subtree exemption | 宣言元の部分木の内側だけで完結する参照に、その宣言元の規則を適用しないこと |
| 分類 | category | `incoming(...)` と `outgoing(...)` の括弧に書く、定義の種類、利用の種類、`deep` |
| 定義の種類 | definition kind | 参照先が何の定義か（`trait`、`fn` など） |
| 利用の種類 | usage kind | 参照が定義をどう使っているか（`implement`、`construct`） |
| 範囲 | scope | `incoming(item = ...)` の `item = ` に書く対象 |
| 既定 | default | 明示的な `allow` と `deny` のどれにも一致しなかったパスの判定 |
| 具体性 | specificity | 対象が表すパスの集合の包含関係。狭い方が具体的です |
| 自クレート内のパス | local path | `crate::` で始まるパス |
| 外部パス | external path | `::` で始まる、他のクレートのパス |
| 子モジュール | child module | あるモジュールの直下のモジュール |
| 子孫 | descendant | あるモジュールの部分木にある、それ自身を除くモジュール |
| 宣言エラー | declaration error | 宣言のパースまたは解決の失敗 |
| 競合 | conflict | 規則同士の矛盾 |
| 構成 | configuration | 解析に使う cfg（feature とターゲット）の組 |
| 充足 | fulfilled | `expect` を必要とする参照があること |
| 単位 | unit | `acyclic(depth = N)` がまとめた後のモジュール |
| 公開窓口 | public entry | 外から参照するときに経由するモジュール |

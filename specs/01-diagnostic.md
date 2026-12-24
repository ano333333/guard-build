# 01 構造化した Diagnostic 型と規則の行位置

## 目的

違反・宣言エラー・警告は現在 `Vec<String>` で、`cargo-import-guard` は文字列から `file.rs:行` を探して位置を復元している（`diagnostic::location`）。
また規則の位置は `architecture!` の呼び出し位置で、どの規則かは行から分からない。
`reason`（02）と `explain`（12）の土台として、診断を構造化し、規則ごとの位置を持たせる。

## 型

`import-guard-build/src/diagnostic.rs` を新設し、`lib.rs` から公開する。

```rust
pub struct Location {
    pub file: String,   // 既存の site と同じ表記（解析時のパス）
    pub line: usize,    // 1 始まり
    pub column: usize,  // 1 始まり、文字数
    pub end_line: usize,
    pub end_column: usize, // 排他的
}

pub enum Level { Error, Warning }

pub enum Code {
    Outgoing,        // outgoing の違反（06 以降は分類付きも含む）
    Incoming,        // incoming の違反（分類付きも含む）
    Acyclic,
    DenyTransitive,
    Declaration,     // パース・解決の失敗
    Conflict,        // 規則同士の競合（具体性、既定、forbid との重なり）
    Lint(&'static str), // unused_allow など lint 名
}

pub struct Note {
    pub label: String,          // "rule" "reason" "step" など
    pub message: String,
    pub location: Option<Location>,
}

pub struct Diagnostic {
    pub level: Level,
    pub code: Code,
    pub message: String,        // 位置を含まない本文
    pub location: Option<Location>, // 主位置
    pub rule: Option<usize>,    // Analysis::rules の添字
    pub notes: Vec<Note>,
}
```

- `Code::name()` は `outgoing`、`unused_allow` などの名前を返す。表示は `import_guard::<名前>`。
- `Location` は `Display` で `file:line` を出す（列は出さない）。

## 位置

- 参照の位置: `extract.rs` の `location` クロージャを、行だけでなく開始・終了の行と列を返すように変える。
  対象は今と同じ「最初の非トリビアトークン」から、そのノードの終わりまで。
- 規則の位置: 各規則の操作名（`deny` など。`acyclic` は `acyclic`、`default` は `default`）の識別子の位置にする。
  - `proc-macro2` の `span-locations` feature を有効にし、`syn::parse_str` で得たスパンの行と列を使う。
  - `RawDeclaration` にトークン木の開き括弧の行と列を持たせ、文字列内の位置をファイル内の位置に換算する。
    1行目は開き括弧の列の分だけずらし、2行目以降は列をそのまま使う。
  - `span-locations` で位置が取れない場合は、実装者がトークン列を自前で走査して求める。
- `for(...)` の位置: `for` キーワードの位置。`Block` に `location: Location` を足す。`Block::site` は残す（呼び出し位置）。
- パースエラーの位置: `syn::Error::span()` を同じ換算でファイル内の位置にする。

`RuleInfo` に `location: Location` を足す。

## Analysis の変更

- `Analysis::errors`、`Analysis::warnings` を `Vec<Diagnostic>` にする。
- `analyze` は `Vec<Diagnostic>`、`analyze_with_warnings` は `(Vec<Diagnostic>, Vec<Diagnostic>)` を返す。
- `PathViolation::message: String` は削除し、対応する `Diagnostic` を `errors` に入れる。`PathViolation::locations` は `Vec<Location>` にする。
- `Reference::location` は `Location` にする。
- 並び順は（file, line, column, 本文）。同一内容は1件にまとめる。

## 文字列表現（`Display`）

build.rs の `check` の出力とスナップショットに使う。1行目の形は種類ごとに次のとおり。2行目以降は `notes` を2スペースの字下げで並べる。

| 種類 | 1行目 |
|---|---|
| 直接の違反 | `{参照位置}: {source} -> {item} violates {規則の宣言} at {規則位置}` |
| 経路の違反 | `{a} -> {b} -> ... violates {規則の宣言} at {規則位置}` |
| 宣言エラー | `{位置}: {本文}` |
| 競合 | 現在の文面のまま。ただし `at {site}` は規則位置にする |
| 警告 | `{lint名}: {規則位置}: {本文}` |

- 「規則の宣言」は `RuleInfo::declaration()`。例 `outgoing deny(crate::stores)`、`incoming(fn) forbid(crate::ui)`、`outgoing default(local, deny)`、`acyclic()`。
  現在の `violates outgoing forbid at` のような操作名だけの形はやめ、どの操作でも宣言全体を出す。
- `deny_transitive` は現在 `deny_transitive({item})` と一致した item を出している。これは宣言（`outgoing deny_transitive(crate::clients)`）に変え、一致した item は経路の最後の要素で分かるようにする。
- 経路の違反の各段は `Note { label: "step", message: "{from} -> {to}", location }` とし、`  {位置}: {from} -> {to}` と表示する。
- 具体性の競合メッセージにある `{dir:?}`（`Classified(Trait)` のような Debug 表記）は `dir.keyword()` に直す。

## 利用側

- `import-guard-build/src/lib.rs` の `build_check`: 警告は `cargo:warning={Display}`、エラーは `Display` を連結して panic。
- `cargo-import-guard/src/diagnostic.rs`:
  - `location()`（文字列からの位置の復元）を削除し、`Diagnostic` を直接受け取る。
  - JSON の `code` は `{"code": "import_guard::outgoing", "explanation": null}`。
  - 主スパンは `Location` の行と列。`byte_start`・`byte_end` はファイルを読んで求める（読めなければ 0）。
  - `notes` は `children` に `level: "note"` で入れる。位置があればスパンを付ける。
  - `rendered` は次の形。

    ```text
    error[import_guard::outgoing]: crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)
      --> src/ui.rs:24:9
       = note: rule defined at src/ui/mod.rs:8:9
    ```

  - `--strict` では警告を `Level::Error` にして出す（今と同じ）。
- `cargo import-guard graph` の標準エラー出力も `Diagnostic` から作る。
- `import-guard-build/tests/common/mod.rs` の `messages` は `Display` を使う。

## README

- 「宣言の警告」の「宣言位置は規則の行ではなく、`architecture!` の呼び出し位置です」を、規則の行を指す説明に直す。
- `analyze`・`analyze_with_warnings` の戻り値の説明を直す。

## 受け入れ条件

- 複数行にわたる `architecture!` で、2つ目以降の規則の違反・警告が、その規則の行を指す。1行に複数の規則を書いた場合は列で区別できる。
- `for(...)` で複数のモジュールに展開された規則は、どのモジュールの違反でも同じ規則位置を指す。
- パースエラーが、マクロの先頭ではなくエラーのあるトークンの行を指す。
- `cargo import-guard check --message-format=json` の出力に `code.code` と、行・列が正しい主スパンが入る。
- 既存スナップショットの変化が、行番号の変化と「規則の宣言」の追加だけである。

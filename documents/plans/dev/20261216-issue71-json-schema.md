# CLI の JSON 文書の JSON Schema と `kaseifu schema`（#71）

Last updated: 2026-12-16. Status: **実装済み**。issue #71 の推奨案（4 つの決定）
をそのまま採り、ここには実装で決めたことと、検証の届く範囲・届かない範囲を記録する。

## 1. owner の決定

| 決定 | 採った形 |
|---|---|
| 1. schema を置くか | `schemas/cli-<command>-<what>-v1.json` を 1 コマンド 1 ファイル置く。draft 2020-12、`$id`、`title`、`required` は既存 4 ファイルと同じ書き方。複数の形を出すコマンドは 1 ファイルの中で `oneOf` を使う。 |
| 2. schema の出し方 | `kaseifu schema <command>` が stdout に出す。何も書かない、`--format` は無視（`skill show` と同じ）。コマンド名が無い・知らない名前のときは exit 2 で、schema のあるコマンド名を stderr に並べる。schema は `src/schema.rs` に `include_str!` で埋め込む。 |
| 3. 実行全体の合計 | `cluster --format json` の上に `files`、`bytes`、`group_count`、`created_directories` を足す（追加のみ）。`files` / `bytes` は `upload` と同じ語。 |
| 4. 包み方 | 今のまま（`--format json` のキーは追加のみ、という約束を破らない）。1 つの表を `documents/reference/cli.md` に置き、各 schema が包み方を含む。 |

## 2. スキーマ一覧（20 ファイル）

| コマンド | schema ファイル | 1 ファイルに収めた形 |
|---|---|---|
| `inspect` | `cli-inspect-file-context-v1.json` | FileContext 1 形 |
| `discover`（hidden） | `cli-discover-candidates-v1.json` | 候補の配列 |
| `classify` | `cli-classify-decision-v1.json` | 決定 1 形 + 任意の `keywords` / `explanation` |
| `organize` | `cli-organize-run-v1.json` | レポート、`--select` の候補配列、`--to` の `organize_to`。outcome は `type` で 5 分岐、`rule` / `keywords` / `explanation` は任意。 |
| `move` | `cli-move-run-v1.json` | `{"move": {...}}` 1 形（1 パスだけのときに出るトップレベルキーは任意項目） |
| `cluster` | `cli-cluster-run-v1.json` | `{"cluster": {...}}` 1 形（新しい合計 4 キーを含む） |
| `upload` | `cli-upload-run-v1.json` | `{"upload": {...}}` 1 形 |
| `duplicates` | `cli-duplicates-run-v1.json` | `{"duplicates": {...}}` 1 形 |
| `undo` | `cli-undo-run-v1.json` | `{"undo": {...}}` 1 形 |
| `watch` | `cli-watch-line-v1.json` | 1 行 1 JSON の start と event を `watch.event` で分ける |
| `label`（alias `rename`） | `cli-label-report-v1.json` | 単体レポート、`--recursive` バッチ、管理（guidance / patterns / saved / deleted / default）を `rename.status` で分ける |
| `setup` | `cli-setup-report-v1.json` | 開始時の設定と終了時の要約を必須キーで分ける |
| `auth` | `cli-auth-report-v1.json` | status、set-key の 3 形、remove-key の 4 形を必須キーと値で分ける |
| `config` | `cli-config-report-v1.json` | `show` と `set`（`{"updated": ...}`） |
| `doctor` | `cli-doctor-report-v1.json` | 1 形 |
| `uninstall` | `cli-uninstall-report-v1.json` | 1 形 |
| `completions` | `cli-completions-install-v1.json` | `--install` の結果 1 形（スクリプト印刷は JSON ではない） |
| `policy` | `cli-policy-report-v1.json` | `add` と `list` を `policy.action` で分ける |
| `skill` | `cli-skill-report-v1.json` | `install`、`--scan`（行は 2 形）、`check` を `skill.action` と必須キーで分ける |
| （コマンド無し） | `cli-usage-guidance-v1.json` | `kaseifu --format json` の案内文書。`schema usage` で出る |

`kaseifu schema rename` は `label` の schema を返す（コマンドの alias と同じ扱い）。

## 3. `cluster` の合計（決定 3）

`cluster_report_document` に 4 キーを追加した。

- `files`: `groups[].file_count` の合計。
- `bytes`: `groups[].bytes` の合計。`upload` の `bytes` と同じ語。
- `group_count`: `groups[]` の長さ。
- `created_directories`: この実行が作った（ドライランでは作る予定の）ディレクトリの**数**。
  グループ間で同じ親を共有するので、パスごとに 1 回だけ数える。
  - ドライラン: `groups[].create_directories`（`batch.missing_directories`）の和集合。
  - `--execute`: `relocate::BatchOutcome::created_directories` を `GroupOutcome` に
    持ち帰り、その和集合。何も運べなかったバッチが作ったディレクトリは既存の
    後始末で消えるので、残ったものだけが数に入る。

既存のキー名・型・意味は変えていない。`cluster` のテキスト出力も変えていない。

## 4. 検証のやり方と限界

- 新しい crate は足していない。検証は `tests/support/schema.rs` の小さな構造
  チェックで、schema の `type`、`required`、`properties`、`items`、`enum`、
  `oneOf`、`$ref`（同じ文書内の `$defs` への参照）だけを読む。
- 読まないキーワード: `additionalProperties`、`if` / `then` / `else`、
  `minItems` / `maxItems`、`format`、`pattern`、`uniqueItems`。schema にはこれらを
  使っていないので、検査の穴にはなっていない。
- 限界: このチェックは「出力が schema の必須キーと型を満たす」ことを示すが、
  schema がすべてのキーを説明していることや、将来のキーを禁止することは示さない。
  JSON は追加のみの約束なので、`additionalProperties: false` は置いていない。
- schema ファイルと埋め込み文字列がバイト単位で同じことは
  `tests/v147_cli_schema_test.rs` が確かめる。
- 実物のバイナリの出力を検証した文書: `inspect`、`usage`、`config show` / `set`、
  `auth status` / `set-key`（env mode）/ `remove-key`（env mode）、`doctor`、
  `uninstall`、`completions --install`、`skill install` / `--scan` / `check`、
  `policy add` / `list`、`move`（1 パス・複数パス）、`undo`、`upload`、
  `duplicates`、`label`（guidance / patterns / save / show-default / delete）、
  `setup`（端末なしで出る開始時の文書）、`classify` と `organize`（ローカルの
  Jev mock と偽 `mdfind`、`--keywords` / `--explain` / `--select` / `--to` /
  リポジトリルールを含む）、`cluster`（ドライランと `--execute`）。
- 実物のバイナリでは踏めないので、書き出しコードを読んで schema を作り、
  単体テストで書き出し関数を直接検証した文書: `label` の単体レポートと
  `--recursive` バッチ（`src/main.rs` の `schema_tests`）。`organize` の
  outcome 5 形と `explanation`、`watch` の start / event 行は、公開されている
  書き出し関数をテストから呼んで検証した。
- 実物の実行で確かめていない形: `setup` の終了時の要約（端末での対話が必要）、
  `auth` の Keychain 成功系と確認の分岐（実際の Keychain を触らないテスト方針
  のため）。どちらも `src/main.rs` の書き出しコードから schema を作っている。

## 5. 残したこと・触っていないこと

- 包み方は揃えていない（決定 4）。`cluster` / `duplicates` / `upload` /
  `move` / `undo` / `label` / `policy` / `skill` は包みを保ち、`inspect` /
  `classify` / `config` / `auth` / `doctor` / `uninstall` /
  `completions --install` は包まない。`watch` は 1 行 1 JSON のまま。
- 合計は `cluster` にだけ足した。`duplicates` と `upload` は既に実行全体の
  合計を持ち、`inspect` / `classify` は 1 ファイルの文書で足す合計がない。
- 既存の 4 つのデータモデル schema（`file-context-v1.json` など）は変えて
  いない。CLI 文書の schema は別ファイル（`cli-*.json`）で、そちらは包み方
  まで含む。
- 依存追加・バージョン更新・既存キーの改名や削除・テキスト出力の変更はない。
- issue #71 へのコメント・クローズ、push、PR 作成はしていない。

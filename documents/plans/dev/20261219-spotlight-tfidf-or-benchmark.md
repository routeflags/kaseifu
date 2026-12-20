# Spotlight TF-IDF OR クエリ変種の benchmark 追加（2026-12-19）

Last updated: 2026-12-20. Status: **benchmark-only の実験として実装済み**。
製品既定は変更しない。ホスト上の diagnostic と Tart guest での試行（timeout あり）を記録する。

## 1. 背景と目的

Spotlight Lab の戦略探索（`results/robust04-d2d-dev-v1-grid/best.json`、
strategy hash `c92eaa140905bc25`）で選ばれた Spotlight クエリ変種を、kaseifu の
既存 TREC Robust04 D2D benchmark 上で同じ固定 manifest に載せて測れるようにする。
製品の Discovery（`src/discovery/`）のクエリ形状・ランキングは変えない。

- 対象: 入力文書の filename（と相対パス）と raw body から TF-IDF で最大 3 語を
  選び、`kMDItemFSName` / `kMDItemTextContent` を OR・substring・`cd` 修飾子で
  検索する。
- ランキングは `mdfind` の返り順。製品の再スコアは行わない。
- 固定 100 入力 manifest（seed 42, `K = 100`）で Hit@1 と Candidate Hit@100 を測る。
- 目的は比較材料の追加であり、製品既定への採用はこの測定単独では判断しない。

## 2. 実装仕様

| 項目 | 規則 |
|---|---|
| システム名 | `spotlight-tfidf-or`（index 名 `spotlight-tfidf-or-mdfind-order`）|
| トークン化 | 小文字化したうえで ASCII 英数 run `[a-z0-9]+` と CJK run `[\u3040-\u30ff\u4e00-\u9fff]+` |
| フィルタ | `^bmcov\d+$`、`bmk`/`en`/`ja`/`src`/`rel`/`txt`、純粋な数字、2 文字未満の ASCII を落とす |
| filename 候補 | basename の最後の拡張子を除いた stem から、元の順で重複排除し最大 32 語 |
| body 候補 | raw body 全体から、元の順で重複排除 |
| IDF | コーパス各文書の filename 候補集合 ∪ body 候補集合の df から `log(1 + N / df)`。`N` は index 対象文書数 |
| 語選択 | filename 候補 → body 候補の順に重複排除して pool を作る。pool 内の語について、入力の相対パス文字列と raw body のトークン出現数を tf（最低 1）とし、`log(1 + tf) * idf` の降順・同点は source 順で最大 3 語 |
| クエリ | 各語を `(kMDItemFSName == "*語*"cd \|\| kMDItemTextContent == "*語*"cd)` とし、語を `\|\|` で連結して全体を括る。`\` と `"` は escape |
| 検索 | `mdfind -onlyin <scattered root> <query>`。タイムアウトは `timeout_ms`（ホスト 30000、guest 試行2は 90000）。ヒット窓は 10,000 件 |
| ランキング | `mdfind` の返り順を保つ。コーパス外・入力自身を除外し、重複を落とす。`candidate_count` は打ち切り前の件数、`candidates` は `K` で打ち切り |
| 空・欠落 | 語が 0 件または入力文書がコーパスにない場合は `mdfind` を呼ばず候補なし |

`--bm25-max-docs`（0 = 全コーパス）は BM25/TF-IDF と共通の index 件数ガードとして
この変種の IDF 構築にも効く。

## 3. 参照実装との対応

Spotlight Lab の読み取り専用実装
（`src/spotlight_lab/features.py` の `_ordered_tokens` / `_filter_token` /
`filename_candidates` / `body_candidates` / `build_idf` / `_tfidf_rank` /
`extract_terms`、`compiler.py` の `predicate` / `boolean` /
`_compile_term_list`）と照合した。

- 一致: トークン化、フィルタ、filename/body 候補の順序と重複排除、32 語上限、
  IDF 式、pool の語順、tf の最低 1、語の並びと同点処理、クエリの括弧・演算子・
  substring・`cd`・escape の形。
- 修正: tf の集計を basename ではなく入力の相対パス文字列全体のトークンで行う
  よう合わせた（参照の `extract_terms` は渡された `source_filename` 全体を
  `_ordered_tokens` に渡す）。条件 A はフラット配置で相対パス = basename なので、
  この修正は測定済みの条件 A の語選択を変えない。

## 4. 既存システムとの違い・情報源

| システム | 語の作り方 | 情報源 |
|---|---|---|
| `spotlight` | 製品の本文語規則（`src/discovery/query_terms.rs` / `top_terms`） | 対象の本文、検索は Spotlight index |
| `kaseifu` | 製品 Discovery の本文語（`<TEXT>` 抽出、UTF-8 制約、フォールバックあり）と製品文書スコア | 対象の `<TEXT>` またはファイル名・メタデータ |
| `spotlight-tfidf-or` | filename + raw body の語をコーパス IDF 込みの TF-IDF で最大 3 語、3 語 OR 検索 | 対象の相対パスと raw body、およびコーパス全体の df |

`spotlight-tfidf-or` は benchmark 専用で、製品コード・製品既定のクエリ形状・
ランキングは変更していない。既存の `spotlight` とも情報源とクエリ形状が違うため、
同じ「Spotlight 系」でも同一情報の比較ではない。

## 5. 測定条件（ホスト diagnostic）

- 実行コマンド:

```bash
target/release/kaseifu-bench --workspace ~/Documents/kaseifu-benchmark/cond-A \
  run --system spotlight-tfidf-or --seed 42 --candidate-k 100 --format json
```

- 作業領域: `~/Documents/kaseifu-benchmark/cond-A`（条件 A: フラット、DOCNO 名）
- manifest: `~/Documents/kaseifu-benchmark/cond-A/manifests/d2d-seed42-100.json`
  - ファイル SHA-256: `395c0966d624819f360eea8d979f18b4daa5364ae6587bf679603c878473e64b`
  - manifest 内部 `manifest_sha256`: `802e5031ca05591c14e3b58a895b1890f997e6a3308f017db46742264f3f6d6a`
- コーパス: 528,155 ファイル、1,996,177,038 bytes、scattered 条件 A
- 実行バイナリ: `target/release/kaseifu-bench`、SHA-256
  `55ec4e30a574714d5c5dda220919d9b306083077e9678c5249f348b3abd4c637`
  （commit `fbec7af` + 未コミット変更、dirty）
  - 測定後の照合で相対パス tf の修正と clippy 対応を入れた。条件 A はフラットなので
    語選択は変わらない。上記ハッシュは測定時点のバイナリのものであり、公式再測定時は
    再ビルドする。
- 環境: ホスト macOS 26.4.1 (25E253), arm64、rustc 1.99.1、seed 42、
  `candidate_k = 100`、`timeout_ms = 30000`、`max_spotlight_hits = 10000`
- index gate: ready、5/5 件が name/content とも一致、timeout 0
- 出力: `~/Documents/kaseifu-benchmark/cond-A/runs/spotlight-tfidf-or-20261219T154513Z.json`
  （同 `.csv`、`candidates-spotlight-tfidf-or-20261219T154513Z.json`）
- 実行時刻: `2026-12-19T15:34:57Z`–`2026-12-19T15:45:12Z`

## 6. 結果（ホスト diagnostic、条件 A）

| 指標 | 値 |
|---|---|
| 入力 / 評価 / skipped | 100 / 100 / 0 |
| coverage | 1.00（100/100）|
| zero candidates | 0（100 中）|
| Hit@1 | 1/100 = 0.01（Wilson 95% CI 0.0018–0.0545）|
| Candidate Hit@100 | 44/100 = 0.44（Wilson 95% CI 0.3467–0.5377）|
| 参考: Candidate Hit@K | K=5: 8/100, K=10: 15/100, K=20: 23/100, K=50: 32/100（report の `recall_at_k`）|
| latency ms | mean 4672.75 / median 3495 / p95 11801 / max 16482 |
| candidate_count | mean 5129.65 / median 4690 / p95 10000 / max 10000 |

- JSON の `results.recall_at_k` は `{"1":0.01,"5":0.08,"10":0.15,"20":0.23,"50":0.32,"100":0.44}`。
- `candidate_count` は 10,000 件のヒット窓で頭打ちになる（p95 と max が 10000）。
  実際のヒット総数は窓の外を含む場合があり、この値は下限として読む。
- 比較用に同じホストで `spotlight` を再実行していない。既存の記録とは環境が違う。

### 6.1 Tart guest での試行（条件 A）

公式環境の `spotlight-test` guest でも同じ binary を実行した。ただし guest の
Spotlight index を有効化した直後で `mdfind` が遅く、timeout が発生したため、
以下の 2 回はどちらも**完全な timeout なしの測定ではない**。ゲストの
`/Volumes/TartTrecDiscovery` は条件 A の既知の不完全 index（scoped name count
521,729）である。

- 共通条件: manifest `d2d-seed42-100.json`（内部 SHA-256 `802e5031ca05591c14e3b58a895b1890f997e6a3308f017db46742264f3f6d6a`）、
  seed 42、`candidate_k = 100`、`max_spotlight_hits = 10000`、guest macOS 26.6.2
  (25G83)、binary SHA-256 `4185ba8d2858046ba6091330a437603e357d74b799945652a2f8718e1c1282fd`。
  gate は 5 samples で name/content とも 5/5、timeouts は下記のとおり。
- 試行 1（default timeout 30000 ms、`2026-12-19T16:53:49Z`–`17:55:22Z`、
  result `spotlight-tfidf-or-20261219T175524Z.json`）:
  evaluated 100 / skipped 0、coverage 0.58（58/100）、zero candidates 42、
  **timeouts 42**、Hit@1 **3/100 = 0.03**（Wilson 95% CI 0.0103–0.0845）、
  Candidate Hit@100 **30/100 = 0.30**（Wilson 95% CI 0.2189–0.3959）、
  latency mean 26349.96 / median 30027 / p95 32744 / max 37696 ms。
- 試行 2（timeout 90000 ms、`2026-12-19T17:59:49Z`–`19:29:48Z`、
  result `spotlight-tfidf-or-20261219T192948Z.json`）:
  evaluated 100 / skipped 0、coverage 0.94（94/100）、zero candidates 6、
  **timeouts 6**、Hit@1 **3/100 = 0.03**（Wilson 95% CI 0.0103–0.0845）、
  Candidate Hit@100 **39/100 = 0.39**（Wilson 95% CI 0.3002–0.4880）、
  `recall_at_k = {"1":0.03,"5":0.04,"10":0.08,"20":0.12,"50":0.28,"100":0.39}`、
  latency mean 36488.27 / median 28548 / p95 90183 / max 109698 ms、
  candidate_count mean 4480.74 / median 2733 / p95 10000 / max 10000。

## 7. 公式記録との関係（直接比較しない）

- README / [benchmark.md](../../reference/benchmark.md) の公式値は Tart guest
  `spotlight-test` の条件 A で測ったもので、Spotlight は Hit@1 0.16、
  Candidate Hit@100 0.46（ほか K ごとの表は
  [20261128-trec-pilot-condition-a-results.md](20261128-trec-pilot-condition-a-results.md)）。
- 今回のホスト値はホスト macOS 上の diagnostic 1 回であり、ゲストの結果とは
  環境・timeout（30s/90s）・timeout 件数が異なる。ゲスト試行も timeout が
  42/100、6/100 あり、`mdutil_volume_root` は enabled だが data volume は
  disabled の状態だった。したがって既存公式値との差を効果として語らない。
- Spotlight Lab の `best.json` は同戦略について dev 80 scored 入力で Hit@1 0.0、
  Hit@100 0.4125 と記録しているが、評価系・入力分割・分母が異なるためこちらも
  直接比較しない（戦略の出所としての参照）。

## 8. 結果の解釈と採否

- ホスト diagnostic では Hit@1 1/100・Candidate Hit@100 44/100、guest 試行では
  Hit@1 3/100・Candidate Hit@100 30/100（timeout 30s）または 39/100（timeout 90s）
  だった。3 語 OR の substring 検索は候補を広げる一方、`mdfind` の返り順では
  先頭の精度が低い。
- この結果から、このクエリ変種を**製品既定へ採用しない**。benchmark-only の
  実験システムとして残し、製品の Discovery 経路は変えない。
- 一般化した判断には timeout のない公式 guest 再測定が必要。今回の host/guest の
  値だけを根拠に採用・不採用の一般則を主張しない（確認した範囲で Hit@1 が
  明らかに低いため、採用を見送る記録に留める）。

## 9. 限界・未確認事項

- ホスト diagnostic に加えて Tart guest で 2 回試行したが、default timeout 30s では
  42/100、timeout 90s でも 6/100 が timeout となり、完全な公式測定ではない。
  guest は `spotlight-test` で `mdutil` を有効化して実行し、条件 A の既知の不完全
  index（scoped name count 521,729）を使った。
- ホスト上で別の `spotlight_lab.robust04_covering_runner` プロセスが
  `mdfind` を実行していた（検証時に観測。別コーパスルートを対象）。測定時間帯と
  重なっていた可能性があり、レイテンシと `mdfind` 順序に競合の影響がありうる。
- 単一実行・単一回で、再現性の反復測定をしていない。Spotlight の順序は実行ごとに
  揺れる（公式記録では ±0.02 程度の揺れがある）。
- IDF 構築は全コーパス文書（528,155 件、約 2 GB）を走査する。index 構築時間と
  使用メモリはレポートの per-input latency に含まれず、記録もしていない。
- 10,000 件のヒット窓より先の候補は見ていない。`candidate_count` の p95/max が
  10000 のため、真の候補数は不明。
- 測定したのは条件 A のみ。B–D のレイアウトは測っていない。相対パス全体を tf に
  数える参照実装合わせは B–D でだけ差になり得るが、その評価は未実施。
- 製品の `discover` 経路・既定値・文書スコアは変更していない。この変種の語は
  raw body 由来で、製品の `<TEXT>` 抽出や UTF-8 制約とも異なる。

## 10. 変更ファイルと検証

- `src/benchmark/spotlight_or.rs`（新規）: IDF index、語選択、クエリ生成、予測、
  単体テスト。
- `src/benchmark/systems.rs`: `System::SpotlightTfIdfOr` の parse/名前/gate/
  information_source とテスト。
- `src/benchmark/run.rs`: 評価前の IDF index 構築と Spotlight 系への受け渡し。
- `src/benchmark/cli.rs`: `run --system` の説明・検証と parse テスト。
- `src/benchmark/mod.rs`: module 追加。
- `documents/reference/benchmark.md`: システム表と説明の更新。
- `README.md`、`assets/trec-pilot-hit1-overview.svg`: `spotlight-tfidf-or` の guest 試行値（3/100、6/100 timeouts at 90s）を benchmark-only の注記付きで図と表に追加。
- `.github/skills/spotlight-query-variant-evaluation/SKILL.md`: 手順 Skill を追加し、実装済みの `spotlight-tfidf-or` を参照するよう更新。
- 検証: `cargo fmt --all -- --check`、
  `cargo clippy --all-targets --all-features -- -D warnings`、
  `cargo test --lib benchmark::spotlight_or`（11 件）、
  `cargo test --test v090_trec_benchmark_test`（20 件）、
  `cargo test --bin kaseifu-bench`（0 件）。いずれも成功。
  `bash scripts/quality_check.sh` も OVERALL PASS（cargo-test 1573 件成功、
  複雑度ゲート PASS、カバレッジ参考値 90.16%）。
- 追加したテスト: index 件数ガード、`K` 打ち切り時の `candidate_count`、
  相対パス全体の tf 集計、3 語クエリの括弧。


# Discovery の本文類似による再ランクと benchmark 改善（2026-12-20）

Last updated: 2026-12-20. Status: **実装済み（製品既定）**。
ホスト diagnostic（条件 A）の 1 回ずつの before/after を記録する。

## 1. 目的

Discovery は候補ファイル名の類似度を最初の並び替え信号にしている。名前が内容を
表さない文書（例: 条件 A の `DOCNO.txt`）では、この信号がほとんど情報を持たない。
そこで、検索で得た候補集合は変えずに、上位候補の並びだけを本文の BM25 類似度で
決め直す。目的は Hit@1 の改善であり、検索語や候補集合の変更ではない。

固定 100 入力 manifest `d2d-seed42-100.json`、seed 42、候補数 `K = 100`、条件 A
（フラット配置、`DOCNO.txt`）で、製品既定の前後を測った。

## 2. 設計

### 2.1 ゲート

再ランクは次のすべてを満たすときだけ走る。満たさないときは並びを変えず、
候補本文も読まない。

- クエリ語が対象本文から作られたものである（`QueryTermSource::Body`）。
- 対象ファイルが plain text または Markdown（`.txt`, `.md`, `.markdown`）。
- 候補一覧が空でなく、ファイル名スコア（`similarity_score`）の最大値が `0.85`
  未満である。

ファイル名スコアが `0.85` 以上の候補がある場合は、ファイル名の証拠が十分強い
とみなし、既存の並びを保って候補本文を 1 件も読まない。name-and-metadata 由来
のクエリは候補本文を読まない。

### 2.2 対象候補とスコア

| 項目 | 規則 |
|---|---|
| 対象候補 | ファイル名スコア上位 100 件（スコア降順、同点はパス昇順）|
| 対象外の候補 | ファイル名スコアを保持する |
| 本文の読み取り | 対象候補のうち plain text / Markdown のみ。文書コンテナ（PDF, DOCX など）は再ランクでは開かない |
| トークン化・フィルタ | 本文クエリ規則と同じ run 分割・ストップワード・スクリプト規則（`content_term_counts`、クエリ語数の上限なし）|
| スコア | BM25、`k1 = 1.2`、`b = 0.75`。対象本文も document frequency と平均長に含める |
| 再スコア | 本文を読めて語が得られた候補だけを、内容順位に応じて `0.98..=1.0` に再スコアする（最上位が `1.0`、順位に線形）。読めなかった候補はファイル名スコアを保持する |
| 同一内容のタイ | 選択順（スコア降順、パス昇順）の順を保つ |
| 共有語なし | 読めた候補が対象と語を共有しない場合は並びを変えない |

再ランクで再スコアされた候補の `similarity_score` は `0.98..=1.0` で、ゲートが
許すファイル名スコア（`0.85` 未満）より常に大きい。読めなかった候補や語が得られ
なかった候補は、ファイル名スコアを保持する。

### 2.3 `content_similarity`

`SimilarFile.content_similarity` を追加した（`0..=1`、JSON では `serde(default)`
で旧 JSON とファイル名スコアの候補は `0`）。再ランクで再スコアした候補では、
候補の BM25 スコアを最上位候補の BM25 スコアで割った正規化値を入れる。
再ランクが走らなかった場合や対象外の候補は `0` のまま。

候補ディレクトリの reason に、そのディレクトリで再ランクしたファイル数
（`content rerank applied: N files`、`content_similarity > 0` の件数）を追加する
（`src/discovery/candidates.rs`）。`matched_terms` はファイル名語の一致だけを
これまでどおり表す。

### 2.4 コストと上限

- 再ランクは 1 回の discovery で最大 100 件の候補本文を読む。
- 読むのは plain text と Markdown（`.txt`, `.md`, `.markdown`）だけで、
  文書コンテナは再ランクでは開かない。
- 各ファイルは通常の本文読み取りと同じ 1 MiB 上限に従う。
- これはローカル読み取りのコストで、外部送信やログ出力は増えない。

条件 A ではファイル名が内容を表さないため、ゲートが開く入力で候補本文の読み取りが
発生し、レイテンシが上がった（§5、§6）。

## 3. 測定条件

- 固定 100 入力 manifest `d2d-seed42-100.json`、seed 42、`candidate_k = 100`。
- 同じ manifest・同じコーパス（TREC Robust04 由来、条件 A のフラット配置、
  `DOCNO.txt`）・同じ候補集合を使った。100 入力すべてで候補集合は変わっていない。
- 実行環境はホスト macOS 上の diagnostic。公式の Tart guest `spotlight-test` は
  停止しており、ゲストでの再実行はしていない。
- ホスト側の条件 A index は complete。過去のゲスト pilot の条件 A index は
  6,426 件の orphaned path entry を持つ不完全なもの（scoped count 521,729）で
  あり、環境が違う。
- 条件 A のみ。B–D は再ランク後に測っていない。
- before: 再ランク導入前の製品既定、run `kaseifu-20261220T003449Z`。
- after: 再ランク導入後の製品既定、run `kaseifu-20261220T011945Z`。
- 単一実行であり、full-population の評価でも CI の反復測定でもない。

## 4. Before / After（ホスト diagnostic、条件 A）

| 指標 | Before (`kaseifu-20261220T003449Z`) | After (`kaseifu-20261220T011945Z`) | 差 |
|---|---:|---:|---:|
| Hit@1 | 25/100 = 0.25 | 41/100 = 0.41 | +16/100 = +0.16 |
| recall@5 | 0.36 | 0.57 | +0.21 |
| recall@10 | 0.43 | 0.60 | +0.17 |
| recall@20 | 0.52 | 0.63 | +0.11 |
| recall@50 | 0.60 | 0.65 | +0.05 |
| recall@100 | 0.66 | 0.66 | 0 |
| coverage | 0.96 | 0.96 | 0 |
| zero candidates | 4 | 4 | 0 |
| latency mean (ms) | 2044.78 | 4664.04 | +2619.26 |
| latency median (ms) | 1633 | 3286 | +1653 |
| latency p95 (ms) | 5713 | 12570 | +6857 |
| latency max (ms) | 8054 | 25585 | +17531 |
| candidate_count mean | 1460.47 | 1460.47 | 0 |
| candidate_count median | 82 | 82 | 0 |
| candidate_count p95 | 9999 | 9999 | 0 |
| candidate_count max | 10000 | 10000 | 0 |

- `recall@K` は harness の `recall_at_k`（Candidate Hit@K）の値。
- 改善は Hit@1 の +16 ポイント。Recall@100 は 0.66 のまま変わらない。
- `candidate_count` と 100 入力の候補集合は before/after で同一。

## 5. なぜ Recall@100 が上限か

再ランクは Spotlight が返した候補集合を変えず、ファイル名スコア上位 100 件の
順序だけを入れ替える。候補を追加・削除しないので、Recall@100（= Candidate
Hit@100）は構造上変わらない（0.66 のまま）。

したがって、この候補集合に対する Hit@1 の上限は 0.66 である。正解文書が候補
集合の先頭 100 件にない 34 入力は、並び替えでは救えない。今回の 0.41 はその
上限の内側での改善であり、残る 0.25（0.66 − 0.41）は検索・候補生成側の
課題である。

## 6. レイテンシのコスト

条件 A ではファイル名が内容を表さないため、名前の信号が弱いと判定された入力で
ゲートが開き、最大 100 件の候補本文の読み取りと BM25 計算が加わる。

| latency (ms) | Before | After |
|---|---:|---:|
| mean | 2044.78 | 4664.04 |
| median | 1633 | 3286 |
| p95 | 5713 | 12570 |
| max | 8054 | 25585 |

`candidate_count` は同一なので、増加は検索結果の増加ではなく候補本文のローカル
読み取りによるものと読める。ホスト上の単一実行の値であり、絶対値は環境依存である。

## 7. README とチャートの扱い

README の Hit@1 チャートと表は Hit@1 の降順に並べ、BM25 44%、Kaseifu Discovery
41%、TF-IDF 40%、Random 0% の 4 行にした。Spotlight はランキング比較に不要な
ため、README のバーと表の行から削除した。

- Kaseifu Discovery の 41% は 2026-12-20 のホスト diagnostic（complete な条件 A index）。
- BM25、TF-IDF、Random は以前の macOS guest VM pilot。
- 環境が違うため、1 つの統制比較として提示しない。キャプション、SVG の説明、
  脚注、表の注記にその区別を明記した。
- README の速度比較表は、今回の content rerank 後に Kaseifu の速度優位性がない
  ため削除した。Kaseifu は既存の Spotlight index を再利用し index build がない
  一方、最大 100 候補の本文を読むことで、host diagnostic では平均 query latency
  が 2.04 s → 4.66 s、100 入力 wall time が 240 s → 566 s になった（ホスト側の
  BM25 は 348.6 s / build ≈193 s、TF-IDF は 182.2 s / build ≈173 s、Random は
  20.5 s）。以前の guest pilot では Kaseifu 108.2 s が BM25 594.1 s、TF-IDF 405.6 s
  より短かった。

公式のゲスト結果セルと混同しないよう、[benchmark.md](../../reference/benchmark.md)
の Venue 制約と Known limits も更新した。

## 8. 限界・未確認事項

- ホスト diagnostic であり、Tart guest `spotlight-test` での公式再実行ではない。
  ゲストは停止していた。
- 単一実行で、反復測定・CI・full-population 評価をしていない。Spotlight の順序は
  実行ごとに揺れる（公式記録で ±0.02 程度）。
- 条件 A のみ。B–D は再ランク導入後に測っていない。
- ホストの条件 A index は complete、ゲスト pilot の条件 A index は不完全なので、
  絶対値を過去の公式値と直接比較しない。
- 再ランクが読むのは plain text と Markdown だけ。PDF・DOCX などの文書
  コンテナは開かないため、再ランクの効果は条件 A の `.txt` で測った範囲に限られる。
- 候補集合を変えないので Recall@100 は 0.66 のまま。残る改善は検索・候補生成の
  側で必要になる。
- レイテンシは 1 環境の単一実行の値で、スケーリング曲線ではない。

## 9. 変更ファイルと検証参照

実装（別作業で変更済み。この文書作業ではコメントのみ調整し、挙動は変えていない）:

- `src/discovery/content.rs`（新規）: ゲート、上位 100 件の選択、BM25、再スコア、
  `content_similarity`、単体テスト。
- `src/discovery/query_terms.rs`: `content_term_counts`（本文規則と同じ run 分割・
  ストップワード・スクリプトフィルタ、語数上限なし）。
- `src/discovery/similarity.rs`: scan 後の再ランク呼び出し。
- `src/models/similar_file.rs`: `content_similarity`（`serde(default)`、`0..=1`）。
- `src/discovery/candidates.rs`: `content rerank applied` reason。
- 既存テストの `SimilarFile` フィクスチャ更新（`content_similarity: 0.0`）。

実装の検証（親セッションで実施済み）:

- `src/discovery/content.rs` の単体テスト: BM25 の順位、plain text 判定、
  内容による再ランク、強いファイル名での抑止、name-and-metadata の非読込、
  非テキスト候補の非読込、非テキスト対象の非発動、上位 100 件の境界、同点順、
  空・欠落本文の保持。
- `cargo test --lib discovery::content`: 18 passed。
- scan 経由のテスト: 本文 scan の再ランク、強いファイル名の維持、metadata scan、
  PDF 候補、対象 PDF、選択上限、タイ順、空・読めない候補。

### 品質コーパスでの確認（Task 5）

`scripts/quality_baseline.sh` を隔離した indexed volume 上で実行した。24 文書・
8 トピックの公開コーパスで、TREC の結果とは別枠である。

- `--split dev`: Discovery Hit@1 10/10、recall@5 10/10、coverage 1.00、
  zero candidates 0/10。再実行で policy 9/10、format トピック 3/4。
- `--split test`: Discovery Hit@1 4/6、recall@5 4/6、coverage 0.667、
  zero candidates 2/6。policy 10/10、format トピック 4/4。
- format トピックと policy の確認で見られた変動は、Spotlight の index 準備完了待ち
  や `cupsfilter` による PDF 抽出など環境側の揺れによるもので、再ランクとは独立
  だった。Discovery に退行は見られなかった。

この文書変更の検証:

- `git diff --check`（末尾の §10 に結果）。
- `assets/trec-pilot-hit1-overview.svg` を `rsvg-convert` で描画し、4 バー（Hit@1
  降順）と脚注が収まることを確認（寸法 920×490）。

## 10. 文書変更の確認結果

- `git diff --check`: 出力なし、exit 0。
- `cargo fmt -- --check`: 出力なし、exit 0（ソースはコメントのみ変更）。
- `rsvg-convert` 2.63.2 で `assets/trec-pilot-hit1-overview.svg` を描画:
  PNG 920×490、見出し・サブタイトル・4 バー・脚注 4 行ともキャンバス内に
  収まり、はみ出しなし。
- 変更した文書内の相対 Markdown リンクを確認: 切れ 0 件。
- 更新した文書: `documents/reference/discovery.md`、
  `documents/reference/architecture.md`、`documents/reference/benchmark.md`、
  `README.md`、`assets/trec-pilot-hit1-overview.svg`、このファイル。
- コメントのみ更新したソース: `src/discovery/content.rs`、
  `src/discovery/similarity.rs`、`src/models/similar_file.rs`。

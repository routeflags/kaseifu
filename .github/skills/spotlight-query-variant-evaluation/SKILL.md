---
name: spotlight-query-variant-evaluation
description: Add and evaluate a Spotlight query-strategy variant (term source, term selection, fields, operators, match modifiers) in kaseifu-bench without changing product defaults. Use when proposing, adding or measuring a new mdfind query shape for Discovery or the benchmark Spotlight system on the frozen D2D manifest.
---

# Evaluating a Spotlight query variant

Status: procedure, not a feature. This file is about adding and measuring a query
variant; it does not describe shipped behaviour. The OR variant in §2 is now a
benchmark-only experiment (`System::SpotlightTfIdfOr`, `--system spotlight-tfidf-or`)
recorded in
[../../../documents/plans/dev/20261219-spotlight-tfidf-or-benchmark.md](../../../documents/plans/dev/20261219-spotlight-tfidf-or-benchmark.md);
it is not part of product Discovery.

## 1. When to use

Use when the change is about what a Spotlight query carries:

- term source: file name, body, file name + body
- term selection: frequency, TF-IDF, stopword handling, cap
- fields: `kMDItemTextContent`, `kMDItemFSName`
- operators: space-separated words (AND), `||` predicates
- match: `==`, wildcard `*term*`, comparison flags `c` / `cd`
- retry / fallback shape

Not this skill:

- Measuring what Spotlight matches for one script or term:
  [../spotlight-body-query-measurement/SKILL.md](../spotlight-body-query-measurement/SKILL.md)
- Validating official TREC runs, the guest, index gates and privacy:
  [../trec-robust04-validation/SKILL.md](../trec-robust04-validation/SKILL.md)
- Product-side quality gate on the labelled synthetic corpus:
  `bash scripts/quality_baseline.sh --split dev|test`, recorded in
  [../../../documents/plans/dev/20261212e-issue66-quality-measurement.md](../../../documents/plans/dev/20261212e-issue66-quality-measurement.md)

## 2. What exists today and what the OR variant changes

### Product query (shipped)

| Step | Where | Rule |
|---|---|---|
| term source | `src/discovery/query_terms.rs::query_terms` | target body first (`.txt`, `.md`, `.markdown` through `repo_policy::extract_text`), else file name and metadata |
| body selection | `sanitized_body_terms` | markup/entities removed, NFKC + lowercase, script runs, Hiragana-only dropped, 129 English stopwords, cap 20 (`BODY_QUERY_TERM_LIMIT`), 3 when Han or Katakana is present (`CJK_BODY_QUERY_TERM_LIMIT`), 3-term retry (`BODY_QUERY_RETRY_TERM_LIMIT`) |
| query shape | `src/discovery/similarity.rs::build_search_query` | image → `image_scoped_query`; CJK body → `content_or_query` (ORed `kMDItemTextContent == 'term'`); everything else, **including every English body** → `terms.join(" ")` (bare words, AND) |
| retry | `scan_similar_files_with` | when a body query returns no file and carried more than 3 terms, asks once more with the first 3 |
| scope | `src/platform/macos/spotlight.rs` (product), `src/benchmark/search.rs::ScopedSearch` (bench) | `mdfind -onlyin <root>` |

Benchmark systems (`src/benchmark/systems.rs`):

- `System::Spotlight` → `predict_spotlight`: `spotlight_query(text)` = unsanitized top-20 tokens joined by spaces (AND), `SPOTLIGHT_SEARCH_HITS = 10_000`, result order is mdfind order.
- `System::SpotlightTfIdfOr` → `src/benchmark/spotlight_or.rs`: benchmark-only filename+body TF-IDF top-3 OR variant (§2), mdfind order, 10,000-hit window, source exclusion and corpus containment checks. It builds a corpus-wide IDF index (`log(1 + N / df)`); `--bm25-max-docs` caps that index like BM25/TF-IDF.
- `System::Kaseifu` → `predict_kaseifu_with_source`: product term path by default; `--discovery-terms` pins `metadata`, `metadata-sorted`, `metadata-word-filter`, `body` or `body-sanitized`; `--discovery-rank` pins `score-mtime-path` or `same-parent-first`. `validate_discovery_terms` in `src/benchmark/cli.rs` rejects `--discovery-terms` for every other system.
- Reports record the variant: `information_source_for` and `constraints_for` in `src/benchmark/run.rs`, with per-variant `KASEIFU_*_INFORMATION_SOURCE` / `KASEIFU_*_CONSTRAINT` constants in `systems.rs`.

### The OR variant (benchmark-only, implemented)

| Property | Variant (Spotlight Lab) | Current repository |
|---|---|---|
| term source | file name + body | body first, else file name and metadata |
| term selection | TF-IDF, top 3 | frequency, caps 20 / 3 / retry 3 |
| fields | `kMDItemFSName` OR `kMDItemTextContent` | `kMDItemTextContent` only for CJK bodies; bare words for English |
| operator | OR between fields and terms | bare words AND; `\|\|` only for CJK `kMDItemTextContent` predicates |
| match | substring `*term*`, `cd` flags | whole-word bare terms; `kMDItemFSName == '*term*'c` for images |
| scope | `mdfind -onlyin <corpus>` | same |

The variant is implemented as `System::SpotlightTfIdfOr` and selected with `kaseifu-bench run --system spotlight-tfidf-or`. Its specification, measurements and outcome are in [../../../documents/plans/dev/20261219-spotlight-tfidf-or-benchmark.md](../../../documents/plans/dev/20261219-spotlight-tfidf-or-benchmark.md). It was not adopted into product Discovery; the Spotlight Lab dev numbers (dev 80 inputs Hit@100 10.0% → 41.25%; held-out 20 inputs 0.20 → 0.25) are not a substitute for measurement on kaseifu's frozen manifest.

Before writing a new query shape, confirm the exact modifier syntax against `mdfind` on an isolated indexed volume: the implemented variant uses substring `*term*` with `cd`, while `similarity.rs::image_scoped_query` uses `'c'`. Do not assume either works for a new shape; measure (§6 and the sibling `spotlight-body-query-measurement` skill).

## 3. Add it as a benchmark variant, not a product default

1. Keep the no-flag path identical to the product path (`crate::discovery::query_terms`); existing tests in `systems.rs` assert this (`the_benchmark_default_is_the_product_query_path`).
2. Add the variant explicitly:
   - `src/benchmark/systems.rs`: variant parse/`as_str` (a new `DiscoveryTermSource` value or a separate query-shape option), query builder, `information_source` text, constraint text, unit tests.
   - `src/benchmark/cli.rs`: help text, `validate_*` so the option is refused for wrong systems, `RunOptions` plumbing. `--discovery-terms` today applies only to `--system kaseifu`; a `spotlight` variant needs its own option and validation rather than loosening that contract.
   - `src/benchmark/run.rs`: only if the report needs new fields; `information_source_for` / `constraints_for` must name the variant.
   - `src/benchmark/search.rs`: nothing, unless the variant needs a different scope or limit; never widen beyond `-onlyin`.
   - tests: `tests/v090_trec_benchmark_test.rs`, `tests/v016_trec_g4_g6_evaluation_test.rs`.
   - Do not edit `src/discovery/query_terms.rs` or `src/discovery/similarity.rs` for the experiment. Product adoption is a separate step (§5).
3. Do not silently change what the existing systems record: every other system's report must stay byte-identical ([../../../documents/reference/benchmark.md](../../../documents/reference/benchmark.md), "The harness surface").

Verify the code change with the repository's tooling:

```bash
cargo check
cargo test --bin kaseifu-bench
cargo test --test v090_trec_benchmark_test
cargo test --test v016_trec_g4_g6_evaluation_test
cargo test --test v144_quality_policy_recall_test   # if the product path or quality corpus is touched
bash scripts/quality_check.sh                       # rustfmt, clippy, full tests, complexity
```

## 4. Measure on the frozen manifest

- Inputs: the existing 100-input D2D manifest, seed 42, `K = 100`. Never regenerate the manifest to fit a result ([../../../documents/reference/benchmark.md](../../../documents/reference/benchmark.md), [../../../documents/benchmark-environment.md](../../../documents/benchmark-environment.md)).
- Measure baseline and variant on the same manifest hash, same condition (A/B/C/D), same seed and `--candidate-k 100`; one run per arm is not enough for order-dependent metrics (§7).
- Command shape (inside the guest per `trec-robust04-validation`; confirm flags with `$B run --help` first):

```bash
$B --workspace $W/cond-B run --system kaseifu --seed 42 --candidate-k 100 --format json
$B --workspace $W/cond-B run --system kaseifu --seed 42 --candidate-k 100 --discovery-terms <variant> --format json
```

- Primary metrics: report **Hit@1** and **Candidate Hit@100** separately, each as `x/n` with a Wilson 95% interval. In the run report (`src/benchmark/run.rs::RunReport`): `results.hits / results.evaluated` (Hit@1) and `results.recall_at_k["100"]` (Candidate Hit@100; that is the harness field name, not conventional Recall@K).
- Wilson interval (not implemented in the harness; compute for the report with $z = 1.96$):

$$
\frac{\hat p + \frac{z^2}{2n} \pm z\sqrt{\frac{\hat p(1-\hat p)}{n} + \frac{z^2}{4n^2}}}{1 + \frac{z^2}{n}}
$$

Use it to read differences: 0.10 vs 0.4125 on n = 80 and 0.20 vs 0.25 on n = 20 are two different claims.

- Always report: `results.coverage`, `auxiliary.no_result_rate`, `diagnostics.inputs_with_zero_candidates`, `diagnostics.inputs_with_empty_terms`, `diagnostics.skipped_missing_input`, `reproducibility.timeouts`, and per-condition numbers separately. Never count unjudged documents as negative.
- Auxiliary only: Spotlight `mdfind` result order and MRR. The benchmark record states Spotlight's order carries about ±0.02 run-to-run noise; do not base a decision on smaller differences, and repeat an order-dependent comparison before reporting it.

## 5. Dev / held-out discipline

- Choose the variant on dev; evaluate the held-out set once. For the Spotlight Lab split that is dev 80 / held-out 20; here the frozen 100-input manifest is the verification input — do not inspect per-input rows to re-tune and then re-score the same manifest as if it were fresh.
- A 50-input subset already overstated both body rules once (0.20/0.22 on the first 50 against 0.15/0.14 on all 100; [../../../documents/reference/benchmark.md](../../../documents/reference/benchmark.md)). Keep subsets as calibration, not headline.
- Before proposing the variant as a product default: frozen-manifest measurement on A–D (or the documented condition), owner decision, then a plan record following [../../../documents/plans/dev/20261201b-discovery-body-term-normalization.md](../../../documents/plans/dev/20261201b-discovery-body-term-normalization.md) and [../../../documents/plans/dev/20261212f-issue67-body-term-limit.md](../../../documents/plans/dev/20261212f-issue67-body-term-limit.md). Only then change `src/discovery/`.
- Do not add unmeasured proposal text to [../../../documents/reference/discovery.md](../../../documents/reference/discovery.md) (it states shipped rules only) or to the system table in `benchmark.md`.

## 6. Gates before any run

Scope every probe and query with `-onlyin`:

```bash
mdutil -s /Volumes/<corpus-volume>                     # check the volume, not `/`
mdfind -onlyin "$W/cond-B" 'kMDItemFSName == "*.txt"' | wc -l
mdfind -onlyin "$W/cond-B" 'kMDItemTextContent == "*"' | wc -l
$B --workspace $W/cond-B check-index --samples 100 --timeout-ms 30000 --format json
```

- Check name coverage and body coverage **separately** with the two probes above. Do not substitute `kMDItemContentType == "public.plain-text"` or `kMDItemContentTypeTree` metadata proxies: they prove a type attribute exists, not that the name or body text is indexed.
- TREC expected values: names 528,155 / 528,155, bodies 528,008 / 528,155. Condition A is known to be incomplete (521,729 names after the hard-link staging incident); prefer B, C or D for a complete index, and never report A as complete.
- `check-index --samples 100` is a readiness probe only; the scoped counts are the completeness evidence. A passing gate does not detect orphaned path entries.
- If the counts drop to zero or the index is disabled: stop. Do not run `mdutil -E`, `mdimport`, re-scatter, or repair/re-index a shared index; report the state and request authorization for the exact action.
- Official runs belong in the `spotlight-test` Tart guest; host numbers never fill an official cell. A small isolated-volume experiment (`spotlight-body-query-measurement`) is not an official measurement.
- Aggregates only leave the guest or workspace: no document ids, corpus file names, body text, qrels rows, candidate lists or host paths.

## 7. Reading the numbers

- Product Discovery (`System::Kaseifu`) searches, then reorders candidates by the filename/extension score (`rank_documents_with_order` / `rank_key` in `systems.rs`). A candidate-retrieval win (`Candidate Hit@100` up) therefore does **not** imply `Hit@1` up; the new candidates may sit below files that score higher. Report both and say which moved.
- `System::Spotlight` returns mdfind order with no numeric score; do not describe it as relevance scoring, and treat its `Hit@1`/MRR as order-dependent.
- Check what a wider query buys and costs: `auxiliary.candidate_count` distribution (`mean`/`median`/`p95`/`max`), `coverage`, zero-candidate count, `auxiliary.latency_ms`, timeouts. If you report precision, define it explicitly (for example judged-positive share in top-K) and label it; do not infer precision from `Hit@1`.
- Compare a variant against the right baseline: a product-path (`--system kaseifu`) variant against `--system kaseifu` with no flag; a standalone `System::Spotlight` variant against `--system spotlight`, not against `--system kaseifu`.
- Do not merge conditions, denominators, or pre/post-change latencies; state which condition, denominator and input set each row uses.

## 8. Record the result

- After the run: write the measured tables with denominators (`x/n`), Wilson intervals, coverage, zero-candidate counts, latency and limits to a plan document, and name unconfirmed numbers as unconfirmed.
- State that qrels-derived document relatedness is a proxy and unjudged documents are not negatives; keep the pilot size visible (100 inputs, seed 42).
- Update [../../../documents/reference/benchmark.md](../../../documents/reference/benchmark.md) only when the variant is part of a recorded comparison or shipped surface, with measured values and the limitations.
- Do not commit corpus, qrels-derived ids, candidate lists, bodies or private run artefacts.

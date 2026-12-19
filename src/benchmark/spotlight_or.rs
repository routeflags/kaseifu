//! Benchmark-only Spotlight query variant: file name plus body, TF-IDF
//! terms, OR over the name and text fields.
//!
//! This is not the product Discovery query. It reproduces the strategy
//! measured outside this repository (Spotlight Lab) so the existing
//! benchmark can score it on the same frozen manifest:
//!
//! * source text is the target's file path (its basename stem seeds the
//!   filename candidates; tf counts tokens over the path string and raw file
//!   body), tokenized into ASCII alphanumeric runs and CJK runs;
//! * terms are ranked by `log(1 + tf) * log(1 + N / df)` over the corpus,
//!   where `df` counts documents whose filename or body contains the term;
//! * at most three terms are used, tied by source order;
//! * each term becomes `kMDItemFSName == "*term*"cd` OR
//!   `kMDItemTextContent == "*term*"cd`, and the terms are ORed together;
//! * candidates keep the order `mdfind` returns (no product re-scoring).
//!
//! The module is read-only with respect to the corpus, like the rest of
//! the benchmark.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use anyhow::Result;

use super::systems::{Corpus, Prediction, SPOTLIGHT_SEARCH_HITS, read_corpus_text};

/// Maximum number of terms a query uses (the frozen strategy's `max_terms`).
pub const SPOTLIGHT_OR_MAX_TERMS: usize = 3;

/// Maximum filename candidates kept before ranking (Spotlight Lab's
/// `filename_terms(..., 32)`).
const FILENAME_CANDIDATE_LIMIT: usize = 32;

/// Filename tokens dropped by the shared rule.
const FILENAME_STOP: [&str; 6] = ["bmk", "en", "ja", "src", "rel", "txt"];

/// Query fields for the variant, in the frozen field order.
const QUERY_FIELDS: [&str; 2] = ["kMDItemFSName", "kMDItemTextContent"];

/// Corpus-wide IDF table for the variant.
#[derive(Debug, Clone, Default)]
pub struct SpotlightTfIdfIndex {
    idf: BTreeMap<String, f64>,
    indexed_docs: usize,
}

impl SpotlightTfIdfIndex {
    /// Read the corpus and count document frequencies of filename and body
    /// terms. `max_docs` follows the BM25/TF-IDF guard: `0` indexes every
    /// corpus document.
    pub fn build(corpus: &Corpus, max_docs: usize) -> Result<Self> {
        let limit = if max_docs == 0 {
            corpus.len()
        } else {
            max_docs.min(corpus.len())
        };
        let mut document_frequency: BTreeMap<String, u64> = BTreeMap::new();
        for doc in corpus.docs().iter().take(limit) {
            let body = read_corpus_text(&doc.path)?;
            let filename = file_name(&doc.path);
            let mut terms: HashSet<String> = HashSet::new();
            terms.extend(body_candidates(&body));
            terms.extend(filename_candidates(&filename));
            for term in terms {
                *document_frequency.entry(term).or_insert(0) += 1;
            }
        }
        let total = limit.max(1) as f64;
        let idf = document_frequency
            .into_iter()
            .map(|(term, count)| {
                let weight = (1.0 + total / count as f64).ln();
                (term, weight)
            })
            .collect();
        Ok(Self {
            idf,
            indexed_docs: limit,
        })
    }

    pub fn indexed_docs(&self) -> usize {
        self.indexed_docs
    }

    pub fn terms(&self) -> usize {
        self.idf.len()
    }

    /// Query terms for one source document: the top `max_terms` pooled
    /// filename+body candidates by `log(1 + tf) * idf`, ties by source order.
    /// `source_path` is the source document's path as recorded in the corpus;
    /// its basename supplies the filename candidates and its tokens count tf.
    pub fn terms_for(&self, source_path: &str, body: &str, max_terms: usize) -> Vec<String> {
        let mut pooled: Vec<String> = Vec::new();
        let mut pooled_set: HashSet<String> = HashSet::new();
        for term in filename_candidates(source_path)
            .into_iter()
            .chain(body_candidates(body))
        {
            if pooled_set.insert(term.clone()) {
                pooled.push(term);
            }
        }
        if pooled.is_empty() || max_terms == 0 {
            return Vec::new();
        }

        // The reference implementation counts tokens in the source filename
        // and body, and gives every pooled candidate at least tf = 1 so a
        // filename-only term with idf still ranks.
        let mut counts: HashMap<String, u32> = HashMap::new();
        for term in ordered_tokens(source_path)
            .into_iter()
            .chain(ordered_tokens(body))
        {
            if pooled_set.contains(&term) {
                *counts.entry(term).or_insert(0) += 1;
            }
        }
        for term in &pooled {
            counts.entry(term.clone()).or_insert(1);
        }

        let mut ranked: Vec<(f64, usize, &String)> = pooled
            .iter()
            .enumerate()
            .map(|(order, term)| {
                let tf = f64::from(*counts.get(term).unwrap_or(&1));
                let weight = (1.0 + tf).ln() * self.idf.get(term).copied().unwrap_or(0.0);
                (-weight, order, term)
            })
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        ranked
            .into_iter()
            .take(max_terms)
            .map(|(_, _, term)| term.clone())
            .collect()
    }
}

/// Standalone Spotlight prediction with the filename+body TF-IDF OR variant.
pub fn predict_spotlight_tfidf_or<F>(
    corpus: &Corpus,
    index: &SpotlightTfIdfIndex,
    source_doc_id: &str,
    candidate_limit: usize,
    search: F,
) -> Result<Prediction>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    let Some(source) = corpus.doc_id_of(source_doc_id) else {
        return Ok(Prediction::default());
    };
    let source_path = source
        .path
        .strip_prefix(corpus.root())
        .unwrap_or(&source.path)
        .to_string_lossy()
        .to_string();
    let body = read_corpus_text(&source.path)?;
    let terms = index.terms_for(&source_path, &body, SPOTLIGHT_OR_MAX_TERMS);
    if terms.is_empty() {
        return Ok(Prediction::default());
    }
    let query = build_query(&terms);
    let hits = search(&query, SPOTLIGHT_SEARCH_HITS)?;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut ranked: Vec<String> = Vec::new();
    for hit in hits {
        let path = Path::new(&hit);
        if !super::is_inside(corpus.root(), path) {
            continue;
        }
        let Some(doc_id) = corpus.doc_id_of_path(path) else {
            continue;
        };
        if doc_id == source_doc_id || !seen.insert(doc_id.to_string()) {
            continue;
        }
        ranked.push(doc_id.to_string());
    }
    let candidate_count = ranked.len();
    let doc_id = ranked.first().cloned();
    ranked.truncate(candidate_limit);
    Ok(Prediction {
        doc_id,
        candidates: ranked,
        candidate_count,
        terms: terms.len(),
        term_source: None,
    })
}

/// Build the mdfind expression for the variant: for each term, OR the two
/// fields; for several terms, OR the per-term groups.
pub fn build_query(terms: &[String]) -> String {
    let groups: Vec<String> = terms
        .iter()
        .map(|term| {
            let predicates: Vec<String> = QUERY_FIELDS
                .iter()
                .map(|field| format!("{field} == \"*{}*\"cd", escape_literal(term)))
                .collect();
            if predicates.len() > 1 {
                format!("({})", predicates.join(" || "))
            } else {
                predicates.join(" || ")
            }
        })
        .collect();
    if groups.len() > 1 {
        format!("({})", groups.join(" || "))
    } else {
        groups.join(" || ")
    }
}

fn escape_literal(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Filename stem candidates (lowercase `[a-z0-9]+`/CJK runs, stopping at
/// the frozen stop-word rule).
fn filename_candidates(filename: &str) -> Vec<String> {
    let name = file_name(Path::new(filename));
    let lower = name.to_lowercase();
    let stem = match lower.rsplit_once('.') {
        Some((left, _)) => left,
        None => lower.as_str(),
    };
    let tokens = ordered_tokens(stem);
    let mut out: Vec<String> = Vec::new();
    for token in tokens {
        if FILENAME_STOP.contains(&token.as_str())
            || is_pure_digits(&token)
            || (token.is_ascii() && token.chars().count() < 2)
        {
            continue;
        }
        if !out.contains(&token) {
            out.push(token);
            if out.len() >= FILENAME_CANDIDATE_LIMIT {
                break;
            }
        }
    }
    out
}

/// Body token candidates in source order, deduped.
fn body_candidates(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for token in ordered_tokens(body) {
        if !body_token_allowed(&token) {
            continue;
        }
        if seen.insert(token.clone()) {
            out.push(token);
        }
    }
    out
}

fn body_token_allowed(token: &str) -> bool {
    if is_coverage_token(token) {
        return false;
    }
    if FILENAME_STOP.contains(&token) {
        return false;
    }
    if is_pure_digits(token) {
        return false;
    }
    if token.is_ascii() && token.chars().count() < 2 {
        return false;
    }
    true
}

fn is_coverage_token(token: &str) -> bool {
    token
        .strip_prefix("bmcov")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn is_pure_digits(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|c| c.is_ascii_digit())
}

/// Lowercase ASCII alphanumeric runs and CJK runs, matching the reference
/// tokenizer (`[a-z0-9]+|[\u3040-\u30ff\u4e00-\u9fff]+`).
fn ordered_tokens(text: &str) -> Vec<String> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Class {
        Ascii,
        Cjk,
    }

    fn class_of(ch: char) -> Option<Class> {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            Some(Class::Ascii)
        } else if ('\u{3040}'..='\u{30ff}').contains(&ch) || ('\u{4e00}'..='\u{9fff}').contains(&ch)
        {
            Some(Class::Cjk)
        } else {
            None
        }
    }

    let lower = text.to_lowercase();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut current_class: Option<Class> = None;
    for ch in lower.chars() {
        let class = class_of(ch);
        if class != current_class {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            current_class = class;
        }
        if class.is_some() {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use super::super::scatter::{ScatterFile, ScatterManifest};
    use super::*;

    fn index(idf: &[(&str, f64)]) -> SpotlightTfIdfIndex {
        SpotlightTfIdfIndex {
            idf: idf
                .iter()
                .map(|(term, value)| ((*term).to_string(), *value))
                .collect(),
            indexed_docs: 10,
        }
    }

    fn write_corpus(name: &str, docs: &[(&str, &str, &str)]) -> (PathBuf, ScatterManifest) {
        let root = std::env::temp_dir().join(format!(
            "spotlight-or-{}-{name}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch root");
        let mut files = Vec::new();
        for (doc_id, filename, body) in docs {
            std::fs::write(root.join(filename), body).expect("corpus file");
            files.push(ScatterFile {
                doc_id: (*doc_id).to_string(),
                relative_path: (*filename).to_string(),
                sha256: String::new(),
                bytes: body.len() as u64,
                mtime_unix: 0,
            });
        }
        let manifest = ScatterManifest {
            benchmark: "trec-robust04-derived-d2d".to_string(),
            algorithm: String::new(),
            strategy: "flat".to_string(),
            seed: 42,
            directory_count: 1,
            filename_strategy: "docno".to_string(),
            timestamp_strategy: "fixed".to_string(),
            fixed_mtime_unix: 0,
            birthtime_settable: false,
            birthtime_note: String::new(),
            birthtime_observed_unix: None,
            root: root.to_string_lossy().to_string(),
            selector: String::new(),
            files,
            missing_doc_ids: Vec::new(),
            total_bytes: 0,
            tree_sha256: String::new(),
            manifest_sha256: String::new(),
        };
        (root, manifest)
    }

    #[test]
    fn builds_idf_and_ranks_terms_from_filename_and_body() {
        let (root, manifest) = write_corpus(
            "build",
            &[
                ("DOC-A", "alpha-beta.txt", "harbor harbor invoice"),
                ("DOC-B", "gamma.txt", "harbor third"),
            ],
        );
        let corpus = Corpus::from_manifest(&manifest);
        let index = SpotlightTfIdfIndex::build(&corpus, 0).expect("index");
        assert_eq!(index.indexed_docs(), 2);
        assert!(index.terms() >= 6);
        // `harbor` has tf=2 with df=2; `invoice` has tf=1 with df=1.
        // Both weights are ln(2) * ln(3), so source order breaks the tie.
        assert_eq!(
            index.terms_for("alpha-beta.txt", "harbor harbor invoice", 3),
            vec!["alpha", "beta", "harbor"]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn index_size_guard_limits_the_document_frequency_table() {
        let (root, manifest) = write_corpus(
            "limit",
            &[
                ("DOC-A", "alpha.txt", "harbor invoice"),
                ("DOC-B", "gamma.txt", "harbor third"),
            ],
        );
        let corpus = Corpus::from_manifest(&manifest);
        let limited = SpotlightTfIdfIndex::build(&corpus, 1).expect("limited index");
        assert_eq!(limited.indexed_docs(), 1);
        // Corpus order is by doc id, so only DOC-A contributes document
        // frequencies; terms seen only in DOC-B have no entry at all.
        assert!(limited.idf.contains_key("harbor"));
        assert!(limited.idf.contains_key("invoice"));
        assert!(!limited.idf.contains_key("gamma"));
        assert!(!limited.idf.contains_key("third"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn prediction_uses_mdfind_order_and_excludes_source() {
        let (root, manifest) = write_corpus(
            "predict",
            &[
                ("DOC-A", "alpha-beta.txt", "harbor harbor invoice"),
                ("DOC-B", "gamma.txt", "harbor third"),
            ],
        );
        let corpus = Corpus::from_manifest(&manifest);
        let index = SpotlightTfIdfIndex::build(&corpus, 0).expect("index");
        let seen = RefCell::new(Vec::new());
        let predict = predict_spotlight_tfidf_or(&corpus, &index, "DOC-A", 10, |query, limit| {
            seen.borrow_mut().push((query.to_string(), limit));
            Ok(vec![
                root.join("alpha-beta.txt").to_string_lossy().to_string(),
                "/outside/corpus.txt".to_string(),
                root.join("gamma.txt").to_string_lossy().to_string(),
                root.join("gamma.txt").to_string_lossy().to_string(),
            ])
        })
        .expect("prediction");
        assert_eq!(predict.doc_id.as_deref(), Some("DOC-B"));
        assert_eq!(predict.candidates, vec!["DOC-B"]);
        assert_eq!(predict.candidate_count, 1);
        assert_eq!(predict.terms, 3);
        let seen = seen.borrow();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].1, SPOTLIGHT_SEARCH_HITS);
        assert!(seen[0].0.contains("kMDItemFSName"));
        assert!(seen[0].0.contains("kMDItemTextContent"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn prediction_truncates_candidates_but_keeps_the_pre_truncation_count() {
        let (root, manifest) = write_corpus(
            "truncate",
            &[
                ("DOC-A", "alpha.txt", "harbor invoice"),
                ("DOC-B", "beta.txt", "harbor"),
                ("DOC-C", "gamma.txt", "harbor"),
                ("DOC-D", "delta.txt", "harbor"),
            ],
        );
        let corpus = Corpus::from_manifest(&manifest);
        let index = SpotlightTfIdfIndex::build(&corpus, 0).expect("index");
        let predict = predict_spotlight_tfidf_or(&corpus, &index, "DOC-A", 2, |_, _| {
            Ok(vec![
                root.join("gamma.txt").to_string_lossy().to_string(),
                root.join("beta.txt").to_string_lossy().to_string(),
                root.join("delta.txt").to_string_lossy().to_string(),
                root.join("alpha.txt").to_string_lossy().to_string(),
            ])
        })
        .expect("prediction");
        assert_eq!(predict.doc_id.as_deref(), Some("DOC-C"));
        assert_eq!(predict.candidates, vec!["DOC-C", "DOC-B"]);
        assert_eq!(predict.candidate_count, 3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn empty_or_unknown_document_returns_no_prediction_without_searching() {
        let (root, manifest) = write_corpus("empty", &[("DOC-A", "a.txt", "")]);
        let corpus = Corpus::from_manifest(&manifest);
        let index = SpotlightTfIdfIndex::build(&corpus, 0).expect("index");
        let empty = predict_spotlight_tfidf_or(&corpus, &index, "DOC-A", 10, |_, _| {
            panic!("empty document must not search")
        })
        .expect("prediction");
        assert!(empty.doc_id.is_none());
        let missing = predict_spotlight_tfidf_or(&corpus, &index, "MISSING", 10, |_, _| {
            panic!("missing document must not search")
        })
        .expect("prediction");
        assert!(missing.doc_id.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tokenizer_matches_ascii_and_cjk_runs() {
        assert_eq!(
            ordered_tokens("Harbor 2026, 東京ＡＢＣ! hello"),
            vec!["harbor", "2026", "東京", "hello"]
        );
    }

    #[test]
    fn terms_count_tokens_over_the_source_path_like_the_reference() {
        let index = index(&[("harbor", 1.0), ("invoice", 1.0)]);
        // The directory token shares the pooled term `harbor`, so the source
        // path contributes a second tf like the reference's relpath input.
        assert_eq!(
            index.terms_for("harbor/alpha.txt", "invoice harbor", 2),
            vec!["harbor", "invoice"]
        );
        // A flat file name has no directory token, so the body terms tie and
        // source order wins.
        assert_eq!(
            index.terms_for("alpha.txt", "invoice harbor", 2),
            vec!["invoice", "harbor"]
        );
    }

    #[test]
    fn filename_candidates_drop_stopwords_digits_and_single_letters() {
        assert_eq!(
            filename_candidates("bmk-en-invoice-a-12.txt"),
            vec!["invoice"]
        );
        assert_eq!(filename_candidates("DOCAB-1234.txt"), vec!["docab"]);
    }

    #[test]
    fn body_candidates_drop_coverage_tokens_and_deduplicate() {
        assert_eq!(
            body_candidates("bmcov12 harbor harbor 42 a 東京 東京"),
            vec!["harbor", "東京"]
        );
    }

    #[test]
    fn terms_rank_by_tf_times_idf_and_keep_source_order_on_ties() {
        let index = index(&[("harbor", 2.0), ("invoice", 2.0), ("third", 1.0)]);
        let terms = index.terms_for("harbor-note.txt", "invoice third", 2);
        assert_eq!(terms, vec!["harbor", "invoice"]);
    }

    #[test]
    fn query_ors_name_and_text_per_term_then_terms() {
        assert_eq!(
            build_query(&["harbor".to_string(), "invoice".to_string()]),
            "((kMDItemFSName == \"*harbor*\"cd || kMDItemTextContent == \"*harbor*\"cd) || \
             (kMDItemFSName == \"*invoice*\"cd || kMDItemTextContent == \"*invoice*\"cd))"
        );
        assert_eq!(
            build_query(&["solo".to_string()]),
            "(kMDItemFSName == \"*solo*\"cd || kMDItemTextContent == \"*solo*\"cd)"
        );
        assert_eq!(
            build_query(&["a".to_string(), "b".to_string(), "c".to_string()]),
            "((kMDItemFSName == \"*a*\"cd || kMDItemTextContent == \"*a*\"cd) || \
             (kMDItemFSName == \"*b*\"cd || kMDItemTextContent == \"*b*\"cd) || \
             (kMDItemFSName == \"*c*\"cd || kMDItemTextContent == \"*c*\"cd))"
        );
    }
}

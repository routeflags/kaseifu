//! Content similarity for a discovery whose candidate names carry no query term.
//!
//! Filename scoring is deliberately the first signal: a descriptive name is
//! cheap and works without reading a byte of content. When even the best
//! candidate name is weak (below [`CONTENT_RERANK_MAX_FILENAME`]), however,
//! that signal has little to say. This module compares the target and the best
//! candidate bodies with BM25 over the same term runs the body-query rule
//! already uses, so opaque or unrelated names can still be ordered by their
//! content.
//!
//! It is deliberately bounded: at most [`CONTENT_RERANK_LIMIT`] candidates are
//! read, and only plain text and Markdown are opened directly. A document
//! container or an unreadable file keeps its filename score. The rerank only
//! runs when the body supplied the query terms, the target is plain text or
//! Markdown, and the best filename score is below
//! [`CONTENT_RERANK_MAX_FILENAME`], so descriptive filenames and non-text
//! targets keep the existing order and cost no reads.

use std::collections::BTreeMap;
use std::path::Path;

use crate::discovery::query_terms::content_term_counts;
use crate::discovery::scoring::extension_of;
use crate::discovery::{QueryTermSource, SimilarFile};
use crate::repo_policy::extract_text;

/// Candidates considered for a body rerank; the ordered head of the filename
/// score, not the whole Spotlight result.
pub(crate) const CONTENT_RERANK_LIMIT: usize = 100;

/// The best filename score below which the body rerank runs.
///
/// Above it, a name carries strong evidence and already leaves room to lift a
/// content score without breaking the `0..=1` scale.
const CONTENT_RERANK_MAX_FILENAME: f64 = 0.85;

/// The minimum score assigned to a content-ordered candidate; it stays above
/// every filename score the gate admits (below `0.85`) and leaves room below
/// `1.0` for the rank.
const CONTENT_RERANK_TOP: f64 = 0.98;

/// Reorder the best candidates by BM25 body similarity when candidate
/// filenames carry little signal.
pub(crate) fn rerank_if_filenames_uninformative(
    results: &mut [SimilarFile],
    source: QueryTermSource,
    target_path: &Path,
) {
    if source != QueryTermSource::Body || results.is_empty() {
        return;
    }
    if !is_plain_text(target_path) {
        return;
    }
    let max_base = results
        .iter()
        .map(|f| f.similarity_score)
        .fold(0.0_f64, f64::max);
    if !max_base.is_finite() || max_base >= CONTENT_RERANK_MAX_FILENAME {
        return;
    }
    let Ok(target_text) = extract_text(target_path) else {
        return;
    };
    let target_terms = content_term_counts(&target_text);
    if target_terms.is_empty() {
        return;
    }

    // Match the product's filename order when choosing the head to read:
    // score descending, then path ascending. The mtime tie is left to the
    // later product sort; the head only decides which candidates are read.
    let mut selected: Vec<usize> = (0..results.len()).collect();
    selected.sort_by(|&a, &b| {
        results[b]
            .similarity_score
            .partial_cmp(&results[a].similarity_score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| results[a].path.cmp(&results[b].path))
    });
    selected.truncate(CONTENT_RERANK_LIMIT);

    let mut docs: Vec<(usize, BTreeMap<String, u32>)> = Vec::new();
    for &idx in &selected {
        if !is_plain_text(&results[idx].path) {
            continue;
        }
        let Ok(text) = extract_text(&results[idx].path) else {
            continue;
        };
        let counts = content_term_counts(&text);
        if !counts.is_empty() {
            docs.push((idx, counts));
        }
    }
    if docs.is_empty() {
        return;
    }
    let scores = bm25_scores(&target_terms, &docs);
    let max_score = scores
        .iter()
        .map(|(_, score)| *score)
        .fold(0.0_f64, f64::max);
    if max_score <= 0.0 {
        return;
    }

    let mut ranked: Vec<usize> = (0..docs.len()).collect();
    ranked.sort_by(|&a, &b| {
        scores[b]
            .1
            .partial_cmp(&scores[a].1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });

    // Only a candidate whose body was read and yielded terms is rescored. A
    // selected candidate that was not read (a document container, an
    // unreadable file, an empty body) keeps its filename score.
    let total = docs.len();
    for (position, &doc_pos) in ranked.iter().enumerate() {
        let idx = docs[doc_pos].0;
        let rank_score = CONTENT_RERANK_TOP
            + (1.0 - CONTENT_RERANK_TOP) * ((total - position) as f64 / total as f64);
        let file = &mut results[idx];
        file.similarity_score = rank_score.clamp(0.0, 1.0);
        file.content_similarity = scores[doc_pos].1 / max_score;
    }
}

fn is_plain_text(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    matches!(
        extension_of(name).as_deref(),
        Some("txt") | Some("md") | Some("markdown")
    )
}

/// BM25 scores of the target body against each candidate body.
///
/// `docs` carries the candidate index and its term counts in selection order;
/// ties keep that order. The target participates in document frequency and
/// average length, matching the comparison the benchmark records.
fn bm25_scores(
    target: &BTreeMap<String, u32>,
    docs: &[(usize, BTreeMap<String, u32>)],
) -> Vec<(usize, f64)> {
    let n = docs.len() + 1;
    let mut df: BTreeMap<&str, usize> = BTreeMap::new();
    for term in target.keys() {
        *df.entry(term.as_str()).or_insert(0) += 1;
    }
    for (_, counts) in docs {
        for term in counts.keys() {
            *df.entry(term.as_str()).or_insert(0) += 1;
        }
    }
    let target_len = target.values().map(|&count| count as usize).sum::<usize>();
    let total_len = target_len
        + docs
            .iter()
            .map(|(_, counts)| counts.values().map(|&count| count as usize).sum::<usize>())
            .sum::<usize>();
    let avg_len = total_len as f64 / n as f64;
    if avg_len == 0.0 {
        return docs.iter().map(|(idx, _)| (*idx, 0.0)).collect();
    }
    let k1 = 1.2;
    let b = 0.75;
    let n = n as f64;
    docs.iter()
        .map(|(idx, counts)| {
            let dl = counts.values().map(|&count| count as usize).sum::<usize>() as f64;
            let mut score = 0.0;
            for term in target.keys() {
                let Some(&tf) = counts.get(term) else {
                    continue;
                };
                let df = df.get(term.as_str()).copied().unwrap_or(0) as f64;
                let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
                let tf = tf as f64;
                score += idf * tf * (k1 + 1.0) / (tf + k1 * (1.0 - b + b * dl / avg_len));
            }
            (*idx, score)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bm25_prefers_the_matching_document() {
        let mut target = BTreeMap::new();
        target.insert("lantern".to_string(), 2);
        target.insert("harbour".to_string(), 1);
        let mut matching = BTreeMap::new();
        matching.insert("lantern".to_string(), 1);
        matching.insert("harbour".to_string(), 1);
        let mut other = BTreeMap::new();
        other.insert("unrelated".to_string(), 5);
        let scores = bm25_scores(&target, &[(7, matching), (9, other)]);
        assert!(scores[0].1 > scores[1].1);
        assert_eq!(scores[0].0, 7);
        assert_eq!(scores[1].1, 0.0);
    }

    #[test]
    fn plain_text_only_accepts_the_direct_formats() {
        assert!(is_plain_text(Path::new("/tmp/note.txt")));
        assert!(is_plain_text(Path::new("/tmp/note.MD")));
        assert!(!is_plain_text(Path::new("/tmp/note.pdf")));
        assert!(!is_plain_text(Path::new("/tmp/note")));
    }

    struct Scratch {
        root: std::path::PathBuf,
    }

    impl Scratch {
        fn new(tag: &str) -> Self {
            let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("tmp")
                .join(format!("kaseifu-content-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("scratch dir");
            Self { root }
        }

        fn write(&self, name: &str, text: &str) -> std::path::PathBuf {
            let path = self.root.join(name);
            std::fs::write(&path, text).expect("scratch file");
            path
        }

        fn write_nested(&self, dir: &str, name: &str, text: &str) -> std::path::PathBuf {
            let dir = self.root.join(dir);
            std::fs::create_dir_all(&dir).expect("scratch subdir");
            let path = dir.join(name);
            std::fs::write(&path, text).expect("scratch file");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn candidate(path: &std::path::Path, score: f64, matched: Vec<String>) -> SimilarFile {
        SimilarFile {
            path: path.to_path_buf(),
            parent_directory: path.parent().unwrap().to_string_lossy().to_string(),
            matched_terms: matched,
            similarity_score: score,
            filename_similarity: 0.0,
            token_similarity: 0.0,
            extension_match: 1.0,
            content_similarity: 0.0,
            modified_at: None,
        }
    }

    #[test]
    fn an_opaque_candidate_with_matching_body_moves_ahead() {
        let scratch = Scratch::new("rerank");
        let target = scratch.write("target.txt", "lantern harbour night");
        let matching = scratch.write("a.txt", "lantern harbour night tide");
        let unrelated = scratch.write("b.txt", "weather forecast rain");
        let mut results = vec![
            candidate(&unrelated, 0.8, Vec::new()),
            candidate(&matching, 0.2, Vec::new()),
        ];
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::Body, &target);
        assert!(results[1].content_similarity > 0.0);
        assert_eq!(results[1].content_similarity, 1.0);
        assert!(results[1].similarity_score > results[0].similarity_score);
        assert_eq!(results[0].content_similarity, 0.0);
    }

    #[test]
    fn a_strong_filename_keeps_the_filename_order() {
        let scratch = Scratch::new("filename-wins");
        let target = scratch.write("target.txt", "lantern harbour night");
        let matching = scratch.write("a.txt", "lantern harbour night");
        let unrelated = scratch.write("b.txt", "weather forecast rain");
        let mut results = vec![
            candidate(&unrelated, 0.2, Vec::new()),
            candidate(&matching, 0.95, vec!["lantern".to_string()]),
        ];
        let before: Vec<f64> = results.iter().map(|f| f.similarity_score).collect();
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::Body, &target);
        let after: Vec<f64> = results.iter().map(|f| f.similarity_score).collect();
        assert_eq!(before, after);
        assert_eq!(results[0].content_similarity, 0.0);
        assert_eq!(results[1].content_similarity, 0.0);
    }

    #[test]
    fn a_weak_filename_with_an_accidental_term_match_still_reads_content() {
        let scratch = Scratch::new("weak-name");
        let target = scratch.write("target.txt", "lantern harbour night");
        let matching = scratch.write("a.txt", "lantern harbour night");
        let unrelated = scratch.write("b.txt", "weather forecast rain");
        let mut results = vec![
            candidate(&unrelated, 0.8, Vec::new()),
            candidate(&matching, 0.2, vec!["lantern".to_string()]),
        ];
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::Body, &target);
        assert!(results[1].content_similarity > 0.0);
        assert!(results[1].similarity_score > results[0].similarity_score);
    }

    #[test]
    fn metadata_terms_never_read_candidate_bodies() {
        let scratch = Scratch::new("metadata");
        let target = scratch.write("target.txt", "lantern harbour night");
        let matching = scratch.write("a.txt", "lantern harbour night");
        let unrelated = scratch.write("b.txt", "weather forecast rain");
        let mut results = vec![
            candidate(&unrelated, 0.8, Vec::new()),
            candidate(&matching, 0.2, Vec::new()),
        ];
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::NameAndMetadata, &target);
        assert_eq!(results[0].similarity_score, 0.8);
        assert_eq!(results[1].similarity_score, 0.2);
        assert_eq!(results[0].content_similarity, 0.0);
    }

    #[test]
    fn read_bodies_with_no_shared_term_leave_order_and_scores_unchanged() {
        let scratch = Scratch::new("no-overlap");
        let target = scratch.write("target.txt", "lantern harbour night");
        let first = scratch.write("a.txt", "weather forecast rain");
        let second = scratch.write("b.txt", "market price report");
        let mut results = vec![
            candidate(&first, 0.8, Vec::new()),
            candidate(&second, 0.2, Vec::new()),
        ];
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::Body, &target);
        assert_eq!(results[0].path, first);
        assert_eq!(results[1].path, second);
        assert_eq!(results[0].similarity_score, 0.8);
        assert_eq!(results[1].similarity_score, 0.2);
        assert_eq!(results[0].content_similarity, 0.0);
        assert_eq!(results[1].content_similarity, 0.0);
    }

    #[test]
    fn non_text_or_empty_candidates_only_leave_scores_unchanged() {
        let scratch = Scratch::new("no-readable-bodies");
        let target = scratch.write("target.txt", "lantern harbour night");
        let pdf = scratch.write("a.pdf", "lantern harbour night tide");
        let empty = scratch.write("b.txt", "");
        let mut results = vec![
            candidate(&pdf, 0.8, Vec::new()),
            candidate(&empty, 0.2, Vec::new()),
        ];
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::Body, &target);
        assert_eq!(results[0].similarity_score, 0.8);
        assert_eq!(results[1].similarity_score, 0.2);
        assert_eq!(results[0].content_similarity, 0.0);
        assert_eq!(results[1].content_similarity, 0.0);
    }

    #[test]
    fn rescored_candidates_stay_in_bounds_with_the_top_at_one() {
        let scratch = Scratch::new("bounds");
        let target = scratch.write("target.txt", "lantern harbour night");
        let best = scratch.write("a.txt", "lantern harbour night tide");
        let middle = scratch.write("b.txt", "lantern harbour weather");
        let weak = scratch.write("c.txt", "lantern market price");
        let mut results = vec![
            candidate(&weak, 0.3, Vec::new()),
            candidate(&middle, 0.2, Vec::new()),
            candidate(&best, 0.1, Vec::new()),
        ];
        rerank_if_filenames_uninformative(&mut results, QueryTermSource::Body, &target);
        let best_file = results.iter().find(|f| f.path == best).expect("best");
        assert_eq!(best_file.similarity_score, 1.0);
        assert_eq!(best_file.content_similarity, 1.0);
        for file in &results {
            assert!(
                (0.0..=1.0).contains(&file.similarity_score),
                "{} outside 0..=1",
                file.similarity_score
            );
            assert!(
                (0.0..=1.0).contains(&file.content_similarity),
                "{} outside 0..=1",
                file.content_similarity
            );
        }
        let middle_file = results.iter().find(|f| f.path == middle).expect("middle");
        let weak_file = results.iter().find(|f| f.path == weak).expect("weak");
        assert!(best_file.similarity_score > middle_file.similarity_score);
        assert!(middle_file.similarity_score > weak_file.similarity_score);
    }

    fn target_name_and_ext(target: &Path) -> (&str, Option<&str>) {
        let name = target
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("target.txt");
        (name, target.extension().and_then(|ext| ext.to_str()))
    }

    fn scan_paths(
        terms: &[&str],
        source: QueryTermSource,
        target: &Path,
        candidates: &[&Path],
    ) -> Vec<SimilarFile> {
        let terms: Vec<String> = terms.iter().map(|term| (*term).to_string()).collect();
        let found: Vec<String> = candidates
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        let (target_file_name, target_ext) = target_name_and_ext(target);
        crate::discovery::scan_similar_files_with(
            &terms,
            source,
            target_file_name,
            target_ext,
            target,
            "",
            |_query, _limit| Ok(found.clone()),
        )
        .expect("the scan runs")
        .files
    }

    fn file_at<'a>(files: &'a [SimilarFile], path: &Path) -> &'a SimilarFile {
        files
            .iter()
            .find(|file| file.path.as_path() == path)
            .expect("the candidate is in the scan result")
    }

    fn filename_score(target: &Path, candidate: &Path, terms: &[&str]) -> f64 {
        let terms: Vec<String> = terms.iter().map(|term| (*term).to_string()).collect();
        let (target_file_name, target_ext) = target_name_and_ext(target);
        crate::discovery::score_file(
            target_file_name,
            target_ext,
            &candidate.to_string_lossy(),
            &terms,
        )
        .score
    }

    #[test]
    fn a_body_scan_with_weak_names_reranks_by_content() {
        let scratch = Scratch::new("scan-rerank");
        let target = scratch.write("target.txt", "lantern harbour night");
        let unrelated = scratch.write("aaaa.txt", "weather forecast rain");
        let matching = scratch.write("bbbb.txt", "lantern harbour night tide");
        let mut files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &[&unrelated, &matching],
        );
        assert_eq!(file_at(&files, &matching).content_similarity, 1.0);
        assert_eq!(file_at(&files, &unrelated).content_similarity, 0.0);
        assert!(
            file_at(&files, &matching).similarity_score
                > file_at(&files, &unrelated).similarity_score
        );
        files.sort_by(|a, b| {
            b.similarity_score
                .partial_cmp(&a.similarity_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        assert_eq!(files[0].path, matching);
    }

    #[test]
    fn a_strong_filename_candidate_keeps_the_content_rerank_off_in_a_scan() {
        let scratch = Scratch::new("scan-strong");
        let target = scratch.write("target.txt", "lantern harbour night");
        let strong = scratch.write_nested("copy", "target.txt", "weather forecast rain");
        let weak = scratch.write("bbbb.txt", "lantern harbour night tide");
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &[&weak, &strong],
        );
        assert!(
            file_at(&files, &strong).similarity_score >= CONTENT_RERANK_MAX_FILENAME,
            "the fixture needs a strong filename"
        );
        assert_eq!(file_at(&files, &strong).content_similarity, 0.0);
        assert_eq!(file_at(&files, &weak).content_similarity, 0.0);
        assert_eq!(
            file_at(&files, &weak).similarity_score,
            filename_score(&target, &weak, &["lantern", "harbour", "night"])
        );
    }

    #[test]
    fn a_metadata_scan_never_reranks_from_bodies() {
        let scratch = Scratch::new("scan-metadata");
        let target = scratch.write("target.txt", "lantern harbour night");
        let matching = scratch.write("bbbb.txt", "lantern harbour night tide");
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::NameAndMetadata,
            &target,
            &[&matching],
        );
        assert_eq!(file_at(&files, &matching).content_similarity, 0.0);
        assert_eq!(
            file_at(&files, &matching).similarity_score,
            filename_score(&target, &matching, &["lantern", "harbour", "night"])
        );
    }

    #[test]
    fn a_non_text_candidate_is_not_opened_by_the_rerank() {
        let scratch = Scratch::new("scan-pdf");
        let target = scratch.write("target.txt", "lantern harbour night");
        let pdf = scratch.write("aaaa.pdf", "lantern harbour night");
        let matching = scratch.write("bbbb.txt", "lantern harbour night tide");
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &[&pdf, &matching],
        );
        assert!(file_at(&files, &matching).content_similarity > 0.0);
        assert_eq!(file_at(&files, &pdf).content_similarity, 0.0);
        assert_eq!(
            file_at(&files, &pdf).similarity_score,
            filename_score(&target, &pdf, &["lantern", "harbour", "night"])
        );
    }

    #[test]
    fn a_non_text_target_never_triggers_the_content_rerank() {
        let scratch = Scratch::new("scan-target-pdf");
        let target = scratch.write("target.pdf", "lantern harbour night");
        let matching = scratch.write("bbbb.txt", "lantern harbour night tide");
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &[&matching],
        );
        assert_eq!(file_at(&files, &matching).content_similarity, 0.0);
        assert_eq!(
            file_at(&files, &matching).similarity_score,
            filename_score(&target, &matching, &["lantern", "harbour", "night"])
        );
    }

    #[test]
    fn the_candidate_selection_limit_bounds_the_rerank() {
        let scratch = Scratch::new("scan-limit");
        let target = scratch.write("target.txt", "lantern harbour night");
        let paths: Vec<std::path::PathBuf> = (1..=CONTENT_RERANK_LIMIT + 1)
            .map(|index| {
                let name = format!("target{index:03}.txt");
                let body = if index == 1 || index == CONTENT_RERANK_LIMIT + 1 {
                    "lantern harbour night tide"
                } else {
                    "weather forecast rain"
                };
                scratch.write(&name, body)
            })
            .collect();
        let refs: Vec<&Path> = paths.iter().map(std::path::PathBuf::as_path).collect();
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &refs,
        );
        assert!(file_at(&files, &paths[0]).content_similarity > 0.0);
        let beyond = file_at(&files, &paths[CONTENT_RERANK_LIMIT]);
        assert_eq!(beyond.content_similarity, 0.0);
        assert_eq!(
            beyond.similarity_score,
            filename_score(
                &target,
                &paths[CONTENT_RERANK_LIMIT],
                &["lantern", "harbour", "night"]
            )
        );
    }

    #[test]
    fn equal_content_scores_break_ties_by_selection_path_order() {
        let scratch = Scratch::new("scan-ties");
        let target = scratch.write("target.txt", "lantern harbour night");
        let dddd = scratch.write("dddd.txt", "lantern harbour night tide");
        let cccc = scratch.write("cccc.txt", "lantern harbour night tide");
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &[&dddd, &cccc],
        );
        let first = file_at(&files, &cccc);
        let second = file_at(&files, &dddd);
        assert_eq!(first.content_similarity, 1.0);
        assert_eq!(second.content_similarity, 1.0);
        assert!(first.similarity_score > second.similarity_score);
    }

    #[test]
    fn an_empty_or_missing_target_body_leaves_filename_scores_intact() {
        let scratch = Scratch::new("scan-target-body");
        let empty = scratch.write_nested("empty", "target.txt", "");
        let missing = scratch.root.join("missing").join("target.txt");
        let candidate = scratch.write("aaaa.txt", "weather forecast rain");
        let matching = scratch.write("bbbb.txt", "lantern harbour night tide");
        for target in [&empty, &missing] {
            let files = scan_paths(
                &["lantern", "harbour", "night"],
                QueryTermSource::Body,
                target,
                &[&candidate, &matching],
            );
            assert_eq!(file_at(&files, &matching).content_similarity, 0.0);
            assert_eq!(
                file_at(&files, &matching).similarity_score,
                filename_score(target, &matching, &["lantern", "harbour", "night"])
            );
            assert_eq!(file_at(&files, &candidate).content_similarity, 0.0);
        }
    }

    #[test]
    fn an_empty_or_unreadable_candidate_keeps_its_filename_score() {
        let scratch = Scratch::new("scan-candidate-bodies");
        let target = scratch.write("target.txt", "lantern harbour night");
        let empty = scratch.write("aaaa.txt", "");
        let unreadable = scratch.root.join("cccc.txt");
        std::fs::create_dir_all(&unreadable).expect("a directory named like a text file");
        let matching = scratch.write("bbbb.txt", "lantern harbour night tide");
        let files = scan_paths(
            &["lantern", "harbour", "night"],
            QueryTermSource::Body,
            &target,
            &[&empty, &unreadable, &matching],
        );
        assert!(file_at(&files, &matching).content_similarity > 0.0);
        for skipped in [&empty, &unreadable] {
            assert_eq!(file_at(&files, skipped).content_similarity, 0.0);
            assert_eq!(
                file_at(&files, skipped).similarity_score,
                filename_score(&target, skipped, &["lantern", "harbour", "night"])
            );
        }
    }
}

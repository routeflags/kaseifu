use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Similar file found during discovery phase
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarFile {
    /// Full path to the similar file
    pub path: PathBuf,
    /// Parent directory that contains this similar file
    pub parent_directory: String,
    /// Terms that matched in this file's metadata/title
    pub matched_terms: Vec<String>,
    /// Ordering score (0..=1). Filename scores follow the weighted formula;
    /// content-ordered candidates occupy the top band `0.98..=1.0`.
    pub similarity_score: f64,
    /// Normalized filename similarity (0..=1). Default 0 for old JSON.
    #[serde(default)]
    pub filename_similarity: f64,
    /// Token-set similarity (0..=1). Default 0 for old JSON.
    #[serde(default)]
    pub token_similarity: f64,
    /// Extension match (1.0 or 0.0). Default 0 for old JSON.
    #[serde(default)]
    pub extension_match: f64,
    /// Body similarity used when candidate file names carry no query term
    /// (0..=1). Default 0 for old JSON and filename-scored candidates.
    #[serde(default)]
    pub content_similarity: f64,
    /// Evidence mtime as RFC3339 (None when unavailable). Default None
    /// for old JSON. Used only for the directory age adjustment.
    #[serde(default)]
    pub modified_at: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_json_without_content_similarity_defaults_to_zero() {
        let legacy = r#"{
            "path": "/tmp/example.txt",
            "parent_directory": "/tmp",
            "matched_terms": ["example"],
            "similarity_score": 0.5,
            "filename_similarity": 0.5,
            "token_similarity": 0.1,
            "extension_match": 1.0,
            "modified_at": null
        }"#;
        let file: SimilarFile = serde_json::from_str(legacy).expect("legacy JSON parses");
        assert_eq!(file.content_similarity, 0.0);
        assert_eq!(file.similarity_score, 0.5);
        assert_eq!(file.extension_match, 1.0);
    }
}

//! Moving one confirmed copy to the Trash (issue #69).
//!
//! kaseifu does not have a delete. The owner's decision (2026-12-13) is that
//! the only removal is `NSFileManager.trashItemAtURL`, reached through the
//! existing Swift bridge: a hand-written Trash in Rust would re-invent the
//! platform's own de-collision, per-volume Trash folders and restore metadata,
//! which is exactly what the owner's reason for choosing the SDK rules out.
//!
//! Two consequences shape this module:
//!
//! - the path inside the Trash is only known **after** the call (the Trash
//!   renames a second `report.pdf` to `report 2.pdf`), so the journal stores the
//!   row as pending first and the resulting path second;
//! - a build without Swift (`cfg(kaseifu_fm_stub = ...)`) has no Trash at all,
//!   and `--execute` refuses before it touches anything ([`STUB_REFUSAL`]).

use std::path::{Path, PathBuf};

/// What a build without the Swift bridge says when `--execute` is passed.
///
/// It names the one thing missing and the one way to read the report; nothing
/// was moved when it is printed.
pub const STUB_REFUSAL: &str = "this build cannot move a file to the Trash: it has no Swift bridge (the Foundation \
Models SDK or a Swift toolchain was missing when kaseifu was built)\n\
nothing was moved; run without --execute to read the report";

/// The Trash a run uses: a path in, the path inside the Trash out.
///
/// A function boundary rather than a trait, so a test injects one closure and
/// no test ever touches a real Trash (`#[ignore]`d test aside).
pub type TrashFn<'a> = &'a dyn Fn(&Path) -> Result<PathBuf, String>;

/// True when this build linked the Swift bridge and can move a file to the
/// Trash.
pub fn bridge_available() -> bool {
    crate::semantic::ffi::BRIDGE_KIND == "swift"
}

/// Ask the bridge to move one file to the Trash.
///
/// The answer names where the file went; the caller stores it and only then
/// marks the journal row successful.
pub fn move_to_trash(path: &Path) -> Result<PathBuf, String> {
    let payload = crate::semantic::ffi::trash_item(path).map_err(|error| error.to_string())?;
    parse_response(&payload)
}

/// Read one bridge answer: the Trash path on success, the reason otherwise.
pub fn parse_response(payload: &str) -> Result<PathBuf, String> {
    let document: serde_json::Value = serde_json::from_str(payload)
        .map_err(|error| format!("the Trash answer was not JSON ({error})"))?;
    if document["status"].as_str() == Some("success") {
        return match document["trash_path"].as_str() {
            Some(path) if !path.is_empty() => Ok(PathBuf::from(path)),
            _ => Err("the Trash answered success but named no path".to_string()),
        };
    }
    let error = &document["error"];
    let kind = error["kind"].as_str().unwrap_or("internal");
    let detail = error["detail"]
        .as_str()
        .or_else(|| error["reason"].as_str());
    Err(match detail {
        Some(detail) => format!("{kind}: {detail}"),
        None => kind.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_answer_names_where_the_file_went() {
        let path =
            parse_response(r#"{"status":"success","trash_path":"/Users/me/.Trash/report 2.pdf"}"#)
                .expect("parsed");
        assert_eq!(path, PathBuf::from("/Users/me/.Trash/report 2.pdf"));
    }

    #[test]
    fn a_failed_answer_carries_the_reason() {
        let reason = parse_response(
            r#"{"status":"error","error":{"kind":"trash-failed","detail":"NSCocoaErrorDomain 4"}}"#,
        )
        .expect_err("refused");
        assert_eq!(reason, "trash-failed: NSCocoaErrorDomain 4");
    }

    #[test]
    fn an_unreadable_answer_is_refused_rather_than_guessed() {
        assert!(
            parse_response("not json")
                .expect_err("refused")
                .contains("not JSON")
        );
        assert!(
            parse_response(r#"{"status":"success"}"#)
                .expect_err("refused")
                .contains("named no path")
        );
    }
}

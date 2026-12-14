//! `kaseifu duplicates` report (issue #69).
//!
//! The shape the issue fixed: the anchor with its size and digest, which sources
//! ran and what each contributed, one line per copy with its state, the bytes
//! the copies hold together, and one result line. A report and an executed run
//! print the same lines and differ in the action each copy carries, so reading a
//! plan and reading a run are the same act.
//!
//! Nothing here decides anything: the scan carries every state and this module
//! only words them. ASCII only; Rich wraps the same lines in the shared frame
//! (see `emit_report`).

use crate::duplicates::{Action, CopyState, Scan};

/// The sentence a run without the walk gets when no candidate came back at all.
///
/// The default reads only the index, and the index misses a file that was just
/// written (measured: a file in a home directory was still absent from a size
/// query after 60 s). A run that found nothing therefore names the flag that
/// searches the disk, so that "no copies" is never read as "the disk is clean".
const WALK_OFF_NOTE: &str =
    "the Spotlight index knows no other file of this size; pass --walk to also search the disk";

/// What the caller knows that the scan does not: the mode, and the sentence
/// that explains why `--execute` moved nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReportContext<'a> {
    /// Whether the run moved files to the Trash (`--execute`).
    pub executed: bool,
    /// Why nothing was moved even though `--execute` was passed (no terminal
    /// and no `--yes`).
    pub hold: Option<&'a str>,
}

impl ReportContext<'_> {
    /// True when a run only reports.
    fn report_only(&self) -> bool {
        !self.executed || self.hold.is_some()
    }
}

/// The text report, in the order the issue lists it.
pub fn report_lines(scan: &Scan, context: &ReportContext<'_>) -> Vec<String> {
    let mut lines = vec![
        format!("anchor: {}", scan.anchor.path.display()),
        format!("size: {} bytes", scan.anchor.size),
        format!("sha256: {}", scan.anchor.sha256),
        format!("sources: {}", sources_line(scan)),
    ];
    lines.extend(root_lines(scan));
    lines.push(format!("index_hits: {}", scan.sources.index_hits));
    lines.push(format!("walk_hits: {}", scan.sources.walk_hits));
    lines.push(format!("candidates: {}", scan.sources.candidates));
    lines.extend(walk_note_lines(scan));
    lines.extend(scan.copies.iter().map(copy_line));
    lines.push(format!("reclaimable_bytes: {}", scan.reclaimable_bytes()));
    lines.push(result_line(scan));
    if !context.report_only() {
        lines.push(format!("trash: {}", trashed_line(scan)));
    }
    lines.push(mode_line(context));
    lines
}

/// Which sources ran, and the fact a reader must not have to guess when the
/// walk was turned off.
fn sources_line(scan: &Scan) -> String {
    match (scan.sources.index, scan.sources.walk) {
        (true, true) => "index, walk".to_string(),
        (true, false) => {
            "index only (the walk is off: pass --walk to also search the disk)".to_string()
        }
        (false, true) => "walk only".to_string(),
        (false, false) => "none (nothing was searched)".to_string(),
    }
}

/// The line a walk-off run gets when it has nothing to show, and nothing
/// otherwise.
fn walk_off_note(scan: &Scan) -> Option<&'static str> {
    if scan.sources.walk || scan.sources.candidates > 0 || scan.sources.index_error.is_some() {
        return None;
    }
    Some(WALK_OFF_NOTE)
}

/// The walk roots, when the walk ran.
fn root_lines(scan: &Scan) -> Vec<String> {
    if !scan.sources.walk {
        return Vec::new();
    }
    if scan.sources.roots.is_empty() {
        return vec!["roots: none (the home directory did not resolve)".to_string()];
    }
    let roots: Vec<String> = scan
        .sources
        .roots
        .iter()
        .map(|root| root.display().to_string())
        .collect();
    vec![format!("roots: {}", roots.join(", "))]
}

/// The facts about a bounded run that a person has to be told: what was not
/// entered, and what the index could not answer.
fn walk_note_lines(scan: &Scan) -> Vec<String> {
    let mut lines = Vec::new();
    if scan.sources.skipped_roots > 0 {
        lines.push(format!(
            "skipped trees: {} (protected; never entered)",
            scan.sources.skipped_roots
        ));
    }
    if scan.sources.walk_symlinks > 0 {
        lines.push(format!(
            "skipped symlinks: {} (a link is never followed)",
            scan.sources.walk_symlinks
        ));
    }
    if scan.sources.walk_errors > 0 {
        lines.push(format!(
            "unreadable folders in the walk: {}",
            scan.sources.walk_errors
        ));
    }
    if let Some(reason) = &scan.sources.index_error {
        lines.push(format!("index error: {reason}"));
    }
    if scan.sources.index_truncated {
        lines.push(
            "index truncated: the index answered with as many paths as one run reads".to_string(),
        );
    }
    if let Some(note) = walk_off_note(scan) {
        lines.push(format!("note: {note}"));
    }
    lines
}

/// One copy: its state, its size, and what happened to it.
fn copy_line(copy: &crate::duplicates::Copy) -> String {
    let mut line = format!("{}: {}", copy.state.as_str(), copy.path.display());
    if let Some(size) = copy.size {
        line.push_str(&format!(" ({size} bytes)"));
    }
    if let Some(reason) = &copy.reason {
        line.push_str(&format!(": {reason}"));
    }
    line.push_str(&action_suffix(copy));
    line
}

/// What `--execute` did with one copy (nothing in a report).
fn action_suffix(copy: &crate::duplicates::Copy) -> String {
    match copy.action {
        Action::Kept => String::new(),
        Action::Trashed => match &copy.trash_path {
            Some(path) => format!(" -> moved to Trash: {}", path.display()),
            None => " -> moved to the Trash".to_string(),
        },
        Action::Failed => match &copy.error {
            Some(error) => format!(" -> not moved: {error}"),
            None => " -> not moved".to_string(),
        },
    }
}

/// How many copies were moved, and how many bytes that is.
fn trashed_line(scan: &Scan) -> String {
    let moved: Vec<&crate::duplicates::Copy> = scan
        .copies
        .iter()
        .filter(|copy| copy.action == Action::Trashed)
        .collect();
    let bytes: u64 = moved.iter().filter_map(|copy| copy.size).sum();
    format!(
        "{} moved to the Trash, {bytes} bytes; undo brings them back",
        moved.len()
    )
}

/// The one sentence that states what the run did.
fn result_line(scan: &Scan) -> String {
    let identical = scan.count(CopyState::Identical);
    let mut line = format!(
        "result: {} identical {}, {} bytes reclaimable",
        identical,
        copies_word(identical),
        scan.reclaimable_bytes()
    );
    for state in [
        CopyState::Protected,
        CopyState::Linked,
        CopyState::Unreadable,
        CopyState::Skipped,
    ] {
        let count = scan.count(state);
        if count > 0 {
            line.push_str(&format!(", {count} {}", state.as_str()));
        }
    }
    if identical == 0 {
        line.push_str("; no byte-identical copy was found");
    }
    line
}

/// `1 copy` / `2 copies`: the report never says "1 copies".
fn copies_word(count: usize) -> &'static str {
    if count == 1 { "copy" } else { "copies" }
}

/// The mode line: what the run did, or what it would do.
fn mode_line(context: &ReportContext<'_>) -> String {
    if let Some(hold) = context.hold {
        return format!("mode: report (nothing is moved: {hold})");
    }
    if context.executed {
        return "mode: execute (the identical copies were moved to the Trash)".to_string();
    }
    "mode: report (nothing is moved; pass --execute to move the identical copies to the \
     Trash)"
        .to_string()
}

/// The JSON report: one `duplicates` document, keys add-only.
pub fn report_json(scan: &Scan, context: &ReportContext<'_>) -> serde_json::Value {
    let copies: Vec<serde_json::Value> = scan.copies.iter().map(copy_json).collect();
    let trashed = scan
        .copies
        .iter()
        .filter(|copy| copy.action == Action::Trashed)
        .count();
    serde_json::json!({
        "duplicates": {
            "anchor": {
                "path": scan.anchor.path.to_string_lossy(),
                "size": scan.anchor.size,
                "sha256": scan.anchor.sha256,
            },
            "sources": {
                "index": scan.sources.index,
                "walk": scan.sources.walk,
                "index_hits": scan.sources.index_hits,
                "walk_hits": scan.sources.walk_hits,
                "candidates": scan.sources.candidates,
                "roots": scan
                    .sources
                    .roots
                    .iter()
                    .map(|root| root.to_string_lossy())
                    .collect::<Vec<_>>(),
                "skipped_roots": scan.sources.skipped_roots,
                "walk_symlinks": scan.sources.walk_symlinks,
                "walk_errors": scan.sources.walk_errors,
                "index_error": scan.sources.index_error,
                "index_truncated": scan.sources.index_truncated,
            },
            "copies": copies,
            "identical": scan.count(CopyState::Identical),
            "protected": scan.count(CopyState::Protected),
            "linked": scan.count(CopyState::Linked),
            "unreadable": scan.count(CopyState::Unreadable),
            "skipped": scan.count(CopyState::Skipped),
            "size_only_matches": scan.size_only_matches,
            "reclaimable_bytes": scan.reclaimable_bytes(),
            "note": walk_off_note(scan),
            "executed": context.executed && context.hold.is_none(),
            "trashed": trashed,
            "failed": scan.copies.iter().filter(|copy| copy.action == Action::Failed).count(),
            "failures": scan.failures(),
        }
    })
}

/// One copy as JSON. Every key is always there, with `null` where it has no
/// value, so a consumer never has to tell "absent" from "not yet known".
fn copy_json(copy: &crate::duplicates::Copy) -> serde_json::Value {
    serde_json::json!({
        "path": copy.path.to_string_lossy(),
        "state": copy.state.as_str(),
        "size": copy.size,
        "reason": copy.reason,
        "action": copy.action.as_str(),
        "trash_path": copy.trash_path.as_ref().map(|path| path.to_string_lossy()),
        "error": copy.error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duplicates::{Anchor, Copy, Sources};
    use std::path::PathBuf;

    fn scan_with(copies: Vec<Copy>) -> Scan {
        Scan {
            anchor: Anchor {
                path: PathBuf::from("/tmp/anchor.bin"),
                size: 4,
                sha256: "abc".to_string(),
            },
            sources: Sources {
                index: true,
                walk: true,
                index_hits: 2,
                walk_hits: 1,
                candidates: 3,
                roots: vec![PathBuf::from("/tmp")],
                ..Sources::default()
            },
            copies,
            size_only_matches: 1,
        }
    }

    fn copy(state: CopyState, name: &str, size: Option<u64>) -> Copy {
        Copy {
            path: PathBuf::from(format!("/tmp/{name}")),
            state,
            size,
            reason: None,
            action: Action::Kept,
            trash_path: None,
            error: None,
            snapshot: None,
        }
    }

    #[test]
    fn a_report_states_the_anchor_the_sources_and_every_copy() {
        let scan = scan_with(vec![
            copy(CopyState::Identical, "copy.bin", Some(4)),
            copy(CopyState::Protected, "Library/x.bin", Some(4)),
        ]);
        let lines = report_lines(&scan, &ReportContext::default());
        assert_eq!(lines[0], "anchor: /tmp/anchor.bin");
        assert_eq!(lines[1], "size: 4 bytes");
        assert_eq!(lines[2], "sha256: abc");
        assert_eq!(lines[3], "sources: index, walk");
        assert!(lines.contains(&"index_hits: 2".to_string()), "{lines:?}");
        assert!(lines.contains(&"walk_hits: 1".to_string()), "{lines:?}");
        assert!(
            lines.contains(&"identical: /tmp/copy.bin (4 bytes)".to_string()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"protected: /tmp/Library/x.bin (4 bytes)".to_string()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"reclaimable_bytes: 4".to_string()),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line == "mode: report (nothing is moved; pass --execute to move the identical copies to the Trash)"),
            "{lines:?}"
        );
    }

    #[test]
    fn the_default_run_says_the_walk_is_off_and_names_the_flag() {
        let mut scan = scan_with(Vec::new());
        scan.sources.walk = false;
        scan.sources.walk_hits = 0;
        scan.sources.roots.clear();
        let lines = report_lines(&scan, &ReportContext::default());
        assert_eq!(
            lines[3],
            "sources: index only (the walk is off: pass --walk to also search the disk)"
        );
        assert!(lines.contains(&"walk_hits: 0".to_string()), "{lines:?}");
        assert!(
            !lines.iter().any(|line| line.starts_with("roots:")),
            "a walk that did not run states no root: {lines:?}"
        );
    }

    #[test]
    fn a_walk_off_run_with_no_candidate_says_the_index_knows_nothing() {
        let mut scan = scan_with(Vec::new());
        scan.sources.walk = false;
        scan.sources.index_hits = 0;
        scan.sources.walk_hits = 0;
        scan.sources.candidates = 0;
        scan.sources.roots.clear();
        let lines = report_lines(&scan, &ReportContext::default());
        assert!(
            lines.contains(
                &"note: the Spotlight index knows no other file of this size; pass --walk to also search the disk".to_string()
            ),
            "{lines:?}"
        );
        assert_eq!(lines[4], "index_hits: 0", "{lines:?}");
    }

    #[test]
    fn a_walk_off_run_that_found_a_candidate_gives_no_note() {
        let mut scan = scan_with(vec![copy(CopyState::Identical, "copy.bin", Some(4))]);
        scan.sources.walk = false;
        scan.sources.walk_hits = 0;
        scan.sources.roots.clear();
        let lines = report_lines(&scan, &ReportContext::default());
        assert!(
            !lines.iter().any(|line| line.starts_with("note:")),
            "a run with candidates says nothing extra: {lines:?}"
        );
        assert!(
            scan.sources.candidates > 0,
            "the fixture has candidates to report"
        );
    }

    #[test]
    fn a_walk_run_with_no_candidate_gives_no_note() {
        let mut scan = scan_with(Vec::new());
        scan.sources.candidates = 0;
        let lines = report_lines(&scan, &ReportContext::default());
        assert!(
            !lines.iter().any(|line| line.starts_with("note:")),
            "the walk already searched the disk: {lines:?}"
        );
    }

    #[test]
    fn an_index_that_could_not_be_asked_gives_no_note() {
        let mut scan = scan_with(Vec::new());
        scan.sources.walk = false;
        scan.sources.candidates = 0;
        scan.sources.index_error = Some("mdfind is not available".to_string());
        scan.sources.roots.clear();
        let lines = report_lines(&scan, &ReportContext::default());
        assert!(
            !lines.iter().any(|line| line.starts_with("note:")),
            "an index error is itself the explanation: {lines:?}"
        );
        assert!(
            lines.contains(&"index error: mdfind is not available".to_string()),
            "{lines:?}"
        );
    }

    #[test]
    fn an_executed_run_says_where_each_copy_went() {
        let mut moved = copy(CopyState::Identical, "copy.bin", Some(4));
        moved.action = Action::Trashed;
        moved.trash_path = Some(PathBuf::from("/tmp/Trash/copy.bin"));
        let mut refused = copy(CopyState::Identical, "other.bin", Some(4));
        refused.action = Action::Failed;
        refused.error = Some("it was not moved: its size changed after it was hashed".to_string());
        let scan = scan_with(vec![moved, refused]);
        let lines = report_lines(
            &scan,
            &ReportContext {
                executed: true,
                hold: None,
            },
        );
        assert!(
            lines.contains(
                &"identical: /tmp/copy.bin (4 bytes) -> moved to Trash: /tmp/Trash/copy.bin"
                    .to_string()
            ),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("-> not moved: it was not moved: its size changed")),
            "{lines:?}"
        );
        assert!(
            lines.contains(
                &"trash: 1 moved to the Trash, 4 bytes; undo brings them back".to_string()
            ),
            "{lines:?}"
        );
    }

    #[test]
    fn a_held_execute_says_why_nothing_moved() {
        let scan = scan_with(vec![copy(CopyState::Identical, "copy.bin", Some(4))]);
        let lines = report_lines(
            &scan,
            &ReportContext {
                executed: false,
                hold: Some("pass --yes"),
            },
        );
        assert!(
            lines.contains(&"mode: report (nothing is moved: pass --yes)".to_string()),
            "{lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.starts_with("trash:")),
            "{lines:?}"
        );
    }

    #[test]
    fn the_json_carries_every_fixed_key() {
        let scan = scan_with(vec![copy(CopyState::Identical, "copy.bin", Some(4))]);
        let document = report_json(&scan, &ReportContext::default());
        let root = &document["duplicates"];
        for key in [
            "anchor",
            "sources",
            "copies",
            "identical",
            "protected",
            "linked",
            "unreadable",
            "skipped",
            "reclaimable_bytes",
            "note",
            "executed",
            "trashed",
            "failed",
            "failures",
        ] {
            assert!(root.get(key).is_some(), "missing {key}: {document}");
        }
        assert_eq!(root["anchor"]["sha256"], "abc");
        let copy = &root["copies"][0];
        for key in [
            "path",
            "state",
            "size",
            "reason",
            "action",
            "trash_path",
            "error",
        ] {
            assert!(copy.get(key).is_some(), "missing {key}: {document}");
        }
        assert_eq!(copy["state"], "identical");
        assert_eq!(copy["action"], "kept");
        assert_eq!(root["sources"]["index"], true);
    }
}

//! v146: `kaseifu duplicates` (issue #69).
//!
//! The scenarios run the real decision code on a real temporary tree. The two
//! things a test must never touch are injected instead:
//!
//! - the **Spotlight index**, because reading it would read the developer's
//!   index (the same reason `spotlight::search_in_with` takes a runner);
//! - the **Trash**, because a test must never move a user's file into it. One
//!   `#[ignore]`d test does use the real Trash, and it is the one that proves the
//!   bridge works.
//!
//! The walk is the real walk; its protection facts are fixed so the machine's
//! home directory cannot change the answer.

use kaseifu::duplicates::{
    self, Action, CopyState, Deps, Options, ProtectionEnv, Scan, WalkOutcome,
};
use kaseifu::storage::history::OperationHistory;
use std::path::{Path, PathBuf};

/// A temporary tree that removes itself (unless a test changed permissions).
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "kaseifu-v146-duplicates-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent folder");
        }
        std::fs::write(&path, bytes).expect("file");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The walk with fixed protection facts (no path here is under the machine's
/// home, so nothing is protected by accident).
fn walk_with(roots: &[PathBuf], size: u64) -> WalkOutcome {
    let env = ProtectionEnv {
        home: Some(PathBuf::from("/Users/me")),
    };
    duplicates::scan::walk_roots_in(roots, size, &env)
}

/// An index that answers with exactly `hits`.
fn index_of(hits: Vec<PathBuf>) -> impl Fn(&str) -> Result<Vec<PathBuf>, String> {
    move |_query| Ok(hits.clone())
}

/// A Trash that refuses, for every scenario that must not move anything.
fn refusing_trash(path: &Path) -> Result<PathBuf, String> {
    Err(format!("a test refused to trash {}", path.display()))
}

/// A stand-in Trash that really moves the file into `<tree>/Trash`, the way the
/// platform's own Trash would (including a new name that is already there).
fn trash_in<'a>(trash_dir: &'a Path) -> impl Fn(&Path) -> Result<PathBuf, String> + 'a {
    move |path| {
        std::fs::create_dir_all(trash_dir).map_err(|error| error.to_string())?;
        let name = path
            .file_name()
            .ok_or_else(|| format!("{} has no file name", path.display()))?;
        let mut destination = trash_dir.join(name);
        let mut index = 2;
        while destination.exists() {
            let stem = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let extension = path
                .extension()
                .map(|value| format!(".{}", value.to_string_lossy()))
                .unwrap_or_default();
            destination = trash_dir.join(format!("{stem} {index}{extension}"));
            index += 1;
        }
        std::fs::rename(path, &destination).map_err(|error| error.to_string())?;
        Ok(destination)
    }
}

/// Scan with one fixed index answer and the real walk over `roots` (the walk
/// asks itself when a root is named).
fn scan_with(
    anchor: &Path,
    roots: &[PathBuf],
    index: &dyn Fn(&str) -> Result<Vec<PathBuf>, String>,
) -> Scan {
    let deps = Deps {
        index,
        walk: &walk_with,
        trash: &refusing_trash,
    };
    let options = Options {
        anchor: anchor.to_path_buf(),
        walk: true,
        roots: roots.to_vec(),
        include_empty: false,
    };
    duplicates::scan(&options, &deps).expect("scanned")
}

#[test]
fn a_byte_identical_copy_is_found_and_nothing_moves() {
    let tree = Fixture::new("identical");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let index = index_of(vec![anchor.clone(), copy.clone()]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(scan.count(CopyState::Identical), 1, "{:?}", scan.copies);
    assert_eq!(scan.reclaimable_bytes(), 14);
    assert_eq!(scan.failures(), 0);
    assert_eq!(scan.anchor.sha256.len(), 64);
    assert!(anchor.exists() && copy.exists(), "a report moves nothing");
    assert_eq!(scan.sources.index_hits, 2);
    assert_eq!(scan.sources.candidates, 1, "the anchor is not a candidate");
    assert_eq!(scan.copies[0].path, copy);
    assert_eq!(scan.copies[0].state, CopyState::Identical);
    assert_eq!(scan.copies[0].action, Action::Kept);
}

#[test]
fn a_size_match_with_other_bytes_is_not_a_copy() {
    let tree = Fixture::new("size-only");
    let anchor = tree.file("anchor.pdf", b"aaaaaaaaaa");
    let near = tree.file("near.pdf", b"bbbbbbbbbb");
    let index = index_of(vec![anchor.clone(), near]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(scan.count(CopyState::Identical), 0, "{:?}", scan.copies);
    assert!(scan.copies.is_empty(), "a size match is never reported");
    assert_eq!(scan.size_only_matches, 1);
    assert_eq!(scan.reclaimable_bytes(), 0);
}

#[test]
fn a_hard_link_is_the_same_file_not_a_copy() {
    let tree = Fixture::new("hardlink");
    let anchor = tree.file("anchor.pdf", b"shared bytes");
    let link = tree.path("link.pdf");
    std::fs::hard_link(&anchor, &link).expect("hard link");
    let index = index_of(vec![anchor.clone(), link.clone()]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(scan.count(CopyState::Linked), 1, "{:?}", scan.copies);
    assert_eq!(scan.count(CopyState::Identical), 0);
    assert!(scan.movable().next().is_none(), "a link is never moved");
    assert!(scan.copies[0].reason.is_some());
}

#[test]
fn a_protected_copy_is_reported_and_never_moved() {
    let tree = Fixture::new("protected");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let protected = tree.file("Caches/copy.pdf", b"the same bytes");
    // The index answers it even though the walk prunes `Caches`.
    let index = index_of(vec![protected.clone()]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(scan.count(CopyState::Protected), 1, "{:?}", scan.copies);
    assert_eq!(
        scan.reclaimable_bytes(),
        0,
        "a protected copy is not reclaimable"
    );
    assert!(scan.movable().next().is_none());
    assert_eq!(scan.sources.skipped_roots, 1, "the walk pruned Caches");
    assert!(protected.exists());
}

#[test]
fn a_candidate_that_cannot_be_read_is_a_failure_and_the_run_continues() {
    use std::os::unix::fs::PermissionsExt;

    let tree = Fixture::new("unreadable");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let closed = tree.file("closed.pdf", b"the same bytes");
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let index = index_of(vec![copy.clone(), closed.clone()]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o644)).expect("chmod back");

    assert_eq!(scan.count(CopyState::Identical), 1, "{:?}", scan.copies);
    assert_eq!(scan.count(CopyState::Unreadable), 1, "{:?}", scan.copies);
    assert_eq!(scan.failures(), 1, "an unreadable candidate is a failure");
}

#[test]
fn a_symbolic_link_is_never_followed() {
    let tree = Fixture::new("symlink");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let link = tree.path("link.pdf");
    std::os::unix::fs::symlink(&copy, &link).expect("symlink");
    let index = index_of(vec![link]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(scan.count(CopyState::Skipped), 1, "{:?}", scan.copies);
    assert_eq!(scan.failures(), 0, "a link is not a failure");
}

#[test]
fn the_anchor_is_never_reported_as_its_own_copy() {
    let tree = Fixture::new("self");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    // The index names the anchor itself; the walk will too.
    let index = index_of(vec![anchor.clone()]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert!(
        scan.copies.is_empty(),
        "the anchor is not a copy of itself: {:?}",
        scan.copies
    );
    assert_eq!(scan.sources.candidates, 0);
}

#[test]
fn copies_are_reported_in_path_order() {
    let tree = Fixture::new("order");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    for name in ["c.pdf", "a.pdf", "b.pdf"] {
        tree.file(name, b"the same bytes");
    }
    let index = index_of(Vec::new());

    let first = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    let second = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(first.copies, second.copies);
    let paths: Vec<String> = first
        .copies
        .iter()
        .map(|copy| copy.path.display().to_string())
        .collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted);
    assert_eq!(paths.len(), 3);
}

#[test]
fn the_default_run_asks_the_index_only_and_does_not_walk() {
    let tree = Fixture::new("default-index");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    // The index knows nothing, and the walk is off by default: the copy the walk
    // would have found is not found, and the report has to say so rather than
    // imply the machine is clean.
    let index = index_of(Vec::new());
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &refusing_trash,
    };
    let options = Options::new(anchor.clone());
    let scan = duplicates::scan(&options, &deps).expect("scanned");
    assert!(scan.sources.index, "the index always runs");
    assert!(!scan.sources.walk, "the walk is opt-in");
    assert_eq!(scan.sources.walk_hits, 0);
    assert_eq!(
        scan.sources.index_hits, 0,
        "the stand-in index knows nothing"
    );
    assert!(
        scan.copies.is_empty(),
        "a copy only the walk would see is not found: {:?}",
        scan.copies
    );
    assert_eq!(scan.sources.candidates, 0, "a default run has no candidate");
    assert!(copy.exists());
}

#[test]
fn a_named_root_turns_the_walk_on_without_the_flag() {
    let tree = Fixture::new("root-implies-walk");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let index = index_of(Vec::new());
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &refusing_trash,
    };
    let options = Options {
        roots: vec![tree.dir.clone()],
        ..Options::new(anchor)
    };
    let scan = duplicates::scan(&options, &deps).expect("scanned");
    assert!(scan.sources.walk, "a named root is a request to walk");
    assert_eq!(scan.sources.roots, vec![tree.dir.clone()]);
    assert_eq!(scan.count(CopyState::Identical), 1, "{:?}", scan.copies);
    assert_eq!(scan.copies[0].path, copy);
}

#[test]
fn the_flag_walks_the_named_roots_and_nothing_else() {
    let tree = Fixture::new("walk-flag");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let inside = tree.file("sub/copy.pdf", b"the same bytes");
    let outside = tree.file("elsewhere/other.pdf", b"the same bytes");
    let scope = tree.path("sub");
    let index = index_of(Vec::new());
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &refusing_trash,
    };
    let options = Options {
        walk: true,
        roots: vec![scope],
        ..Options::new(anchor)
    };
    let scan = duplicates::scan(&options, &deps).expect("scanned");
    assert!(scan.sources.walk);
    assert_eq!(scan.count(CopyState::Identical), 1, "{:?}", scan.copies);
    assert_eq!(
        scan.copies[0].path, inside,
        "only the named root was walked"
    );
    assert!(outside.exists(), "a copy outside the root is untouched");
    assert!(
        !scan.copies.iter().any(|copy| copy.path == outside),
        "the walk stays inside its roots: {:?}",
        scan.copies
    );
}

#[test]
fn an_empty_anchor_needs_the_flag_and_then_finds_empty_copies() {
    let tree = Fixture::new("empty");
    let anchor = tree.file("anchor.txt", b"");
    let copy = tree.file("copy.txt", b"");
    let index = index_of(vec![copy.clone()]);
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &refusing_trash,
    };

    let refused = Options::new(anchor.clone());
    let error = duplicates::scan(&refused, &deps).expect_err("an empty anchor is out of scope");
    assert!(error.message.contains("--include-empty"), "{error}");

    let allowed = Options {
        include_empty: true,
        roots: vec![tree.dir.clone()],
        ..Options::new(anchor)
    };
    let scan = duplicates::scan(&allowed, &deps).expect("scanned with the flag");
    assert_eq!(scan.count(CopyState::Identical), 1, "{:?}", scan.copies);
    assert_eq!(
        scan.reclaimable_bytes(),
        0,
        "an empty copy reclaims nothing"
    );
}

#[test]
fn execute_moves_a_copy_to_the_trash_and_undo_brings_it_back() {
    let tree = Fixture::new("execute");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let trash_dir = tree.path("Trash");
    let trash = trash_in(&trash_dir);
    let index = index_of(vec![copy.clone()]);
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &trash,
    };
    let options = Options {
        roots: vec![tree.dir.clone()],
        ..Options::new(anchor.clone())
    };
    let mut scan = duplicates::scan(&options, &deps).expect("scanned");
    let history = OperationHistory::open_in_memory().expect("journal");

    let moved = duplicates::trash_copies(&mut scan, &deps, &history);
    assert_eq!(moved.trashed, 1, "{:?}", scan.copies);
    assert_eq!(moved.failed, 0);
    let trashed = trash_dir.join("copy.pdf");
    assert!(!copy.exists(), "the copy left its old path");
    assert!(trashed.exists(), "the copy is in the Trash");
    assert!(anchor.exists(), "the anchor never moves");
    assert_eq!(scan.copies[0].action, Action::Trashed);
    assert_eq!(
        scan.copies[0].trash_path.as_deref(),
        Some(trashed.as_path())
    );

    // `undo` is the existing undo: the file comes back from the Trash.
    let undo = kaseifu::operations::undo::undo_last_move(&history).expect("undone");
    assert_eq!(undo.restored_to, copy);
    assert!(copy.exists(), "the copy is back where it was");
    assert!(!trashed.exists(), "nothing is left in the Trash");
}

#[test]
fn a_copy_rewritten_after_hashing_is_not_moved() {
    let tree = Fixture::new("toctou");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let trash_dir = tree.path("Trash");
    let trash = trash_in(&trash_dir);
    let index = index_of(vec![copy.clone()]);
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &trash,
    };
    let options = Options {
        roots: vec![tree.dir.clone()],
        ..Options::new(anchor)
    };
    let mut scan = duplicates::scan(&options, &deps).expect("scanned");
    // The window the issue names: the file changes between hashing and moving.
    std::fs::write(&copy, b"rewritten now!").expect("rewrite");
    let history = OperationHistory::open_in_memory().expect("journal");

    let moved = duplicates::trash_copies(&mut scan, &deps, &history);
    assert_eq!(moved.trashed, 0);
    assert_eq!(moved.failed, 1);
    assert!(copy.exists(), "a rewritten file is never deleted");
    assert_eq!(scan.copies[0].action, Action::Failed);
    let error = scan.copies[0].error.clone().expect("a reason");
    assert!(error.contains("after it was hashed"), "{error}");
    assert!(history.last_undoable_entry().expect("journal").is_none());
}

#[test]
fn undo_refuses_when_the_original_path_is_taken_again() {
    let tree = Fixture::new("collision");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let trash_dir = tree.path("Trash");
    let trash = trash_in(&trash_dir);
    let index = index_of(vec![copy.clone()]);
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &trash,
    };
    let options = Options {
        roots: vec![tree.dir.clone()],
        ..Options::new(anchor)
    };
    let mut scan = duplicates::scan(&options, &deps).expect("scanned");
    let history = OperationHistory::open_in_memory().expect("journal");
    assert_eq!(
        duplicates::trash_copies(&mut scan, &deps, &history).trashed,
        1
    );

    std::fs::write(&copy, b"someone else").expect("a new file at the old path");
    let error = kaseifu::operations::undo::undo_last_move(&history).expect_err("refused");
    assert!(
        matches!(error, kaseifu::operations::undo::UndoError::Collision(_)),
        "{error:?}"
    );
    assert!(copy.exists(), "the new file is untouched");
}

#[test]
fn a_run_with_a_refusing_trash_reports_every_reason() {
    let tree = Fixture::new("refused");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    let index = index_of(vec![copy.clone()]);
    let deps = Deps {
        index: &index,
        walk: &walk_with,
        trash: &refusing_trash,
    };
    let options = Options {
        roots: vec![tree.dir.clone()],
        ..Options::new(anchor)
    };
    let mut scan = duplicates::scan(&options, &deps).expect("scanned");
    let history = OperationHistory::open_in_memory().expect("journal");

    let moved = duplicates::trash_copies(&mut scan, &deps, &history);
    assert_eq!(moved.trashed, 0);
    assert_eq!(moved.failed, 1);
    assert_eq!(scan.failures(), 1);
    assert!(copy.exists());
    assert!(
        scan.copies[0]
            .error
            .as_deref()
            .is_some_and(|error| error.contains("refused"))
    );
}

#[test]
fn two_sources_that_name_the_same_file_report_it_once() {
    let tree = Fixture::new("merged");
    let anchor = tree.file("anchor.pdf", b"the same bytes");
    let copy = tree.file("copy.pdf", b"the same bytes");
    // The index and the walk both answer the copy (the walk does so by itself).
    let index = index_of(vec![copy.clone()]);

    let scan = scan_with(&anchor, std::slice::from_ref(&tree.dir), &index);
    assert_eq!(scan.count(CopyState::Identical), 1, "{:?}", scan.copies);
    assert_eq!(scan.sources.index_hits, 1);
    assert_eq!(
        scan.sources.walk_hits, 2,
        "the walk answers the copy and the anchor itself"
    );
    assert_eq!(scan.sources.candidates, 1, "merged by path");
}

// ---------------------------------------------------------------------------
// The command line itself: usage errors exit 2 before the anchor is read.
// ---------------------------------------------------------------------------

fn run_kaseifu(args: &[&str]) -> std::process::Output {
    use std::process::Command;

    Command::new(env!("CARGO_BIN_EXE_kaseifu"))
        .args(args)
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .output()
        .expect("kaseifu runs")
}

#[test]
fn a_usage_error_exits_two_before_anything_is_read() {
    let tree = Fixture::new("usage");
    let empty = tree.file("empty.txt", b"");
    let missing = tree.path("nope.pdf");
    for (path, expected) in [
        (missing.as_path(), "cannot read"),
        (tree.dir.as_path(), "not a regular file"),
        (empty.as_path(), "--include-empty"),
    ] {
        let output = run_kaseifu(&["duplicates", &path.display().to_string()]);
        assert_eq!(output.status.code(), Some(2), "{path:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{path:?}: {stderr}");
        assert!(
            String::from_utf8_lossy(&output.stdout).is_empty(),
            "a usage error prints no report"
        );
    }
}

#[test]
fn help_lists_the_command_and_its_flags() {
    let output = run_kaseifu(&["duplicates", "--help"]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    for flag in ["--execute", "--walk", "--root", "--include-empty", "--yes"] {
        assert!(text.contains(flag), "missing {flag}: {text}");
    }
    assert!(
        !text.contains("--index-only"),
        "the flag this release drops is not offered: {text}"
    );
    assert!(text.is_ascii(), "the help stays ASCII: {text}");
}

/// The one test that uses the real Trash.
///
/// `#[ignore]` so CI never touches a user's Trash: run it by hand with
/// `cargo test --test v146_duplicates_test -- --ignored`. It moves a temporary
/// file to the Trash through the Swift bridge, checks the path the Trash
/// answered, and removes that file again (it is this test's own file).
#[test]
#[ignore = "moves a file to the real Trash; run by hand"]
fn the_bridge_moves_a_real_file_to_the_real_trash() {
    let tree = Fixture::new("real-trash");
    let file = tree.file("kaseifu-v146-trash.txt", b"trash me");
    assert!(
        duplicates::trash::bridge_available(),
        "this build has no Swift bridge; the real Trash test cannot run"
    );

    let trashed = duplicates::trash::move_to_trash(&file).expect("moved to the Trash");
    assert!(!file.exists(), "the file left its original path");
    assert!(
        trashed.exists(),
        "the Trash path exists: {}",
        trashed.display()
    );
    assert!(
        trashed.components().any(|part| part
            .as_os_str()
            .to_string_lossy()
            .to_lowercase()
            .contains("trash")),
        "the path is inside a Trash: {}",
        trashed.display()
    );
    std::fs::remove_file(&trashed).expect("clean up the trashed temporary file");
}

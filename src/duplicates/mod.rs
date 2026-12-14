//! `kaseifu duplicates`: find a file's copies and move the extras to the Trash
//! (issue #69).
//!
//! The shape the issue fixed:
//!
//! - one anchor is named on the command line and is never moved;
//! - candidates come from the Spotlight index alone by default, and from a walk
//!   as well when `--walk` (or a named `--root`) asks for it, merged by path;
//! - only a file whose size and SHA-256 match is a copy, and a hard link (the
//!   same `dev` + `ino`) is not a copy at all;
//! - the report is the default, and `--execute` is the only path that moves
//!   anything: a confirmed copy goes to the Trash, journaled so `undo` brings
//!   it back.
//!
//! The scan and the move are separate steps on purpose: the whole list is known
//! before the first file moves, a person can be asked between them, and the
//! report after a move is the same report with what happened added to it.

pub mod identity;
pub mod scan;
pub mod trash;

use crate::storage::history::OperationHistory;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use identity::{Change, FileIdentity, FileState};
pub use scan::{ProtectionEnv, WalkOutcome};

/// The most candidates one size query may answer with.
///
/// A size shared by tens of thousands of files is rare, but `mdfind` would print
/// them all; the cap keeps the run bounded and the report says when it applied.
pub const MAX_INDEX_CANDIDATES: usize = 5000;

/// What the caller asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The one file that is always kept.
    pub anchor: PathBuf,
    /// Also walk the disk (`--walk`). The Spotlight index always runs; this is
    /// the second source, and it is off by default because a walk of a home
    /// directory takes minutes (measured 218 s) where the index takes seconds.
    pub walk: bool,
    /// Walk roots; empty means the home directory ([`scan::default_walk_roots`]).
    /// Naming a root asks for the walk, so `roots` alone turns it on.
    pub roots: Vec<PathBuf>,
    /// Allow a zero-byte anchor (every empty file is byte-identical).
    pub include_empty: bool,
}

impl Options {
    /// A report of one file's copies from the Spotlight index alone: the fast
    /// default, which cannot see a file the index has not taken in yet.
    pub fn new(anchor: PathBuf) -> Self {
        Self {
            anchor,
            walk: false,
            roots: Vec::new(),
            include_empty: false,
        }
    }
}

/// The three steps a run can be given from outside.
///
/// The index, the walk and the Trash are boundaries rather than calls for the
/// reason `spotlight::search_in_with` exists: a test asserts what a run decides
/// without reading the developer's Spotlight index and without touching a real
/// Trash.
pub struct Deps<'a> {
    /// Spotlight candidates for one query (the size query is built for it).
    pub index: &'a dyn Fn(&str) -> Result<Vec<PathBuf>, String>,
    /// The walk over the given roots for files of the given size.
    pub walk: &'a dyn Fn(&[PathBuf], u64) -> WalkOutcome,
    /// Move one file to the Trash and answer where it went.
    pub trash: trash::TrashFn<'a>,
}

/// The command line cannot run as given (exit code 2).
///
/// Every case is decided before a file is read or a directory is walked, so the
/// run leaves nothing behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError {
    /// What is wrong and what to do instead (ASCII, may hold newlines).
    pub message: String,
}

impl UsageError {
    /// A usage error with one message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for UsageError {}

/// What one copy is, as the report words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyState {
    /// Byte-identical to the anchor (size and SHA-256).
    Identical,
    /// A file of the anchor's size inside a tree kaseifu never takes a file
    /// out of. It is neither read nor moved: the report names the tree, not a
    /// confirmed copy, because hashing it would spend a read on a file no run
    /// may touch.
    Protected,
    /// The same file as the anchor under another name (same `dev` + `ino`).
    Linked,
    /// A size match that could not be read or hashed.
    Unreadable,
    /// A path that is not compared at all (a symbolic link).
    Skipped,
}

impl CopyState {
    /// The word the report prints.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Identical => "identical",
            Self::Protected => "protected",
            Self::Linked => "linked",
            Self::Unreadable => "unreadable",
            Self::Skipped => "skipped",
        }
    }
}

/// What `--execute` did with one copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Left where it is (the default, and every state but `identical`).
    Kept,
    /// Moved to the Trash, journaled for `undo`.
    Trashed,
    /// The move was attempted and did not happen.
    Failed,
}

impl Action {
    /// The word the report prints.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kept => "kept",
            Self::Trashed => "trashed",
            Self::Failed => "failed",
        }
    }
}

/// One candidate as the report states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// Where the candidate is.
    pub path: PathBuf,
    /// Which of the five states it is in.
    pub state: CopyState,
    /// Its size, re-read from the filesystem (`None` when it could not be).
    pub size: Option<u64>,
    /// Why it is in that state, when the state needs a reason.
    pub reason: Option<String>,
    /// What `--execute` did with it.
    pub action: Action,
    /// Where the Trash put it, when it moved.
    pub trash_path: Option<PathBuf>,
    /// Why the move did not happen (or did not get journaled).
    pub error: Option<String>,
    /// The snapshot the move is checked against, for an `identical` copy.
    pub snapshot: Option<FileState>,
}

impl Copy {
    /// A copy that is only reported.
    fn new(path: PathBuf, state: CopyState, size: Option<u64>) -> Self {
        Self {
            path,
            state,
            size,
            reason: None,
            action: Action::Kept,
            trash_path: None,
            error: None,
            snapshot: None,
        }
    }

    /// A copy with the reason its state needs.
    fn with_reason(path: PathBuf, state: CopyState, size: Option<u64>, reason: &str) -> Self {
        Self {
            reason: Some(reason.to_string()),
            ..Self::new(path, state, size)
        }
    }

    /// True when this one entry is a failure (exit code 1).
    pub fn is_failure(&self) -> bool {
        self.state == CopyState::Unreadable || self.action == Action::Failed || self.error.is_some()
    }
}

/// The anchor as it was read: the three values the report states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// The absolute path that was compared against.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256 of its bytes.
    pub sha256: String,
}

/// Which sources ran, and what each contributed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    /// The Spotlight index ran.
    pub index: bool,
    /// The walk ran.
    pub walk: bool,
    /// Paths the index answered with (before de-duplication).
    pub index_hits: usize,
    /// Paths the walk answered with (before de-duplication).
    pub walk_hits: usize,
    /// Distinct paths after de-duplication.
    pub candidates: usize,
    /// Why the index could not be asked (the run continues with what else ran).
    pub index_error: Option<String>,
    /// The index answered with at least [`MAX_INDEX_CANDIDATES`] paths.
    pub index_truncated: bool,
    /// The roots the walk covered.
    pub roots: Vec<PathBuf>,
    /// Trees the walk refused to enter.
    pub skipped_roots: usize,
    /// Symbolic links the walk passed without following.
    pub walk_symlinks: usize,
    /// Directory entries the walk could not read.
    pub walk_errors: usize,
}

/// One complete scan: the anchor, the sources and every copy found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// The anchor, never moved.
    pub anchor: Anchor,
    /// Which sources ran and what they answered.
    pub sources: Sources,
    /// One entry per copy, ordered by path.
    pub copies: Vec<Copy>,
    /// Candidates whose size matched but whose bytes did not (not copies).
    pub size_only_matches: usize,
}

impl Scan {
    /// The bytes the `identical` copies occupy together.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.copies
            .iter()
            .filter(|copy| copy.state == CopyState::Identical)
            .filter_map(|copy| copy.size)
            .sum()
    }

    /// How many copies are in one state.
    pub fn count(&self, state: CopyState) -> usize {
        self.copies
            .iter()
            .filter(|copy| copy.state == state)
            .count()
    }

    /// How many entries failed (unreadable, or a move that did not happen).
    pub fn failures(&self) -> usize {
        let index_failed = usize::from(self.sources.index_error.is_some());
        self.copies.iter().filter(|copy| copy.is_failure()).count() + index_failed
    }

    /// The copies `--execute` may move: the confirmed ones, anchor excluded.
    pub fn movable(&self) -> impl Iterator<Item = &Copy> {
        self.copies
            .iter()
            .filter(|copy| copy.state == CopyState::Identical)
    }
}

/// Read the anchor and everything about it that the report states.
///
/// A folder, a symbolic link, a missing path and a zero-byte anchor without
/// `--include-empty` are usage errors: the command line cannot answer the
/// question, and nothing is read beyond the anchor itself.
pub fn read_anchor(path: &Path, include_empty: bool) -> Result<(Anchor, FileState), UsageError> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| UsageError::new(format!("cannot read {}: {error}", path.display())))?;
    if metadata.file_type().is_symlink() {
        return Err(UsageError::new(format!(
            "{} is a symbolic link, and kaseifu does not follow one; name the file it points to",
            path.display()
        )));
    }
    if !metadata.is_file() {
        return Err(UsageError::new(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    if metadata.len() == 0 && !include_empty {
        return Err(UsageError::new(format!(
            "{} is empty (0 bytes), so every empty file would look like a copy of it\n\
             pass --include-empty to search for empty copies anyway",
            path.display()
        )));
    }
    let state = identity::snapshot(path)
        .map_err(|error| UsageError::new(format!("cannot read {}: {error}", path.display())))?;
    let anchor = Anchor {
        path: crate::storage::history::journaled_path(path),
        size: state.size,
        sha256: state.sha256.clone(),
    };
    Ok((anchor, state))
}

/// Run the whole scan: anchor, sources, candidates, copies. Nothing is moved.
pub fn scan(options: &Options, deps: &Deps<'_>) -> Result<Scan, UsageError> {
    let (anchor, state) = read_anchor(&options.anchor, options.include_empty)?;
    let anchor_key = canonical_key(&anchor.path);
    let (paths, sources) = collect(options, &anchor, &anchor_key, deps);
    let anchor_identity = identity::identity(&anchor.path).ok();
    let env = ProtectionEnv::from_process();
    let (copies, size_only_matches) = classify(&paths, &anchor, state, anchor_identity, &env);
    Ok(Scan {
        anchor,
        sources,
        copies,
        size_only_matches,
    })
}

/// The spelling two paths share when they name the same place.
///
/// The Spotlight index answers resolved paths (`/private/tmp/x`) while a walk
/// answers what it was given (`/tmp/x`), so merging by the path as written would
/// list one file twice and would let the anchor come back as its own copy.
///
/// Only the **parent folder** is resolved: resolving the last component would
/// follow a symbolic link and merge a link with the file it points at, and a
/// link has to stay an entry of its own (it is reported as skipped, never
/// followed). The resolved spelling is used **only as a key**: the reported and
/// moved path stays the one the source gave, because resolving a parent folder's
/// symbolic link would change which file `undo` restores. A path that cannot be
/// resolved keeps its own spelling.
fn canonical_key(path: &Path) -> PathBuf {
    let Some(name) = path.file_name() else {
        return path.to_path_buf();
    };
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => std::fs::canonicalize(parent)
            .unwrap_or_else(|_| parent.to_path_buf())
            .join(name),
        _ => path.to_path_buf(),
    }
}

/// Ask each enabled source and merge the answers by path.
fn collect(
    options: &Options,
    anchor: &Anchor,
    anchor_key: &Path,
    deps: &Deps<'_>,
) -> (Vec<PathBuf>, Sources) {
    let mut sources = Sources {
        // The index always runs; the walk is the opt-in second source, and a
        // named root is itself a request for it.
        index: true,
        walk: options.walk || !options.roots.is_empty(),
        ..Sources::default()
    };
    let mut merged: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    if sources.index {
        match (deps.index)(&crate::platform::macos::spotlight::size_query(anchor.size)) {
            Ok(hits) => {
                sources.index_hits = hits.len();
                sources.index_truncated = hits.len() >= MAX_INDEX_CANDIDATES;
                for hit in hits {
                    merge_candidate(&mut merged, hit);
                }
            }
            Err(reason) => sources.index_error = Some(reason),
        }
    }
    if sources.walk {
        sources.roots = walk_roots(options);
        let outcome = (deps.walk)(&sources.roots, anchor.size);
        sources.walk_hits = outcome.paths.len();
        sources.skipped_roots = outcome.skipped_roots;
        sources.walk_symlinks = outcome.symlinks;
        sources.walk_errors = outcome.errors;
        for path in outcome.paths {
            merge_candidate(&mut merged, path);
        }
    }
    // The anchor is not a candidate of itself, whatever spelling it reached us
    // in (the index and the walk disagree about `/tmp` and `/private/tmp`).
    merged.remove(anchor_key);
    sources.candidates = merged.len();
    (merged.into_values().collect(), sources)
}

/// Add one path under its canonical key, keeping one deterministic spelling.
fn merge_candidate(merged: &mut BTreeMap<PathBuf, PathBuf>, path: PathBuf) {
    let key = canonical_key(&path);
    match merged.get_mut(&key) {
        Some(existing) => {
            if path < *existing {
                *existing = path;
            }
        }
        None => {
            merged.insert(key, path);
        }
    }
}

/// The roots the walk covers: `--root` when given, otherwise the home.
fn walk_roots(options: &Options) -> Vec<PathBuf> {
    if options.roots.is_empty() {
        scan::default_walk_roots()
    } else {
        options.roots.clone()
    }
}

/// Decide each candidate, in path order.
///
/// Returns the entries the report lists and how many size matches were not
/// copies (a size match is never reported: the bytes decide).
fn classify(
    paths: &[PathBuf],
    anchor: &Anchor,
    anchor_state: FileState,
    anchor_identity: Option<FileIdentity>,
    env: &ProtectionEnv,
) -> (Vec<Copy>, usize) {
    let mut copies: Vec<Copy> = Vec::new();
    let mut size_only_matches = 0usize;
    for path in paths {
        match decide(path, anchor, &anchor_state, anchor_identity, env) {
            Decision::Copy(copy) => copies.push(copy),
            Decision::SizeOnly => size_only_matches += 1,
            Decision::Ignore => {}
        }
    }
    (copies, size_only_matches)
}

/// What one candidate turned out to be.
enum Decision {
    /// The report lists it.
    Copy(Copy),
    /// The size matched and the bytes did not: not a copy, not reported.
    SizeOnly,
    /// Not a regular file of this size: never reported.
    Ignore,
}

/// Decide one candidate without touching it.
fn decide(
    path: &Path,
    anchor: &Anchor,
    anchor_state: &FileState,
    anchor_identity: Option<FileIdentity>,
    env: &ProtectionEnv,
) -> Decision {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => {
            return Decision::Copy(Copy::with_reason(
                path.to_path_buf(),
                CopyState::Unreadable,
                None,
                &error.to_string(),
            ));
        }
    };
    if metadata.file_type().is_symlink() {
        return Decision::Copy(Copy::with_reason(
            path.to_path_buf(),
            CopyState::Skipped,
            None,
            "a symbolic link is not followed",
        ));
    }
    if !metadata.is_file() || metadata.len() != anchor.size {
        return Decision::Ignore;
    }
    if anchor_identity.is_some_and(|identity| identity == FileIdentity::of(&metadata)) {
        return Decision::Copy(Copy::with_reason(
            path.to_path_buf(),
            CopyState::Linked,
            Some(anchor.size),
            "the same file as the anchor (same device and inode)",
        ));
    }
    if let Some(reason) = scan::protection_reason(path, env) {
        return Decision::Copy(Copy::with_reason(
            path.to_path_buf(),
            CopyState::Protected,
            Some(anchor.size),
            reason,
        ));
    }
    match identity::snapshot(path) {
        Ok(state) if state.sha256 == anchor_state.sha256 => {
            let mut copy = Copy::new(path.to_path_buf(), CopyState::Identical, Some(state.size));
            copy.snapshot = Some(state);
            Decision::Copy(copy)
        }
        Ok(_) => Decision::SizeOnly,
        Err(error) => Decision::Copy(Copy::with_reason(
            path.to_path_buf(),
            CopyState::Unreadable,
            Some(anchor.size),
            &error.to_string(),
        )),
    }
}

/// What one `--execute` run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Moved {
    /// Copies that are now in the Trash.
    pub trashed: usize,
    /// Copies whose move did not happen.
    pub failed: usize,
}

/// Move every `identical` copy to the Trash, newest decision first, one file at
/// a time.
///
/// The journal row is written **before** the move; the Trash path is stored
/// once the call returns, because the Trash is what de-collides a name. A file
/// whose size, modification time or digest changed since it was hashed is
/// skipped with that reason, and the other copies still move.
pub fn trash_copies(scan: &mut Scan, deps: &Deps<'_>, history: &OperationHistory) -> Moved {
    let mut moved = Moved::default();
    for copy in scan.copies.iter_mut() {
        if copy.state != CopyState::Identical {
            continue;
        }
        if move_one(copy, deps, history) {
            moved.trashed += 1;
        } else {
            moved.failed += 1;
        }
    }
    moved
}

/// One copy: journal, re-check, move, record. True when it is in the Trash.
fn move_one(copy: &mut Copy, deps: &Deps<'_>, history: &OperationHistory) -> bool {
    let id = match history.record_trash_pending(&copy.path) {
        Ok(id) => id,
        Err(error) => {
            copy.action = Action::Failed;
            copy.error = Some(format!("the journal could not record the move: {error}"));
            return false;
        }
    };
    if let Some(snapshot) = &copy.snapshot
        && let Err(change) = identity::recheck(&copy.path, snapshot)
    {
        let reason = format!("it was not moved: {}", change.reason());
        let _ = history.mark_failure(&id, &reason);
        copy.action = Action::Failed;
        copy.error = Some(reason);
        return false;
    }
    match (deps.trash)(&copy.path) {
        Ok(destination) => record_moved(copy, history, &id, destination),
        Err(reason) => {
            let _ = history.mark_failure(&id, &reason);
            copy.action = Action::Failed;
            copy.error = Some(reason);
            false
        }
    }
}

/// Store the Trash path and mark the row successful; a journal failure is
/// reported but does not claim the file came back.
fn record_moved(
    copy: &mut Copy,
    history: &OperationHistory,
    id: &str,
    destination: PathBuf,
) -> bool {
    copy.action = Action::Trashed;
    match journal_destination(history, id, &destination) {
        Ok(()) => {
            copy.trash_path = Some(destination);
            true
        }
        Err(reason) => {
            copy.trash_path = Some(destination);
            copy.error = Some(reason);
            false
        }
    }
}

/// The two writes that make a trash row undoable.
fn journal_destination(
    history: &OperationHistory,
    id: &str,
    destination: &Path,
) -> Result<(), String> {
    history
        .set_trash_destination(id, destination)
        .map_err(|error| {
            format!("the move happened but the journal could not record the Trash path: {error}")
        })?;
    history
        .mark_success(id)
        .map_err(|error| format!("the move happened but the journal could not record it: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kaseifu-duplicates-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn deps<'a>(
        index: &'a dyn Fn(&str) -> Result<Vec<PathBuf>, String>,
        walk: &'a dyn Fn(&[PathBuf], u64) -> WalkOutcome,
        trash: trash::TrashFn<'a>,
    ) -> Deps<'a> {
        Deps { index, walk, trash }
    }

    fn refused_trash(path: &Path) -> Result<PathBuf, String> {
        Err(format!(
            "a test never moves {} to a real Trash",
            path.display()
        ))
    }

    #[test]
    fn a_size_query_is_the_anchor_size_with_no_scope() {
        assert_eq!(
            crate::platform::macos::spotlight::size_query(1234567),
            "kMDItemFSSize == 1234567"
        );
    }

    #[test]
    fn a_folder_and_a_symlink_are_usage_errors() {
        let dir = work_dir("anchor-kind");
        let folder = read_anchor(&dir, false).expect_err("a folder is refused");
        assert!(folder.message.contains("not a regular file"), "{folder}");

        let target = dir.join("target.bin");
        std::fs::write(&target, b"bytes").expect("target");
        let link = dir.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let error = read_anchor(&link, false).expect_err("a symlink is refused");
        assert!(error.message.contains("symbolic link"), "{error}");
    }

    #[test]
    fn an_empty_anchor_needs_the_flag() {
        let dir = work_dir("anchor-empty");
        let empty = dir.join("empty.bin");
        std::fs::write(&empty, b"").expect("empty");
        let error = read_anchor(&empty, false).expect_err("refused by default");
        assert!(error.message.contains("--include-empty"), "{error}");
        let (anchor, state) = read_anchor(&empty, true).expect("allowed with the flag");
        assert_eq!(anchor.size, 0);
        assert_eq!(state.size, 0);
    }

    #[test]
    fn a_missing_anchor_is_a_usage_error() {
        let dir = work_dir("anchor-missing");
        let error = read_anchor(&dir.join("nope.bin"), false).expect_err("refused");
        assert!(error.message.contains("cannot read"), "{error}");
    }

    #[test]
    fn a_candidate_whose_size_changed_is_never_reported() {
        let dir = work_dir("stale");
        let anchor = dir.join("anchor.bin");
        std::fs::write(&anchor, b"12345678").expect("anchor");
        let other = dir.join("other.bin");
        std::fs::write(&other, b"1234").expect("other");

        let index = |_query: &str| Ok(vec![anchor.clone(), other.clone()]);
        let walk = |_roots: &[PathBuf], _size: u64| WalkOutcome::default();
        let deps = deps(&index, &walk, &refused_trash);
        let outcome = scan(&Options::new(anchor.clone()), &deps).expect("scanned");
        assert!(outcome.copies.is_empty(), "{:?}", outcome.copies);
        assert_eq!(outcome.sources.index_hits, 2);
        assert_eq!(
            outcome.sources.candidates, 1,
            "the anchor is not a candidate of itself"
        );
    }

    #[test]
    fn a_default_run_asks_the_index_and_does_not_walk() {
        let dir = work_dir("default-index");
        let anchor = dir.join("anchor.bin");
        std::fs::write(&anchor, b"12345678").expect("anchor");
        let copy = dir.join("copy.bin");
        std::fs::write(&copy, b"12345678").expect("copy");
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let index = |query: &str| {
            asked.borrow_mut().push(query.to_string());
            Ok(vec![copy.clone()])
        };
        let walk = |_roots: &[PathBuf], _size: u64| WalkOutcome {
            paths: vec![PathBuf::from("/never")],
            ..WalkOutcome::default()
        };
        let deps = deps(&index, &walk, &refused_trash);
        let outcome = scan(&Options::new(anchor), &deps).expect("scanned");
        assert!(outcome.sources.index, "the index always runs");
        assert!(!outcome.sources.walk, "the walk is opt-in");
        assert_eq!(outcome.sources.walk_hits, 0);
        assert_eq!(outcome.sources.index_hits, 1);
        assert_eq!(
            outcome.count(CopyState::Identical),
            1,
            "the index answer is used"
        );
        assert_eq!(
            asked.borrow().as_slice(),
            [crate::platform::macos::spotlight::size_query(8)],
            "the index is asked for the anchor's size and nothing else"
        );
    }

    #[test]
    fn a_named_root_asks_for_the_walk_without_a_flag() {
        let dir = work_dir("root-implies-walk");
        let anchor = dir.join("anchor.bin");
        std::fs::write(&anchor, b"12345678").expect("anchor");
        let walked = std::cell::Cell::new(0);
        let index = |_query: &str| Ok(Vec::new());
        let walk = |roots: &[PathBuf], _size: u64| {
            walked.set(roots.len());
            WalkOutcome::default()
        };
        let deps = deps(&index, &walk, &refused_trash);
        let options = Options {
            roots: vec![dir.clone()],
            ..Options::new(anchor)
        };
        let outcome = scan(&options, &deps).expect("scanned");
        assert!(outcome.sources.walk, "a named root is a request to walk");
        assert_eq!(walked.get(), 1);
    }
}

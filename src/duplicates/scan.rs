//! Where the candidates come from, and which of them kaseifu may touch.
//!
//! Two sources, separated by the owner's decision of 2026-12-13 (the index is
//! the default, the walk is an option):
//!
//! - **the Spotlight index**, queried once for the anchor's exact size with no
//!   scope, so every indexed local volume answers. Measured on this machine: a
//!   file written in `$HOME` was still not returned by a size query after 60
//!   seconds, which is why the index alone can miss a copy.
//! - **a walk**, asked for by `--walk` or implied by a named `--root`, over the
//!   home directory by default. It is what finds a copy the index has not seen
//!   yet.
//!
//! The walk is bounded by the same protection rules the report uses: a
//! directory kaseifu would never move a file out of is never entered, and the
//! run says how many it passed. Symbolic links are never followed.

use crate::context::directory::{
    is_cache_or_temp, is_library_tree, is_protected_root_name, is_system_area, is_system_tree_name,
};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Why a path is out of reach for `duplicates` (reported as `protected`).
pub const REASON_LIBRARY: &str = "it is inside a macOS Library tree";
/// Why a path is out of reach for `duplicates` (reported as `protected`).
pub const REASON_SYSTEM_AREA: &str =
    "it is an area macOS keeps for itself (Trash, index, volume data)";
/// Why a path is out of reach for `duplicates` (reported as `protected`).
pub const REASON_CACHE: &str = "it is inside a cache or temporary area";
/// Why a path is out of reach for `duplicates` (reported as `protected`).
pub const REASON_SYSTEM_TREE: &str = "it is inside a macOS system tree";
/// Why a path is out of reach for `duplicates` (reported as `protected`).
pub const REASON_OTHER_USER: &str = "it belongs to another user's home folder";

/// Volume-root trees whose children are user data, so being below one of them
/// is not by itself a reason to protect a copy (`/Users/me/notes.txt`,
/// `/Volumes/Archive/notes.txt`).
const USER_DATA_ROOTS: [&str; 3] = ["users", "volumes", "home"];

/// Volume-root trees under which the system keeps every process's own scratch
/// area (`$TMPDIR` is `/var/folders/<xx>/<yy>/T`). They are not refused here:
/// macOS spells them as symbolic links into `/private`, which is refused, and
/// the named cache and temporary areas are refused by [`is_cache_or_temp`].
const SCRATCH_ROOTS: [&str; 2] = ["var", "tmp"];

/// The roots the walk covers when `--root` names none: the home directory.
///
/// Empty when the home cannot be resolved; the run then says the walk covered
/// nothing rather than silently walking the volume root.
pub fn default_walk_roots() -> Vec<PathBuf> {
    dirs::home_dir().into_iter().collect()
}

/// The process facts a protection answer depends on.
///
/// Passed in instead of read inside the predicate so the answer stays a pure
/// function of its inputs and a test can fix the home directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProtectionEnv {
    /// The current user's home directory, when it resolves.
    pub home: Option<PathBuf>,
}

impl ProtectionEnv {
    /// Read `$HOME`.
    pub fn from_process() -> Self {
        Self {
            home: dirs::home_dir(),
        }
    }
}

/// Why `path` must never be moved to the Trash, or `None` when it may.
///
/// The rules are the ones kaseifu already refuses as a move destination
/// ([`is_protected_root_name`], [`is_cache_or_temp`], the library and system
/// trees) plus the two that only matter when reading the whole machine: the
/// Trash and index areas macOS owns, and another user's home folder.
pub fn protection_reason(path: &Path, env: &ProtectionEnv) -> Option<&'static str> {
    let text = path.to_string_lossy();
    let components: Vec<&str> = text.split('/').filter(|part| !part.is_empty()).collect();
    if is_system_area(&components) {
        return Some(REASON_SYSTEM_AREA);
    }
    if is_library_tree(&components) {
        return Some(REASON_LIBRARY);
    }
    if is_cache_or_temp(&components) {
        return Some(REASON_CACHE);
    }
    if components.first().is_some_and(|root| is_system_root(root)) {
        return Some(REASON_SYSTEM_TREE);
    }
    if outside_the_home(&components, env) {
        return Some(REASON_OTHER_USER);
    }
    None
}

/// True for a volume-root tree macOS owns, except the trees that hold the
/// user's own data or the system's per-process scratch areas.
fn is_system_root(root: &str) -> bool {
    let lowered = root.to_lowercase();
    if USER_DATA_ROOTS.contains(&lowered.as_str()) || SCRATCH_ROOTS.contains(&lowered.as_str()) {
        return false;
    }
    is_system_tree_name(root) || is_protected_root_name(root)
}

/// True when `components` names a home folder other than the current user's.
fn outside_the_home(components: &[&str], env: &ProtectionEnv) -> bool {
    if !components
        .first()
        .is_some_and(|root| root.eq_ignore_ascii_case("users"))
        || components.len() < 3
    {
        return false;
    }
    let Some(home) = &env.home else {
        return false;
    };
    let home_text = home.to_string_lossy();
    let home_components: Vec<&str> = home_text
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if !home_components
        .first()
        .is_some_and(|root| root.eq_ignore_ascii_case("users"))
        || home_components.len() < 2
    {
        return false;
    }
    components[1] != home_components[1]
}

/// One walk over every named root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WalkOutcome {
    /// Regular files whose size is the anchor's size (paths only; nothing is
    /// read here).
    pub paths: Vec<PathBuf>,
    /// Directories the walk refused to enter because they are protected.
    pub skipped_roots: usize,
    /// Symbolic links the walk passed without following.
    pub symlinks: usize,
    /// Directory entries the walk could not read.
    pub errors: usize,
}

/// Walk `roots` and collect every regular file whose size is `size`.
pub fn walk_roots(roots: &[PathBuf], size: u64) -> WalkOutcome {
    walk_roots_in(roots, size, &ProtectionEnv::from_process())
}

/// [`walk_roots`] with the protection facts passed in (tests).
pub fn walk_roots_in(roots: &[PathBuf], size: u64, env: &ProtectionEnv) -> WalkOutcome {
    let mut outcome = WalkOutcome::default();
    for root in roots {
        walk_one(root, size, env, &mut outcome);
    }
    outcome.paths.sort();
    outcome
}

/// One root: a protected root is counted and never entered.
fn walk_one(root: &Path, size: u64, env: &ProtectionEnv, outcome: &mut WalkOutcome) {
    if protection_reason(root, env).is_some() {
        outcome.skipped_roots += 1;
        return;
    }
    let pruned = std::cell::Cell::new(0usize);
    let walker = WalkDir::new(root)
        .follow_links(false)
        .min_depth(1)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                return true;
            }
            if protection_reason(entry.path(), env).is_some() {
                pruned.set(pruned.get() + 1);
                return false;
            }
            true
        });
    for entry in walker {
        match entry {
            Ok(entry) => collect_entry(&entry, size, outcome),
            Err(_) => outcome.errors += 1,
        }
    }
    outcome.skipped_roots += pruned.get();
}

/// Keep a regular file of the anchor's size; count a symbolic link and pass on.
fn collect_entry(entry: &walkdir::DirEntry, size: u64, outcome: &mut WalkOutcome) {
    let file_type = entry.file_type();
    if file_type.is_symlink() {
        outcome.symlinks += 1;
        return;
    }
    if !file_type.is_file() {
        return;
    }
    match entry.metadata() {
        Ok(metadata) if metadata.len() == size => outcome.paths.push(entry.path().to_path_buf()),
        Ok(_) => {}
        Err(_) => outcome.errors += 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn protection_env(home: &str) -> ProtectionEnv {
        ProtectionEnv {
            home: Some(PathBuf::from(home)),
        }
    }

    fn work_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaseifu-duplicates-scan-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_home_file_is_not_protected() {
        let env = protection_env("/Users/me");
        for path in ["/Users/me/notes.txt", "/Users/me/a/b.txt"] {
            assert_eq!(protection_reason(Path::new(path), &env), None, "{path}");
        }
    }

    #[test]
    fn the_protected_trees_are_named() {
        let env = protection_env("/Users/me");
        for (path, reason) in [
            ("/Users/me/Library/notes.txt", REASON_LIBRARY),
            ("/Library/Preferences/x.plist", REASON_LIBRARY),
            ("/Users/me/.Trash/notes.txt", REASON_SYSTEM_AREA),
            ("/Volumes/Archive/.Trashes/501/x", REASON_SYSTEM_AREA),
            ("/Users/me/.Spotlight-V100/x", REASON_SYSTEM_AREA),
            ("/Users/me/.fseventsd/x", REASON_SYSTEM_AREA),
            ("/Users/me/work/Caches/x.bin", REASON_CACHE),
            ("/private/tmp/x.bin", REASON_SYSTEM_TREE),
            ("/System/Library/CoreServices/x", REASON_LIBRARY),
            ("/usr/bin/x", REASON_SYSTEM_TREE),
            ("/Users/other/notes.txt", REASON_OTHER_USER),
        ] {
            assert_eq!(
                protection_reason(Path::new(path), &env),
                Some(reason),
                "{path}"
            );
        }
    }

    #[test]
    fn an_external_volume_and_the_scratch_tree_are_not_protected() {
        let env = protection_env("/Users/me");
        for path in ["/Volumes/Archive/x.jpg", "/var/folders/ab/cd/T/x.bin"] {
            assert_eq!(protection_reason(Path::new(path), &env), None, "{path}");
        }
    }

    #[test]
    fn a_user_folder_named_like_a_system_tree_is_not_protected() {
        let env = protection_env("/Users/me");
        for path in [
            "/Users/me/var/a.txt",
            "/Users/me/tmp/a.txt",
            "/Users/me/system/a.txt",
        ] {
            assert_eq!(protection_reason(Path::new(path), &env), None, "{path}");
        }
    }

    #[test]
    fn the_walk_collects_the_size_and_skips_the_protected_trees() {
        let dir = work_dir("walk");
        let wanted = dir.join("wanted.bin");
        std::fs::write(&wanted, b"12345678").expect("wanted");
        std::fs::write(dir.join("other.bin"), b"1234").expect("other");
        for name in [".Trash", "Caches"] {
            let protected = dir.join(name);
            std::fs::create_dir_all(&protected).expect("protected dir");
            std::fs::write(protected.join("hidden.bin"), b"12345678").expect("hidden");
        }

        let outcome = walk_roots_in(std::slice::from_ref(&dir), 8, &protection_env("/Users/me"));
        assert_eq!(outcome.paths, vec![wanted.clone()]);
        assert_eq!(outcome.skipped_roots, 2, ".Trash and Caches are pruned");
        assert_eq!(outcome.errors, 0);
    }

    #[test]
    fn the_walk_does_not_follow_a_symbolic_link() {
        let dir = work_dir("walk-link");
        let target = dir.join("target.bin");
        std::fs::write(&target, b"12345678").expect("target");
        let link = dir.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");

        let outcome = walk_roots_in(std::slice::from_ref(&dir), 8, &protection_env("/Users/me"));
        assert!(
            !outcome.paths.contains(&link),
            "a link is never a candidate: {:?}",
            outcome.paths
        );
        assert_eq!(outcome.paths, vec![target]);
        assert_eq!(outcome.symlinks, 1);
    }

    #[test]
    fn the_walk_is_deterministic() {
        let dir = work_dir("walk-order");
        for name in ["c.bin", "a.bin", "b.bin"] {
            std::fs::write(dir.join(name), b"12345678").expect("file");
        }
        let first = walk_roots_in(std::slice::from_ref(&dir), 8, &protection_env("/Users/me"));
        let second = walk_roots_in(std::slice::from_ref(&dir), 8, &protection_env("/Users/me"));
        assert_eq!(first.paths, second.paths);
        let mut sorted = first.paths.clone();
        sorted.sort();
        assert_eq!(first.paths, sorted);
    }

    #[test]
    fn a_protected_root_is_counted_and_never_entered() {
        let dir = work_dir("walk-protected-root");
        std::fs::write(dir.join("a.bin"), b"12345678").expect("file");
        let outcome = walk_roots_in(std::slice::from_ref(&dir), 8, &protection_env("/Users/me"));
        assert_eq!(outcome.paths.len(), 1);
        // A root the rules protect is passed over in one step.
        let library = PathBuf::from("/Users/me/Library");
        let outcome = walk_roots_in(&[library], 8, &protection_env("/Users/me"));
        assert!(outcome.paths.is_empty());
        assert_eq!(outcome.skipped_roots, 1);
    }
}

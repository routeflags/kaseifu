//! Whether a candidate is a byte-identical copy of the anchor (issue #69).
//!
//! One question in three steps, in the order the issue fixed:
//!
//! 1. the size, read again from the filesystem - the Spotlight index can be
//!    stale, so an indexed size is never trusted,
//! 2. the device and inode, so a hard link - which is the same file under a
//!    second name, not a second copy - is told apart without reading a byte,
//! 3. the SHA-256 of the bytes, the only answer that makes two files copies.
//!
//! The same three values are compared again immediately before a file is moved
//! to the Trash ([`recheck`]): a file rewritten between hashing and deleting is
//! skipped with the reason instead of being deleted.

use sha2::{Digest, Sha256};
use std::fs::Metadata;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::SystemTime;

/// Bytes read per `read` call while hashing (one pass, bounded memory).
pub const HASH_BUFFER_BYTES: usize = 64 * 1024;

/// The one sentence a file that changed while it was being read reports.
pub const CHANGED_WHILE_READING: &str = "the file changed while it was being read";

/// What a hard link shares with the file it names: the device and the inode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    /// `st_dev`: which volume the inode lives on.
    pub device: u64,
    /// `st_ino`: the file itself, unique per volume.
    pub inode: u64,
}

impl FileIdentity {
    /// The identity `metadata` describes (a link's own metadata, never a
    /// target's: the caller passes `symlink_metadata`).
    pub fn of(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

/// A file as it was when it was hashed: the three values the Trash step
/// compares again before it touches anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    /// Size in bytes.
    pub size: u64,
    /// Modification time, when the filesystem reports one.
    pub modified: Option<SystemTime>,
    /// Lowercase hex SHA-256 of the whole file.
    pub sha256: String,
}

/// Why a file is no longer the one that was hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The path is gone (or is now a link to nothing).
    Missing,
    /// The size differs from the snapshot.
    Size,
    /// The modification time differs from the snapshot.
    Modified,
    /// The bytes hash to a different digest.
    Digest,
    /// The file could not be read again.
    Unreadable,
}

impl Change {
    /// The reason the report states (ASCII, one clause).
    pub fn reason(self) -> &'static str {
        match self {
            Self::Missing => "it disappeared after it was hashed",
            Self::Size => "its size changed after it was hashed",
            Self::Modified => "its modification time changed after it was hashed",
            Self::Digest => "its SHA-256 changed after it was hashed",
            Self::Unreadable => "it could not be read again",
        }
    }
}

/// True when `path` is a symbolic link (the link is looked at, never its
/// target: kaseifu does not follow one).
pub fn is_symlink(path: &Path) -> std::io::Result<bool> {
    Ok(symlink_metadata(path)?.file_type().is_symlink())
}

/// The device and inode of `path` itself.
pub fn identity(path: &Path) -> std::io::Result<FileIdentity> {
    Ok(FileIdentity::of(&symlink_metadata(path)?))
}

/// The size of `path` itself, read now.
pub fn size(path: &Path) -> std::io::Result<u64> {
    Ok(symlink_metadata(path)?.len())
}

/// The modification time of `path` itself.
pub fn modified(path: &Path) -> std::io::Result<Option<SystemTime>> {
    Ok(symlink_metadata(path)?.modified().ok())
}

/// Lowercase hex SHA-256 of the whole file, read in one streaming pass.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER_BYTES];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Size, modification time and digest of one file.
///
/// A file that changes *while* it is read is an error rather than a digest of a
/// half-rewritten file: the two metadata reads bracket the hash, and a file
/// under a write cannot be called identical to anything.
pub fn snapshot(path: &Path) -> std::io::Result<FileState> {
    let before = symlink_metadata(path)?;
    let size = before.len();
    let modified = before.modified().ok();
    let sha256 = sha256_file(path)?;
    let after = symlink_metadata(path)?;
    if after.len() != size || after.modified().ok() != modified {
        return Err(std::io::Error::other(CHANGED_WHILE_READING));
    }
    Ok(FileState {
        size,
        modified,
        sha256,
    })
}

/// Read `path` again and refuse when it is no longer the file that was hashed:
/// size, modification time and digest all have to match the snapshot.
///
/// This is the last gate before a move to the Trash, so the digest is taken
/// again even though it was just taken: a size and a timestamp can match while
/// the bytes differ.
pub fn recheck(path: &Path, expected: &FileState) -> Result<(), Change> {
    let metadata = symlink_metadata(path).map_err(|_| Change::Missing)?;
    if metadata.file_type().is_symlink() {
        return Err(Change::Missing);
    }
    if metadata.len() != expected.size {
        return Err(Change::Size);
    }
    if metadata.modified().ok() != expected.modified {
        return Err(Change::Modified);
    }
    let digest = sha256_file(path).map_err(|_| Change::Unreadable)?;
    if digest != expected.sha256 {
        return Err(Change::Digest);
    }
    Ok(())
}

/// `symlink_metadata` spelled once, so every read of a link stays a read of the
/// link itself.
fn symlink_metadata(path: &Path) -> std::io::Result<Metadata> {
    std::fs::symlink_metadata(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn work_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaseifu-duplicates-identity-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn the_same_bytes_hash_the_same_from_two_paths() {
        let dir = work_dir("hash");
        let left = dir.join("left.bin");
        let right = dir.join("right.bin");
        std::fs::write(&left, b"identical bytes").expect("left");
        std::fs::write(&right, b"identical bytes").expect("right");
        assert_eq!(
            sha256_file(&left).expect("hash"),
            sha256_file(&right).expect("hash")
        );
        std::fs::write(&right, b"other bytes").expect("right");
        assert_ne!(
            sha256_file(&left).expect("hash"),
            sha256_file(&right).expect("hash")
        );
    }

    #[test]
    fn a_hard_link_shares_device_and_inode_and_a_copy_does_not() {
        let dir = work_dir("inode");
        let anchor = dir.join("anchor.bin");
        std::fs::write(&anchor, b"bytes").expect("anchor");
        let link = dir.join("link.bin");
        std::fs::hard_link(&anchor, &link).expect("hard link");
        let copy = dir.join("copy.bin");
        std::fs::write(&copy, b"bytes").expect("copy");

        assert_eq!(
            identity(&anchor).expect("identity"),
            identity(&link).expect("identity")
        );
        assert_ne!(
            identity(&anchor).expect("identity"),
            identity(&copy).expect("identity")
        );
    }

    #[test]
    fn a_rewritten_file_fails_the_recheck_even_at_the_same_size() {
        let dir = work_dir("toctou");
        let path = dir.join("copy.bin");
        std::fs::write(&path, b"aaaa").expect("write");
        let state = snapshot(&path).expect("snapshot");
        assert_eq!(state.size, 4);
        assert_eq!(recheck(&path, &state), Ok(()));

        std::fs::write(&path, b"bbbb").expect("rewrite");
        let changed = recheck(&path, &state).expect_err("a different digest");
        assert!(
            matches!(changed, Change::Size | Change::Modified | Change::Digest),
            "{changed:?}"
        );
    }

    #[test]
    fn a_grown_file_is_a_size_change() {
        let dir = work_dir("grow");
        let path = dir.join("copy.bin");
        std::fs::write(&path, b"aaaa").expect("write");
        let state = snapshot(&path).expect("snapshot");
        std::fs::write(&path, b"aaaa-bbbb").expect("append");
        assert_eq!(recheck(&path, &state), Err(Change::Size));
    }

    #[test]
    fn a_removed_file_is_missing() {
        let dir = work_dir("missing");
        let path = dir.join("copy.bin");
        std::fs::write(&path, b"aaaa").expect("write");
        let state = snapshot(&path).expect("snapshot");
        std::fs::remove_file(&path).expect("remove");
        assert_eq!(recheck(&path, &state), Err(Change::Missing));
    }

    #[test]
    fn a_symlink_is_seen_as_a_link_and_never_as_its_target() {
        let dir = work_dir("link");
        let target = dir.join("target.bin");
        std::fs::write(&target, b"0123456789").expect("target");
        let link = dir.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");

        assert!(is_symlink(&link).expect("lstat"));
        assert!(!is_symlink(&target).expect("lstat"));
        assert_ne!(
            size(&link).expect("link size"),
            size(&target).expect("target size")
        );
    }
}

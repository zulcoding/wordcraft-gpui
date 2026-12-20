//! Shared test fixtures for bridge tests.
//!
//! Batch 244: the named `temp_dir` helpers in several test
//! modules used a predictable PID-derived pathname in the
//! shared system temp directory, created it with
//! `create_dir_all` (adopting whatever already stood there),
//! and cleaned up only after every assertion had passed.
//! A stale directory from a reused PID — or a pre-planted
//! one — could therefore be read as fixture state, deleted
//! by the hardening helper's pre-clean, or left behind by a
//! failed assertion. This guard is the batch 214/215/243
//! standard instead: exclusively created (collision retries
//! the next name, never adopts or deletes the existing
//! directory), mode 0700 in the Unix mkdir call itself, and
//! owned by a Drop guard so cleanup also runs on unwind.
//!
//! Batch 245 (Dot PR #262 P3): callers no longer delete a
//! guard-owned directory by pathname while the guard is
//! still live — if the name were reused before the guard
//! dropped, the guard would delete the replacement. The
//! guard also records the created directory's Unix identity
//! (device + inode) and, on drop, removes the pathname only
//! when it still names that same directory, so a directory
//! that replaced the owned one survives byte-exact. The
//! guard holds the directory open for its whole lifetime:
//! while that handle lives the inode cannot be recycled, so
//! a replacement can never alias the recorded identity
//! (a bare stat-then-compare would race inode reuse, which
//! CI proved happens immediately on delete + recreate).

use std::ops::Deref;
use std::path::{Path, PathBuf};

/// An exclusively created private temp directory, removed
/// (with everything the test wrote inside it) on drop.
/// On Unix the drop removes the pathname only while it
/// still names the directory this guard created.
#[derive(Debug)]
pub(super) struct TestTempDir {
    path: PathBuf,
    /// `(device, inode)` of the created directory on Unix;
    /// `None` where the platform has no such identity, in
    /// which case drop falls back to removing by pathname.
    identity: Option<(u64, u64)>,
    /// Open handle to the created directory (Unix only;
    /// always `None` elsewhere). Holding it pins the inode
    /// for the guard's lifetime, so the identity above can
    /// never be recycled by a replacement directory.
    #[allow(dead_code)]
    handle: Option<std::fs::File>,
}

fn identity_of(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(path)
            .ok()
            .map(|metadata| (metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

impl Deref for TestTempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestTempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        // A known identity that no longer matches — the
        // owned directory was already removed, or another
        // directory now stands at this pathname — means
        // there is nothing of ours left to remove. Deleting
        // by pathname anyway would destroy the replacement.
        if self
            .identity
            .is_some_and(|identity| identity_of(&self.path) != Some(identity))
        {
            return;
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn candidate(base: &Path, prefix: &str, unique: u64) -> PathBuf {
    base.join(format!("wc-test-{prefix}-{}-{unique}", std::process::id()))
}

fn create_temp_dir(base: &Path, prefix: &str, first: u64) -> std::io::Result<TestTempDir> {
    assert!(
        !prefix.is_empty()
            && prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "temp dir prefix must be a plain name: {prefix:?}"
    );
    for offset in 0..128u64 {
        let path = candidate(base, prefix, first.wrapping_add(offset));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => {
                // Pin the inode before anything can remove
                // and recreate this pathname. If the handle
                // cannot be opened the guard could not tell
                // its directory from a replacement, so fail
                // creation (removing the still-empty dir)
                // rather than arm a pathname-only delete.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt as _;
                    match std::fs::File::open(&path) {
                        Ok(handle) => {
                            let identity = handle
                                .metadata()
                                .ok()
                                .map(|metadata| (metadata.dev(), metadata.ino()));
                            return Ok(TestTempDir {
                                path,
                                identity,
                                handle: Some(handle),
                            });
                        }
                        Err(error) => {
                            let _ = std::fs::remove_dir(&path);
                            return Err(error);
                        }
                    }
                }
                #[cfg(not(unix))]
                return Ok(TestTempDir {
                    path,
                    identity: None,
                    handle: None,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("128 temp dir candidates for {prefix:?} already exist"),
    ))
}

/// Create a fresh private temp directory for one test.
/// Panics like the helpers it replaces when the system temp
/// directory itself refuses.
pub(super) fn temp_dir(prefix: &str) -> TestTempDir {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let first = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    create_temp_dir(&std::env::temp_dir(), prefix, first)
        .unwrap_or_else(|error| panic!("create temp dir {prefix:?}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_dir_unique_private_and_cleaned_up_on_drop() {
        let first = temp_dir("batch244-unique");
        let second = temp_dir("batch244-unique");
        assert_ne!(
            first.as_ref(),
            second.as_ref(),
            "each call owns its own directory"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(first.as_ref())
                .expect("temp dir metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "temp dir is private from creation");
        }
        std::fs::write(first.join("document.docx"), b"docx").expect("write fixture");
        std::fs::write(second.join("sibling.docx"), b"sibling").expect("write sibling");
        let first_path = first.as_ref().to_path_buf();
        drop(first);
        assert!(!first_path.exists(), "drop removes dir and contents");
        assert_eq!(
            std::fs::read(second.join("sibling.docx")).expect("sibling survives"),
            b"sibling",
            "sibling guard untouched"
        );
    }

    #[test]
    fn temp_dir_collision_never_adopts_or_deletes_existing() {
        let base = temp_dir("batch244-base");
        // Plant the first candidate with sentinel contents:
        // creation must retry the next name and leave the
        // planted directory byte-exact, never adopt it as
        // fixture state or delete it to make room.
        let planted = candidate(base.as_ref(), "batch244-collision", 41);
        std::fs::create_dir(&planted).expect("plant collision");
        std::fs::write(planted.join("sentinel"), b"keep").expect("write sentinel");
        let created =
            create_temp_dir(base.as_ref(), "batch244-collision", 41).expect("collision retries");
        assert_ne!(created.as_ref(), planted.as_path());
        assert_eq!(
            std::fs::read(planted.join("sentinel")).expect("sentinel survives"),
            b"keep",
            "existing directory untouched"
        );
    }

    /// Dot PR #262 P3: a caller that deleted the owned
    /// directory by pathname while the guard was live left
    /// the guard armed against whatever reused the name.
    /// Callers no longer do that, and the guard itself now
    /// refuses to delete a replacement directory.
    #[cfg(unix)]
    #[test]
    fn temp_dir_drop_never_deletes_replacement_directory() {
        let guard = temp_dir("batch245-replacement");
        let path = guard.as_ref().to_path_buf();
        std::fs::write(path.join("owned"), b"owned").expect("write owned fixture");
        // Simulate the old caller pattern plus name reuse:
        // the owned directory goes away and an unrelated
        // directory with sentinel contents takes its place
        // before the guard drops.
        std::fs::remove_dir_all(&path).expect("remove owned dir");
        std::fs::create_dir(&path).expect("plant replacement");
        std::fs::write(path.join("sentinel"), b"keep").expect("write sentinel");
        drop(guard);
        assert_eq!(
            std::fs::read(path.join("sentinel")).expect("replacement survives guard drop"),
            b"keep",
            "replacement directory untouched"
        );
        // The replacement is this test's own fixture now,
        // not guard-owned; clean it up directly.
        std::fs::remove_dir_all(&path).expect("clean replacement");
    }
}

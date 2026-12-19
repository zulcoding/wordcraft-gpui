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

use std::ops::Deref;
use std::path::{Path, PathBuf};

/// An exclusively created private temp directory, removed
/// (with everything the test wrote inside it) on drop.
#[derive(Debug)]
pub(super) struct TestTempDir {
    path: PathBuf,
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
            Ok(()) => return Ok(TestTempDir { path }),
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
}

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
//!
//! Batch 246 (Dot PR #263 P3): the identity read from the
//! held handle is required, not best-effort. A metadata
//! failure previously produced a guard with no recorded
//! identity, whose drop fell through to pathname-only
//! cleanup — exactly the replacement-deleting behaviour
//! batch 245 removed. Creation now fails (removing the
//! still-empty directory) instead of arming such a guard.
//!
//! Batch 247: the inline PID-derived round-trip dirs in
//! the authorities, bibliography, building-blocks,
//! equation, figures/index, link, and xref tests move to
//! this guard too. One of them (building blocks) even
//! pre-cleaned with `remove_dir_all` on the predictable
//! pathname and never cleaned up afterwards; the rest
//! adopted whatever stood there via `create_dir_all` and
//! deleted by pathname only after every assertion passed.
//!
//! Batch 248: the nine inline PID-derived dirs in the
//! picture/header-footer tests move to this guard too.
//! They adopted whatever stood at the predictable
//! pathname via `create_dir_all` — a stale gradient.bmp
//! or saved .docx from a reused PID would be read as
//! fixture state — and deleted by pathname only after
//! every assertion passed.
//!
//! Batch 249: the nine inline PID-derived dirs in the
//! notes/comments and track-changes tests move to this
//! guard too. They adopted whatever stood at the
//! predictable pathname via `create_dir_all` — a stale
//! saved .docx from a reused PID would be read as fixture
//! state — and deleted by pathname only after every
//! assertion passed.
//!
//! Batch 250: the nine inline PID-derived dirs in the
//! spellcheck/dictionary, image, page-setup, and macro
//! picture tests move to this guard too. Eight adopted
//! whatever stood at the predictable pathname via
//! `create_dir_all`; the dictionary wiring test did not
//! create its base at all, so a stale nested dictionary
//! from a reused PID could be loaded as fixture state.
//! All nine deleted by pathname only after every
//! assertion passed.
//!
//! Batch 251: the eight inline PID-derived dirs in the
//! find/replace, font, selection/alignment, style/list,
//! and table round-trip tests move to this guard too,
//! and so does the preferences tests' own `TempDir`
//! wrapper — it pre-cleaned with `remove_dir_all` on a
//! predictable name+PID+counter pathname (deleting
//! whatever stood there, including a pre-planted tree)
//! and deleted by pathname on drop with no identity
//! check. The wrapper now holds this guard; the eight
//! inline sites adopted via `create_dir_all` and deleted
//! by pathname only after every assertion passed.
//!
//! Batch 252: the fourteen inline PID-derived dirs in
//! the themes tests and the templates helper move to
//! this guard too. The themes sites adopted via
//! `create_dir_all` (two even shared one pathname) and
//! deleted by pathname mid-test or not at all; the
//! templates helper pre-cleaned with `remove_dir_all`
//! on its predictable pathname and its callers deleted
//! the parent by pathname after every assertion. The
//! helper now returns the guard beside the file path.
//!
//! Batch 253: the options tests move to this guard too:
//! the save-folder helper (which pre-cleaned its
//! predictable pathname), the thirteen dictionary dirs
//! (pre-cleaned, then deleted by pathname after every
//! assertion), the relative-folder fixture under the
//! working directory, and the eligibility probe path.
//! Three options behaviours shape the guard: a fixture
//! may need to stand under a chosen base directory
//! (`temp_dir_in`, for the relative path), a test may
//! need its folder genuinely gone mid-test (consuming
//! `remove`, never a pathname delete under a live
//! guard), and dictionary tests chmod their directory
//! read-only mid-test, so drop restores owner write on
//! the owned directory before removing it — otherwise
//! cleanup on unwind would silently fail.
//!
//! Batch 254 (Dot PR #271 P3): consuming `remove` no
//! longer wraps the guard in `ManuallyDrop`, which leaked
//! the allocated pathname and dropped the held handle —
//! releasing the Unix identity pin — before cleanup ran.
//! It disarms the guard instead: fields deallocate
//! normally and the handle stays alive through removal,
//! on both the success and identity-mismatch paths.
//!
//! Batch 255: the ten inline PID-derived dirs in the
//! doc_view save/recovery acceptance tests themselves
//! move to this guard too. They adopted whatever stood
//! at the predictable pathname via `create_dir_all` —
//! a stale round.docx, .bak, or recovery copy from a
//! reused PID could be read as fixture state (the
//! first-save test even asserts no .bak exists, which
//! a stale one would falsify) — and deleted by
//! pathname only after every assertion passed.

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
    /// Cleanup still owed on drop. Consuming `remove`
    /// disarms this instead of leaking the guard through
    /// `ManuallyDrop`, so the pathname deallocates and
    /// the held handle lives through the removal itself.
    armed: bool,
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

impl TestTempDir {
    /// Remove the owned directory now, consuming the
    /// guard. For tests whose fixture state is "the
    /// folder is gone" — deleting by pathname under a
    /// live guard is the batch 245 pattern, even though
    /// the identity check would spare a replacement.
    pub(super) fn remove(mut self) -> std::io::Result<()> {
        if self
            .identity
            .is_some_and(|identity| identity_of(&self.path) != Some(identity))
        {
            // Nothing of ours stands at the pathname; the
            // replacement must survive. Disarm so the
            // normal drop deallocates the fields without
            // deleting by pathname.
            self.armed = false;
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "owned temp directory no longer stands at its pathname",
            ));
        }
        // The held handle stays alive through the removal
        // (it drops with the guard afterwards), so the
        // identity pin is never released early; disarming
        // keeps drop from retrying a removal whose result
        // the caller already receives.
        restore_owner_write(&self.path);
        let result = std::fs::remove_dir_all(&self.path);
        self.armed = false;
        result
    }
}

/// A test may chmod its owned directory read-only
/// mid-test (the dictionary write-failure legs do);
/// without owner write, removing its contents fails
/// and cleanup would silently leak the directory.
fn restore_owner_write(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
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
        restore_owner_write(&self.path);
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Arm a guard for a just-created directory from its held
/// handle and that handle's metadata. Without the recorded
/// identity the guard could not tell its directory from a
/// replacement, so a metadata failure fails creation —
/// removing the still-empty directory — rather than
/// returning a pathname-only guard (Dot PR #263 P3).
#[cfg(unix)]
fn arm_guard(
    path: PathBuf,
    handle: std::fs::File,
    metadata: std::io::Result<std::fs::Metadata>,
) -> std::io::Result<TestTempDir> {
    use std::os::unix::fs::MetadataExt as _;
    match metadata {
        Ok(metadata) => Ok(TestTempDir {
            path,
            identity: Some((metadata.dev(), metadata.ino())),
            handle: Some(handle),
            armed: true,
        }),
        Err(error) => {
            drop(handle);
            let _ = std::fs::remove_dir(&path);
            Err(error)
        }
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
                    match std::fs::File::open(&path) {
                        Ok(handle) => {
                            let metadata = handle.metadata();
                            return arm_guard(path, handle, metadata);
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
                    armed: true,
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
    temp_dir_in(&std::env::temp_dir(), prefix)
}

/// The same guard under a chosen base directory, for
/// fixtures that must stand somewhere specific — the
/// options relative-folder test needs its directory
/// under the working directory so the relative spelling
/// really resolves.
pub(super) fn temp_dir_in(base: &Path, prefix: &str) -> TestTempDir {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let first = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    create_temp_dir(base, prefix, first)
        .unwrap_or_else(|error| panic!("create temp dir {prefix:?} in {base:?}: {error}"))
}

/// Batch 347: the bridge sibling of the batch346 GPUI
/// probe. Dictionary legs chmod their folder/file
/// read-only (or the file unreadable) and assert the
/// act cannot land — true only for an unprivileged
/// process. Root with CAP_DAC_OVERRIDE writes and
/// reads anyway, so the leg asserted a failure that
/// never happened although the app behaved correctly.
/// Probe instead of assuming: apply the restrictive
/// modes, then try the operation the leg needs
/// refused. Refusal means the modes really block and
/// the leg runs with every assertion intact; success
/// means this process bypasses the modes, so restore
/// writable modes and report false so the caller
/// skips only that leg.
#[cfg(unix)]
pub(super) fn make_dir_and_file_read_only(dir: &Path, file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o444)).unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let probe = dir.join(".wc-readonly-probe");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Err(_) => true,
        Ok(handle) => {
            drop(handle);
            std::fs::remove_file(&probe).unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
            false
        }
    }
}

/// Batch 347: single-file variant for the unwritable
/// lock-sidecar leg — chmod 0444, then probe a write
/// open (no truncate, so a bypassing probe changes
/// no bytes). Same contract as above.
#[cfg(unix)]
pub(super) fn make_file_read_only(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o444)).unwrap();
    match std::fs::OpenOptions::new().write(true).open(file) {
        Err(_) => true,
        Ok(handle) => {
            drop(handle);
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
            false
        }
    }
}

/// Batch 347: unreadable-file variant for the
/// unknown-disk-state legs — chmod 0000, then probe
/// a read open. Same contract as above.
#[cfg(unix)]
pub(super) fn make_file_unreadable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
    match std::fs::File::open(file) {
        Err(_) => true,
        Ok(handle) => {
            drop(handle);
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
            false
        }
    }
}

/// Batch 360 (Dot PR #378 P3): a grouped
/// fixture can only stand under a second
/// group when the process has one; on a
/// same-group runner the gid assertions
/// pass even if the writer lost a
/// standing alternate group, and the
/// branch `println!` is captured by the
/// harness, so the log never shows which
/// leg ran. Re-run the named test in a
/// child with `--nocapture` and require
/// its branch marker in the child's
/// stdout, as batch 357 did for
/// preferences: a same-group run is named
/// as such and cannot read as a
/// differing-group proof, and a renamed
/// test or dropped marker fails here
/// instead of passing vacuously. The
/// differing-group and refusal legs
/// themselves are pinned deterministically
/// in preferences_tests
/// (`standing_owner_group_applied_before_mode_and_failure_refuses`).
/// Batch 361 (Dot PR #379 P3): naming
/// the branch inside the child is not
/// enough — the parent consumed the
/// child's stdout and returned, so the
/// hosted log showed only the wrapper
/// `ok`, never which branch the runner
/// actually took. Surface the selected
/// branch: echo it, and when
/// `WC_GID_BRANCH_LOG` names a file
/// (CI sets it), append the branch line
/// there so a logged CI step can print
/// it. Append-mode small writes from
/// parallel tests do not interleave in
/// practice. Returns the branch taken.
#[cfg(unix)]
pub(super) fn record_gid_branch(marker: &str, child_stdout: &str) -> &'static str {
    let log = std::env::var_os("WC_GID_BRANCH_LOG").map(std::path::PathBuf::from);
    record_gid_branch_to(marker, child_stdout, log.as_deref())
}

#[cfg(unix)]
fn record_gid_branch_to(
    marker: &str,
    child_stdout: &str,
    log: Option<&std::path::Path>,
) -> &'static str {
    let branch = if child_stdout.contains(&format!("{marker} alternate-group")) {
        "alternate-group"
    } else {
        assert!(
            child_stdout.contains(&format!("{marker} same-group")),
            "gid child did not name its gid branch; stdout:\n{child_stdout}"
        );
        "same-group"
    };
    eprintln!("{marker} {branch}");
    if let Some(path) = log {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{marker} {branch}");
        }
    }
    branch
}

#[cfg(unix)]
pub(super) fn gid_branch_named_in_child(test: &str, marker: &str) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(test)
        .arg("--exact")
        .arg("--nocapture")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match child.try_wait().unwrap() {
            Some(status) => {
                // Child output is a few harness
                // lines plus the marker, far
                // below the pipe buffer, so
                // reading after exit cannot
                // deadlock. Read it before
                // asserting the status so a
                // child panic is reported,
                // not swallowed.
                let mut out = String::new();
                use std::io::Read;
                child
                    .stdout
                    .take()
                    .unwrap()
                    .read_to_string(&mut out)
                    .unwrap();
                assert!(
                    status.success(),
                    "gid child {test} failed: {status}; stdout:\n{out}"
                );
                assert!(
                    out.contains("1 passed; 0 failed"),
                    "gid child {test} did not report exactly \
                     one passed test; stdout:\n{out}"
                );
                record_gid_branch(marker, &out);
                return;
            }
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("gid child {test} hung past the deadline");
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
}

#[cfg(test)]
/// Batch 364: POSIX ACL fixtures.
/// Raw `system.posix_acl_access`
/// bytes: version 2 header, then
/// (tag, perm, id) entries —
/// user-object, one named user
/// (this process's uid, read),
/// group-object, mask, other —
/// matching a 0640 file whose
/// named entry grants read beyond
/// the group. Crafted directly so
/// no `setfacl` binary is needed;
/// the kernel validates on set.
#[cfg(target_os = "linux")]
fn acl_bytes_named_user(owner: u16, named: u16, group: u16, mask: u16, other: u16) -> Vec<u8> {
    let uid = unsafe { libc::getuid() };
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&2u32.to_le_bytes());
    for (tag, perm, id) in [
        (1u16, owner, u32::MAX),
        (2, named, uid),
        (4, group, u32::MAX),
        (16, mask, u32::MAX),
        (32, other, u32::MAX),
    ] {
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&perm.to_le_bytes());
        bytes.extend_from_slice(&id.to_le_bytes());
    }
    bytes
}

#[cfg(target_os = "linux")]
fn set_xattr(path: &Path, name: &[u8], value: &[u8]) {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: setxattr on the
    // NUL-terminated path/name with
    // the value slice.
    let rc = unsafe {
        libc::setxattr(
            c_path.as_ptr(),
            name.as_ptr() as *const libc::c_char,
            value.as_ptr() as *const libc::c_void,
            value.len(),
            0,
        )
    };
    assert_eq!(
        rc,
        0,
        "fixture ACL stands on {}: {}",
        path.display(),
        std::io::Error::last_os_error()
    );
}

/// Stand a named-user read ACL on
/// a 0640 fixture file (batch 364)
/// and return the exact bytes the
/// kernel reports back.
#[cfg(target_os = "linux")]
pub(super) fn set_named_user_acl(path: &Path) -> Vec<u8> {
    set_named_user_acl_with(path, 4, 4)
}

/// Stand a named-user ACL with the
/// given named perm and mask on a
/// fixture file (batch 364 R2: a
/// newer access decision that must
/// not be overwritten).
#[cfg(target_os = "linux")]
pub(super) fn set_named_user_acl_with(path: &Path, named: u16, mask: u16) -> Vec<u8> {
    set_xattr(
        path,
        b"system.posix_acl_access\0",
        &acl_bytes_named_user(6, named, 4, mask, 0),
    );
    acl_of(path).expect("fixture ACL reads back")
}

/// Stand a default ACL on a folder
/// (batch 364): files created
/// inside inherit the named-user
/// entry, made effective when
/// their mode widens.
/// Named-user ACL with folder
/// owner bits (batch 365).
/// Named ACL with explicit
/// group-object grant and mask
/// (batch 365 R2: group grant
/// hidden behind a zero mask).
#[cfg(target_os = "linux")]
pub(super) fn set_acl_group_object(path: &Path, group: u16, mask: u16) {
    set_xattr(
        path,
        b"system.posix_acl_access\0",
        &acl_bytes_named_user(6, 4, group, mask, 0),
    );
}

#[cfg(target_os = "linux")]
pub(super) fn set_folder_named_user_acl(path: &Path) {
    set_xattr(
        path,
        b"system.posix_acl_access\0",
        &acl_bytes_named_user(7, 4, 5, 5, 0),
    );
}

#[cfg(target_os = "linux")]
pub(super) fn set_default_acl_base(dir: &Path) {
    // Base entries only, no named
    // entry and no mask (batch 364
    // R3): the kernel omits the
    // inherited access xattr on
    // files created inside.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&2u32.to_le_bytes());
    for (tag, perm) in [(1u16, 7u16), (4, 5), (32, 0)] {
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&perm.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    }
    set_xattr(dir, b"system.posix_acl_default\0", &bytes);
}

#[cfg(target_os = "linux")]
pub(super) fn set_default_acl(dir: &Path) {
    set_xattr(
        dir,
        b"system.posix_acl_default\0",
        &acl_bytes_named_user(7, 4, 5, 5, 0),
    );
}

/// The ACL bytes standing at
/// `path`, `None` when it carries
/// none (batch 364).
#[cfg(target_os = "linux")]
pub(super) fn default_acl_of(path: &Path) -> Option<Vec<u8>> {
    xattr_of(path, c"system.posix_acl_default")
}

/// Stand a `user.*` xattr on a
/// fixture file (batch 367) and
/// read it back.
#[cfg(target_os = "linux")]
pub(super) fn set_user_xattr(path: &Path, name: &[u8], value: &[u8]) {
    set_xattr(path, name, value);
}

#[cfg(target_os = "linux")]
pub(super) fn user_xattr_of(path: &Path, name: &std::ffi::CStr) -> Option<Vec<u8>> {
    xattr_of(path, name)
}

#[cfg(target_os = "linux")]
pub(super) fn acl_of(path: &Path) -> Option<Vec<u8>> {
    xattr_of(path, c"system.posix_acl_access")
}

#[cfg(target_os = "linux")]
fn xattr_of(path: &Path, name: &std::ffi::CStr) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: getxattr size query,
    // then read into the sized buffer.
    let size = unsafe { libc::getxattr(c_path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0) };
    if size <= 0 {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    let read = unsafe {
        libc::getxattr(
            c_path.as_ptr(),
            name.as_ptr(),
            bytes.as_mut_ptr() as *mut libc::c_void,
            bytes.len(),
        )
    };
    assert!(read > 0, "ACL read back on {}", path.display());
    bytes.truncate(read as usize);
    Some(bytes)
}

mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn record_gid_branch_surfaces_selected_branch() {
        // Batch 361: the selected branch
        // must reach the log file CI
        // prints, for both branches, and
        // a missing marker must refuse.
        // No env mutation: parallel
        // recorders read WC_GID_BRANCH_LOG
        // concurrently, and removing it
        // mid-run silently dropped a
        // sibling branch line in CI.
        let dir = temp_dir("batch361-gid-branch-log");
        let log = dir.as_ref().join("branches.log");
        assert_eq!(
            record_gid_branch_to(
                "WC_TEST_GID_BRANCH",
                "x WC_TEST_GID_BRANCH same-group y",
                Some(&log)
            ),
            "same-group"
        );
        assert_eq!(
            record_gid_branch_to(
                "WC_TEST_GID_BRANCH",
                "x WC_TEST_GID_BRANCH alternate-group y",
                Some(&log)
            ),
            "alternate-group"
        );
        let logged = std::fs::read_to_string(&log).unwrap();
        assert!(logged.contains("WC_TEST_GID_BRANCH same-group"), "{logged}");
        assert!(
            logged.contains("WC_TEST_GID_BRANCH alternate-group"),
            "{logged}"
        );
    }

    #[test]
    fn temp_dir_unique_private_and_cleaned_up_on_drop() {
        // Batch 279 (Dot PR #296 P3): a setgid TMPDIR
        // makes the kernel add the setgid bit to every
        // new subdirectory (02700) even though mkdir
        // asked for 0700 and group/other still have no
        // access, so the exact-mode oracle below stands
        // under a controlled non-setgid parent instead
        // of the ambient temp dir.
        let base = temp_dir("batch279-base");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(base.as_ref(), std::fs::Permissions::from_mode(0o700))
                .expect("clear inherited setgid on controlled parent");
            let mode = std::fs::metadata(base.as_ref())
                .expect("controlled parent metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o7777, 0o700, "controlled parent is not setgid");
        }
        let first = temp_dir_in(base.as_ref(), "batch244-unique");
        let second = temp_dir_in(base.as_ref(), "batch244-unique");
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
            assert_eq!(mode & 0o7777, 0o700, "temp dir is private from creation");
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
        // Batch 279: the inherited-setgid branch itself,
        // explicit — under a setgid parent the child
        // stands 02700 with group/other still shut out.
        // Batch 280 (Dot PR #297 P3): this leg must not
        // skip silently. The controlled parent is
        // process-owned, so on Linux the setgid setup
        // must read back exactly 02700 and the leg must
        // run — a setup regression asking for 0700
        // instead fails here rather than passing with
        // every child assertion skipped. Only non-Linux
        // Unix may skip, and then explicitly by name,
        // where the kernel refuses the setgid bit
        // itself (parent group is not one of this
        // process's groups).
        // Batch 281 (Dot PR #298 P3): process-owned is
        // not process-group-owned. A setgid TMPDIR whose
        // group is outside this process's groups makes
        // the base inherit that foreign group; clearing
        // setgid does not change the group, so re-applying
        // 02700 is silently stripped to 0700 and the
        // Linux assert below false-reds though the guard
        // is correct. Chgrp the controlled parent to this
        // process's egid first and verify the group
        // stands there — the fixture's group membership
        // is then proven independent of the ambient
        // TMPDIR, and a 0700 read-back afterwards is a
        // real setup regression, not ambient noise.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
            let egid = unsafe { libc::getegid() };
            let c_base = std::ffi::CString::new(base.as_ref().as_os_str().as_bytes())
                .expect("controlled parent path has no NUL");
            assert_eq!(
                unsafe { libc::chown(c_base.as_ptr(), libc::uid_t::MAX, egid) },
                0,
                "chgrp controlled parent to process egid: {}",
                std::io::Error::last_os_error()
            );
            assert_eq!(
                std::fs::metadata(base.as_ref())
                    .expect("controlled parent metadata")
                    .gid(),
                egid,
                "controlled parent group is the process egid"
            );
            std::fs::set_permissions(base.as_ref(), std::fs::Permissions::from_mode(0o2700))
                .expect("make controlled parent setgid");
            let parent_mode = std::fs::metadata(base.as_ref())
                .expect("setgid parent metadata")
                .permissions()
                .mode();
            #[cfg(target_os = "linux")]
            assert_eq!(
                parent_mode & 0o7777,
                0o2700,
                "setgid setup must stand exactly 02700 on the process-owned parent"
            );
            let mut leg_ran = false;
            if parent_mode & 0o2000 != 0 {
                leg_ran = true;
                let child = temp_dir_in(base.as_ref(), "batch279-setgid");
                let mode = std::fs::metadata(child.as_ref())
                    .expect("setgid child metadata")
                    .permissions()
                    .mode();
                assert_eq!(
                    mode & 0o7777,
                    0o2700,
                    "setgid parent is inherited, nothing else is"
                );
                assert_eq!(mode & 0o077, 0, "group/other have no access");
            }
            #[cfg(target_os = "linux")]
            assert!(leg_ran, "inherited-setgid leg must run on Linux");
            #[cfg(not(target_os = "linux"))]
            if !leg_ran {
                eprintln!(
                    "skipping inherited-setgid leg: kernel refused the setgid bit on the controlled parent (mode {:o})",
                    parent_mode & 0o7777
                );
            }
        }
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

    /// Dot PR #263 P3: a metadata failure on the held
    /// handle must fail creation, not arm a guard without
    /// identity whose drop deletes by pathname alone.
    #[cfg(unix)]
    #[test]
    fn temp_dir_metadata_failure_never_arms_pathname_only_guard() {
        let base = temp_dir("batch246-base");
        let path = base.join("created");
        std::fs::create_dir(&path).expect("create candidate dir");
        let handle = std::fs::File::open(&path).expect("open candidate dir");
        let error = arm_guard(
            path.clone(),
            handle,
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected metadata failure",
            )),
        )
        .expect_err("metadata failure refuses the guard");
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(
            !path.exists(),
            "refused creation removes the still-empty directory"
        );
        // The success path records the identity: a guard
        // armed from real metadata still cleans up its own
        // directory on drop.
        let path = base.join("armed");
        std::fs::create_dir(&path).expect("create armed dir");
        std::fs::write(path.join("owned"), b"owned").expect("write owned fixture");
        let handle = std::fs::File::open(&path).expect("open armed dir");
        let metadata = handle.metadata();
        let guard = arm_guard(path.clone(), handle, metadata).expect("real metadata arms guard");
        assert!(guard.identity.is_some(), "identity recorded on Unix");
        drop(guard);
        assert!(!path.exists(), "armed guard removes its directory");
    }

    /// Batch 253: dictionary tests chmod their owned
    /// directory read-only mid-test. Drop (and the
    /// consuming `remove`) must still clean it up —
    /// without restoring owner write, removing the
    /// contents fails and the directory leaks.
    #[cfg(unix)]
    #[test]
    fn temp_dir_drop_and_remove_clean_up_readonly_owned_directory() {
        use std::os::unix::fs::PermissionsExt as _;
        for consume in [false, true] {
            let guard = temp_dir("batch253-readonly");
            std::fs::write(guard.join("owned"), b"owned").expect("write owned fixture");
            let path = guard.as_ref().to_path_buf();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o555))
                .expect("chmod owned dir read-only");
            if consume {
                guard.remove().expect("remove readonly owned dir");
            } else {
                drop(guard);
            }
            assert!(
                !path.exists(),
                "readonly owned dir cleaned up (consume={consume})"
            );
        }
    }

    /// Dot PR #271 P3: consuming `remove` used to wrap
    /// the guard in `ManuallyDrop`, leaking the pathname
    /// allocation and releasing the identity pin before
    /// cleanup. It now disarms and drops normally: the
    /// success path removes the owned directory with its
    /// contents, and the identity-mismatch path deletes
    /// nothing and reports NotFound.
    #[cfg(unix)]
    #[test]
    fn temp_dir_remove_disarms_instead_of_leaking_guard() {
        let guard = temp_dir("batch254-remove");
        std::fs::write(guard.join("owned"), b"owned").expect("write owned fixture");
        let path = guard.as_ref().to_path_buf();
        guard.remove().expect("remove owned dir");
        assert!(!path.exists(), "remove deletes dir and contents");

        let guard = temp_dir("batch254-remove-replacement");
        let path = guard.as_ref().to_path_buf();
        std::fs::remove_dir_all(&path).expect("remove owned dir");
        std::fs::create_dir(&path).expect("plant replacement");
        std::fs::write(path.join("sentinel"), b"keep").expect("write sentinel");
        let error = guard
            .remove()
            .expect_err("identity mismatch refuses removal");
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(
            std::fs::read(path.join("sentinel")).expect("replacement survives remove"),
            b"keep",
            "replacement directory untouched"
        );
        std::fs::remove_dir_all(&path).expect("clean replacement");
    }
}

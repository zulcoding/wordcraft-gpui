//! Batch 42 tests: preferences persistence
//! through the bridge API the shell uses.
//! The whole engine record round-trips
//! exactly through a temporary file (never
//! the user's real config), a simulated
//! restart brings a custom AutoCorrect entry
//! back, corrupt / oversized / unreadable
//! files fall back to defaults with the
//! reason named and the file untouched, a
//! failed save says so and leaves no torn
//! file, a file that turns unusable after
//! launch is protected at save-commit time
//! and preserved byte for byte while a
//! usable concurrent record resolves
//! last-writer-wins, non-regular targets
//! (FIFO, socket, directory, device) refuse
//! at once instead of hanging, a link to a
//! regular file saves through with the link
//! standing while a dangling link stands
//! untouched, hostile saved lists are
//! cleaned by the engine's own rule,
//! unknown or newer content — top-level,
//! nested in known objects, or a damaged
//! sub-value the session did not touch —
//! survives a save while an unrecognized
//! object and a change that would replace
//! an unreadable value refuse with the
//! standing bytes preserved, and loading
//! or restoring books no dirty flag,
//! content revision, or undo step.

use super::*;

/// A fresh temporary folder per test, removed
/// on drop — tests never touch real config.
struct TempDir(super::test_support::TestTempDir);

impl TempDir {
    fn new(name: &str) -> Self {
        TempDir(super::test_support::temp_dir(&format!("prefs-{name}")))
    }

    fn preferences(&self) -> PathBuf {
        self.0.join("wordcraft-gpui").join("preferences.json")
    }
}

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b42".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

#[test]
fn whole_record_round_trips_exactly() {
    let dir = TempDir::new("round-trip");
    let path = dir.preferences();
    let mut v = view("Body text");
    // AutoCorrect: an option off, a custom
    // entry, a deleted built-in entry, and
    // both exception kinds.
    v.set_autocorrect_option(AutoCorrectOption::SmartQuotes, false)
        .unwrap();
    v.add_autocorrect_entry("wc", "WordCraft").unwrap();
    let teh = v
        .autocorrect_state()
        .unwrap()
        .entries
        .into_iter()
        .find(|row| row.from == "teh")
        .unwrap();
    v.delete_autocorrect_entry(&teh).unwrap();
    v.add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, "dept.")
        .unwrap();
    v.add_autocorrect_exception(AutoCorrectExceptionKind::InitialCaps, "IDsX")
        .unwrap();
    // Other preferences standing in the record
    // ride along whole, even though no panel
    // claims to save them yet.
    v.session.prefs.count_notes = false;
    v.session.prefs.print_markup = true;
    v.session.prefs.typing_replaces_selection = false;
    v.session.prefs.region = Some("id-ID".into());
    let snapshot = v.preferences_snapshot();

    // The parent folder does not stand yet:
    // saving creates it.
    save_preferences(&path, &snapshot).unwrap();
    assert!(path.exists(), "preferences file created");
    // No temporary file stands beside it.
    let beside: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(beside.len(), 1, "only the preferences file: {beside:?}");

    let PreferencesLoad::Loaded(loaded) = load_preferences(&path) else {
        panic!("saved preferences load back");
    };
    assert_eq!(loaded, snapshot, "whole record round-trips exactly");
    assert!(!loaded.autocorrect.smart_quotes);
    assert_eq!(
        loaded.autocorrect.entries,
        [("wc".to_string(), "WordCraft".to_string())]
    );
    assert_eq!(loaded.autocorrect.removed, ["teh"]);
    assert_eq!(loaded.autocorrect.exceptions, ["dept."]);
    assert_eq!(loaded.autocorrect.initial_caps_exceptions, ["IDsX"]);
    assert!(!loaded.count_notes && loaded.print_markup);
    assert_eq!(loaded.region.as_deref(), Some("id-ID"));
}

#[test]
fn long_preferences_name_still_saves() {
    // Batch 275: the tmp name must not grow
    // with the target basename, or a
    // preferences name at the 255-byte
    // component limit (reachable through
    // the WC_PREFERENCES override) stops
    // saving with ENAMETOOLONG — the same
    // failure batch 260 closed for the
    // document tmp.
    let dir = TempDir::new("long-name");
    let path = dir.0.join(format!("{}.json", "p".repeat(245)));
    assert_eq!(path.file_name().unwrap().len(), 250);
    let snapshot = view("Body text").preferences_snapshot();
    save_preferences(&path, &snapshot).unwrap();
    let PreferencesLoad::Loaded(loaded) = load_preferences(&path) else {
        panic!("saved preferences load back");
    };
    assert_eq!(loaded, snapshot, "whole record round-trips exactly");
    let beside: Vec<_> = std::fs::read_dir(&*dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(beside.len(), 1, "only the preferences file: {beside:?}");
}

#[cfg(unix)]
#[test]
fn fresh_config_creation_installs_private_modes() {
    // Batch 276 (Dot #293 P3): the
    // long-name leg above proves the
    // record round-trips, not the mode
    // it lands with. If the caller in
    // `write_preferences_temp` regressed
    // from `Some(0o600)` to the
    // default-mode wrapper, a fresh
    // save would install 0644 under
    // umask 022 and every round-trip
    // test would still pass. Run the
    // save in a child copy of this test
    // binary with its umask pinned to
    // 022 — never the runner's global
    // umask — and hold the installed
    // file to exactly 0600. A plain
    // probe file created in the same
    // child must land 0644, so a child
    // whose umask silently stayed
    // private fails instead of passing
    // vacuously.
    //
    // Batch 328: the same child now
    // starts with the config folder
    // absent too. The folder the save
    // creates must stand 0700, and a
    // custom dictionary wired into a
    // second absent folder must land
    // folder 0700 / file 0600 — both
    // used to take the umask default
    // (0755 / 0644) beside the private
    // preferences file. A folder or
    // dictionary file that already
    // stands keeps its mode exactly:
    // creation is private, standing
    // arrangements are never chmodded.
    use std::os::unix::fs::PermissionsExt;
    const TEST: &str = "doc_view::preferences_tests::fresh_config_creation_installs_private_modes";
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        // Batch 277 (Dot #294 P3): mask
        // in the special bits too, so a
        // file ending 04600 (setuid) or
        // 02644 fails the exact-mode
        // assertions below instead of
        // passing as plain 0600/0644.
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }
    if std::env::var_os("WC_PREFS_MODE_CHILD").is_some() {
        let path = PathBuf::from(std::env::var_os("WC_PREFS_MODE_PATH").unwrap());
        // Pin the child's umask before
        // anything is created; the probe
        // below proves it took.
        unsafe { libc::umask(0o022) };
        let root = path.parent().unwrap().parent().unwrap().to_path_buf();
        let probe = root.join("umask-probe");
        std::fs::write(&probe, b"probe").unwrap();
        assert_eq!(
            mode_of(&probe),
            0o644,
            "probe proves the child umask stands permissive"
        );
        assert!(
            !path.parent().unwrap().exists(),
            "config folder starts absent, so the save creates it"
        );
        save_preferences(&path, &Preferences::default()).unwrap();
        assert_eq!(
            mode_of(path.parent().unwrap()),
            0o700,
            "fresh config folder stands private under umask 022"
        );
        assert_eq!(
            mode_of(&path),
            0o600,
            "fresh preferences install private under umask 022"
        );
        // The custom dictionary beside the
        // preferences: absent folder and
        // file both land private.
        let dict = root.join("dict-config").join("custom-dictionary.txt");
        assert!(
            !dict.parent().unwrap().exists(),
            "dictionary folder starts absent, so wiring creates it"
        );
        view("A word.").wire_custom_dictionary(&dict).unwrap();
        assert_eq!(
            mode_of(dict.parent().unwrap()),
            0o700,
            "fresh dictionary folder stands private under umask 022"
        );
        assert_eq!(
            mode_of(&dict),
            0o600,
            "fresh dictionary file stands private under umask 022"
        );
        // A standing dictionary in a
        // standing folder keeps both modes
        // and its bytes exactly.
        let standing = root.join("standing").join("custom-dictionary.txt");
        std::fs::create_dir(standing.parent().unwrap()).unwrap();
        std::fs::write(&standing, b"sentinelword\n").unwrap();
        std::fs::set_permissions(
            standing.parent().unwrap(),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        std::fs::set_permissions(&standing, std::fs::Permissions::from_mode(0o644)).unwrap();
        view("A word.").wire_custom_dictionary(&standing).unwrap();
        assert_eq!(
            mode_of(standing.parent().unwrap()),
            0o755,
            "standing dictionary folder is never chmodded"
        );
        assert_eq!(
            mode_of(&standing),
            0o644,
            "standing dictionary file keeps its mode"
        );
        assert_eq!(
            std::fs::read(&standing).unwrap(),
            b"sentinelword\n",
            "standing dictionary bytes stand exact"
        );
        // Batch 329 (Dot #346 P3): both
        // fresh paths above miss only one
        // folder, so a creation path
        // that privates just the final
        // folder while intermediates
        // take the umask default still
        // passes. Nest each two absent
        // components under a standing
        // ancestor: every folder the app
        // creates must stand 0700, and
        // the standing ancestor keeps
        // its mode exactly.
        for (label, nested, is_dictionary) in [
            (
                "preferences",
                root.join("nested-prefs-ancestor")
                    .join("created-a")
                    .join("created-b")
                    .join("preferences.json"),
                false,
            ),
            (
                "dictionary",
                root.join("nested-dict-ancestor")
                    .join("created-a")
                    .join("created-b")
                    .join("custom-dictionary.txt"),
                true,
            ),
        ] {
            let ancestor = nested
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .to_path_buf();
            std::fs::create_dir(&ancestor).unwrap();
            std::fs::set_permissions(&ancestor, std::fs::Permissions::from_mode(0o755)).unwrap();
            let created_a = ancestor.join("created-a");
            let created_b = created_a.join("created-b");
            assert!(
                !created_a.exists() && !created_b.exists(),
                "both nested {label} folders start absent"
            );
            if is_dictionary {
                view("A word.").wire_custom_dictionary(&nested).unwrap();
            } else {
                save_preferences(&nested, &Preferences::default()).unwrap();
            }
            assert_eq!(
                mode_of(&created_a),
                0o700,
                "intermediate nested {label} folder stands private"
            );
            assert_eq!(
                mode_of(&created_b),
                0o700,
                "final nested {label} folder stands private"
            );
            assert_eq!(
                mode_of(&nested),
                0o600,
                "nested {label} file stands private"
            );
            assert_eq!(
                mode_of(&ancestor),
                0o755,
                "standing nested {label} ancestor is never chmodded"
            );
        }
        // Batch 356: a standing file
        // the caller does not claim —
        // an override the user named,
        // shared 0644 here — keeps its
        // exact mode through a save;
        // only the app-owned default
        // republishes private. Plain
        // `save_preferences` claims no
        // file ownership, exactly as it
        // claims no folder ownership
        // (batch 349).
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(
            path.parent().unwrap(),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        // Batch 277 (Dot #294 P3): read
        // the widened mode back before
        // the second save, so deleting
        // the widening step above fails
        // here instead of letting the
        // tightening leg pass on a file
        // that never stood widened.
        assert_eq!(
            mode_of(&path),
            0o644,
            "standing preferences stand widened before the re-save"
        );
        assert_eq!(
            mode_of(path.parent().unwrap()),
            0o755,
            "standing app folder stands widened before the re-save"
        );
        save_preferences(&path, &Preferences::default()).unwrap();
        assert_eq!(
            mode_of(&path),
            0o644,
            "unclaimed standing preferences keep their mode through a save"
        );
        save_preferences_provenance(&path, &Preferences::default(), false, true).unwrap();
        assert_eq!(
            mode_of(&path),
            0o600,
            "app-owned re-save tightens a widened preferences file"
        );
        // The same preservation through
        // a link: the target's standing
        // mode stands, the link stands.
        let linked_target = root.join("linked-preferences.json");
        std::fs::write(&linked_target, "{}").unwrap();
        std::fs::set_permissions(&linked_target, std::fs::Permissions::from_mode(0o640)).unwrap();
        let linked = root.join("preferences-link.json");
        std::os::unix::fs::symlink(&linked_target, &linked).unwrap();
        save_preferences(&linked, &Preferences::default()).unwrap();
        assert_eq!(
            mode_of(&linked_target),
            0o640,
            "linked override target keeps its standing mode"
        );
        assert!(
            std::fs::symlink_metadata(&linked)
                .unwrap()
                .file_type()
                .is_symlink(),
            "preferences link stands through the save"
        );
        // Batch 356 round 2 (Dot PR
        // #375 P2): mode alone is not
        // the sharing — a fresh inode
        // under another group keeps
        // 0640 yet revokes the
        // collaborating group's read.
        // When this process belongs to
        // a second group, stand the
        // override file under it (the
        // tmp would otherwise take the
        // effective group) and pin the
        // group, not just the mode,
        // through the save.
        {
            use std::os::unix::fs::MetadataExt;
            let egid = unsafe { libc::getegid() };
            let alternate = std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|status| {
                    status
                        .lines()
                        .find(|line| line.starts_with("Groups:"))
                        .map(|line| {
                            line["Groups:".len()..]
                                .split_whitespace()
                                .filter_map(|g| g.parse::<u32>().ok())
                                .collect::<Vec<_>>()
                        })
                })
                .and_then(|groups| groups.into_iter().find(|g| *g != egid));
            let grouped = root.join("grouped-preferences.json");
            std::fs::write(&grouped, "{}").unwrap();
            std::fs::set_permissions(&grouped, std::fs::Permissions::from_mode(0o640)).unwrap();
            // Batch 357 (Dot PR #375
            // P3): name the branch that
            // ran, so the log shows
            // whether this leg proved a
            // differing group or only
            // same-group equality; the
            // differing-group and
            // failure legs are pinned
            // deterministically in
            // `standing_owner_group_applied_before_mode_and_failure_refuses`.
            if let Some(gid) = alternate {
                println!("WC_PREFS_GID_BRANCH alternate-group");
                let c_path =
                    std::ffi::CString::new(grouped.as_os_str().as_encoded_bytes()).unwrap();
                let rc = unsafe { libc::chown(c_path.as_ptr(), !0, gid) };
                assert_eq!(rc, 0, "fixture stands under the alternate group");
                assert_eq!(
                    std::fs::metadata(&grouped).unwrap().gid(),
                    gid,
                    "grouped fixture group read back before the save"
                );
            } else {
                println!("WC_PREFS_GID_BRANCH same-group");
            }
            let standing_gid = std::fs::metadata(&grouped).unwrap().gid();
            let standing_uid = std::fs::metadata(&grouped).unwrap().uid();
            save_preferences(&grouped, &Preferences::default()).unwrap();
            assert_eq!(
                std::fs::metadata(&grouped).unwrap().uid(),
                standing_uid,
                "override save keeps the standing owner"
            );
            assert_eq!(
                std::fs::metadata(&grouped).unwrap().gid(),
                standing_gid,
                "override save keeps the standing group owner"
            );
            assert_eq!(
                mode_of(&grouped),
                0o640,
                "grouped override keeps its standing mode"
            );
        }
        // Batch 349: plain
        // `save_preferences` claims no
        // folder ownership — provenance
        // comes from the resolver (Dot
        // PR #368 R1) — so even this
        // app-named folder stands as the
        // caller left it here. The
        // resolver-derived default path
        // tightening is pinned in the
        // shell entrypoint test.
        assert_eq!(
            mode_of(path.parent().unwrap()),
            0o755,
            "unclaimed folder is never chmodded"
        );
        use std::io::Write;
        println!("\nWC_PREFS_MODE_CHILD_DONE {TEST}");
        std::io::stdout().flush().unwrap();
        return;
    }
    let dir = TempDir::new("private-mode");
    let path = dir.preferences();
    // Neither the config folder nor
    // the preferences file stands yet —
    // the child's save is the fresh
    // install under test, folder
    // included (batch 328). Its probe
    // lands in the temp root beside
    // the absent folder.
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(TEST)
        .arg("--exact")
        .arg("--nocapture")
        .env("WC_PREFS_MODE_CHILD", "1")
        .env("WC_PREFS_MODE_PATH", &path)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match child.try_wait().unwrap() {
            Some(status) => {
                // Child output is a few
                // harness lines plus the
                // sentinel, far below the
                // pipe buffer, so reading
                // after exit cannot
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
                    "mode child {TEST} failed: {status}; stdout:\n{out}"
                );
                assert!(
                    out.contains(&format!("WC_PREFS_MODE_CHILD_DONE {TEST}")),
                    "mode child {TEST} exited without its body \
                     completion sentinel; stdout:\n{out}"
                );
                assert!(
                    out.contains("1 passed; 0 failed"),
                    "mode child {TEST} did not report exactly \
                     one passed test; stdout:\n{out}"
                );
                // Batch 357: the gid leg
                // names its branch (see
                // the child), so a run
                // that only proved
                // same-group equality
                // cannot read as a
                // differing-group proof.
                // Batch 361: surface the
                // selected branch in the
                // hosted log, not just
                // assert it existed.
                super::test_support::record_gid_branch("WC_PREFS_GID_BRANCH", &out);
                break;
            }
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("mode child {TEST} hung past the deadline");
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    // The parent re-checks what the
    // child installed in the
    // parent-owned directory, so the
    // proof does not rest on the
    // child's word alone.
    assert_eq!(mode_of(&path), 0o600, "installed preferences stand private");
    let root = path.parent().unwrap().parent().unwrap();
    assert_eq!(
        mode_of(&root.join("umask-probe")),
        0o644,
        "probe stands at the permissive-umask mode"
    );
    let dict = root.join("dict-config").join("custom-dictionary.txt");
    assert_eq!(
        mode_of(dict.parent().unwrap()),
        0o700,
        "installed dictionary folder stands private"
    );
    assert_eq!(
        mode_of(&dict),
        0o600,
        "installed dictionary file stands private"
    );
    let mut beside: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    beside.sort();
    assert_eq!(
        beside,
        ["preferences.json"],
        "only the preferences file stands in the config folder"
    );
}

#[cfg(unix)]
#[test]
fn standing_owner_group_applied_before_mode_and_failure_refuses() {
    // Batch 357 (Dot PR #375 P3): the
    // grouped leg in
    // `fresh_config_creation_installs_private_modes`
    // only stands a differing group
    // when the process belongs to a
    // second one; otherwise deleting
    // the fchown still passes, because
    // file and tmp already share a
    // group. Pin the production helper
    // deterministically through its
    // chown seam: a standing gid that
    // differs by construction must be
    // applied exactly once, while the
    // tmp still stands private 0600 —
    // group before mode, so the bytes
    // never stand wider under another
    // group — and a chown failure must
    // refuse with the mode never
    // widened, which is what keeps the
    // caller from reaching the rename.
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = TempDir::new("standing-group");
    let path = dir.0.join("preferences.json");
    let mode_of = |file: &std::fs::File| file.metadata().unwrap().permissions().mode() & 0o7777;
    let fresh_tmp = |name: &str| {
        let tmp = dir.0.join(name);
        std::fs::write(&tmp, b"{}").unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::File::open(&tmp).unwrap()
    };

    // Differing group: applied once,
    // with the standing gid, before
    // the mode widens to 0640.
    let tmp = fresh_tmp("tmp-differing");
    let tmp_uid = tmp.metadata().unwrap().uid();
    let standing_uid = if tmp_uid == u32::MAX {
        tmp_uid - 1
    } else {
        tmp_uid + 1
    };
    assert_ne!(
        standing_uid, tmp_uid,
        "standing uid differs by construction"
    );
    let tmp_gid = tmp.metadata().unwrap().gid();
    let standing_gid = if tmp_gid == u32::MAX {
        tmp_gid - 1
    } else {
        tmp_gid + 1
    };
    assert_ne!(
        standing_gid, tmp_gid,
        "standing gid differs by construction"
    );
    let calls = std::cell::RefCell::new(Vec::new());
    apply_standing_owner_group_and_mode_with(
        &path,
        &tmp,
        standing_uid,
        standing_gid,
        0o640,
        |file, uid, gid| {
            calls.borrow_mut().push((uid, gid, mode_of(file)));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        *calls.borrow(),
        [(standing_uid, standing_gid, 0o600)],
        "standing owner and group applied exactly once, while the tmp still stands private"
    );
    assert_eq!(
        mode_of(&tmp),
        0o640,
        "standing mode applied after the group"
    );

    // Failure: refuses, names the
    // group, and the mode is never
    // widened — no publish under
    // another group.
    let tmp = fresh_tmp("tmp-failure");
    let calls = std::cell::Cell::new(0);
    let err = apply_standing_owner_group_and_mode_with(
        &path,
        &tmp,
        standing_uid,
        standing_gid,
        0o640,
        |_, uid, gid| {
            assert_eq!(uid, standing_uid, "failure leg chowns the standing uid");
            assert_eq!(gid, standing_gid, "failure leg chowns the standing gid");
            calls.set(calls.get() + 1);
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        },
    )
    .unwrap_err();
    assert!(
        err.contains("cannot keep its owner and group") && err.contains("nothing was overwritten"),
        "group failure refuses before replace: {err}"
    );
    assert_eq!(calls.get(), 1, "group attempted exactly once");
    assert_eq!(
        mode_of(&tmp),
        0o600,
        "mode never widened when the group cannot be kept"
    );

    // Same group: no chown at all,
    // mode still applied.
    let tmp = fresh_tmp("tmp-same");
    let same_uid = tmp.metadata().unwrap().uid();
    let same_gid = tmp.metadata().unwrap().gid();
    apply_standing_owner_group_and_mode_with(&path, &tmp, same_uid, same_gid, 0o640, |_, _, _| {
        panic!("same-owner/group tmp must not be chowned")
    })
    .unwrap();
    assert_eq!(mode_of(&tmp), 0o640, "same-group standing mode applied");
}

#[cfg(target_os = "linux")]
#[test]
fn override_preferences_acl_stands_through_save() {
    // Batch 364: the override record
    // keeps its mode and group
    // (batch 356); its named ACL
    // entries stand too instead of
    // vanishing with the replaced
    // inode.
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("prefs-acl");
    let path = dir.0.join("shared-preferences.json");
    std::fs::write(&path, "{}").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let acl = super::test_support::set_named_user_acl(&path);
    super::test_support::set_user_xattr(&path, b"user.wordcraft_tag\0", b"shared");
    save_preferences(&path, &Preferences::default()).unwrap();
    assert_eq!(
        super::test_support::user_xattr_of(&path, c"user.wordcraft_tag"),
        Some(b"shared".to_vec()),
        "user xattr stands across the preferences save"
    );
    assert_eq!(
        super::test_support::acl_of(&path),
        Some(acl),
        "named ACL entries stand across the preferences save"
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
        0o640,
        "mode stands with the ACL"
    );
}

#[test]
fn simulated_restart_restores_entry_without_dirtying() {
    let dir = TempDir::new("restart");
    let path = dir.preferences();
    // First run: add an entry and switch an
    // option off, then save as the shell does
    // after the act.
    let mut first = view("Body text");
    first.add_autocorrect_entry("wc", "WordCraft").unwrap();
    first
        .set_autocorrect_option(AutoCorrectOption::BoldItalic, true)
        .unwrap();
    save_preferences(&path, &first.preferences_snapshot()).unwrap();
    drop(first);

    // Restart: a fresh document, preferences
    // loaded once and restored before it is
    // shown. The entry and the option stand,
    // and restoring books nothing.
    let mut second = view("Body text");
    let revision = second.content_revision();
    let PreferencesLoad::Loaded(prefs) = load_preferences(&path) else {
        panic!("preferences load on restart");
    };
    second.restore_preferences(prefs);
    let state = second.autocorrect_state().unwrap();
    assert!(state.is_on(AutoCorrectOption::BoldItalic));
    assert!(
        state
            .entries
            .iter()
            .any(|row| row.from == "wc" && row.to == "WordCraft" && !row.built_in),
        "custom entry survives restart: {state:?}"
    );
    assert_eq!(
        second.content_revision(),
        revision,
        "load moves no revision"
    );
    assert!(!second.dirty(), "load dirties nothing");
    assert!(!second.can_undo(), "load books no undo step");
    // And the restored entry actually corrects
    // as typed in the new session.
    for c in "wc ".chars() {
        second.insert_text(&c.to_string()).unwrap();
    }
    assert!(
        second
            .session
            .doc
            .plain_text(StoryRef::Body)
            .starts_with("WordCraft "),
        "restored entry fires: {:?}",
        second.session.doc.plain_text(StoryRef::Body)
    );
}

#[test]
fn missing_and_empty_files_are_defaults_and_create_nothing() {
    let dir = TempDir::new("missing");
    let path = dir.preferences();
    assert_eq!(
        load_preferences(&path),
        PreferencesLoad::Missing(Preferences::default())
    );
    assert!(!path.exists(), "loading creates no file");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "  \n").unwrap();
    assert_eq!(
        load_preferences(&path),
        PreferencesLoad::Missing(Preferences::default()),
        "an empty file is a first run, not damage"
    );
}

#[test]
fn corrupt_file_falls_back_named_and_untouched() {
    let dir = TempDir::new("corrupt");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{not json").unwrap();
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("corrupt preferences are unusable, not a crash or a guess");
    };
    assert!(reason.contains("damaged"), "{reason}");
    assert!(reason.contains("preferences.json"), "{reason}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{not json",
        "loading leaves the damaged file standing for repair"
    );
    // A JSON value that is not a preferences
    // record is damage too, never defaults
    // dressed as a load.
    std::fs::write(&path, "[1, 2, 3]").unwrap();
    assert!(matches!(
        load_preferences(&path),
        PreferencesLoad::Unusable(_)
    ));
}

#[test]
fn oversized_and_unreadable_files_fall_back_named() {
    let dir = TempDir::new("oversized");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_PREFERENCES_BYTES + 1).unwrap();
    drop(file);
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("oversized preferences are refused, not parsed");
    };
    assert!(reason.contains("larger than"), "{reason}");

    // A directory where the file should stand
    // is not a regular file and is refused as
    // such, never read.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("a directory is unusable as preferences");
    };
    assert!(reason.contains("is a directory"), "{reason}");
    assert!(reason.contains("will not be overwritten"), "{reason}");
}

#[test]
fn save_failure_is_honest_and_leaves_no_torn_file() {
    let dir = TempDir::new("save-failure");
    // The parent folder's place is taken by a
    // file: creating it must fail, named.
    let blocker = dir.0.join("blocker");
    std::fs::write(&blocker, "not a folder").unwrap();
    let path = blocker.join("preferences.json");
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("cannot be created"), "{err}");
    assert!(!path.exists(), "nothing claimed saved stands");

    // A directory at the target: refused as
    // non-regular before anything is written,
    // no temporary file stands beside it, and
    // the directory stands untouched.
    let target = dir.0.join("preferences.json");
    std::fs::create_dir_all(&target).unwrap();
    let err = save_preferences(&target, &Preferences::default()).unwrap_err();
    assert!(err.contains("is a directory"), "{err}");
    assert!(err.contains("nothing was written"), "{err}");
    assert!(target.is_dir(), "standing target untouched");
    let beside: Vec<_> = std::fs::read_dir(&*dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        beside.iter().all(|name| !name.contains(".tmp-")),
        "no temporary file left: {beside:?}"
    );
}

#[test]
fn hostile_saved_lists_are_cleaned_on_load_and_restore() {
    let dir = TempDir::new("cleaned");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Duplicates, an empty entry, an overlong
    // replacement, and a newline in a word:
    // the engine's cleaned() rule drops them.
    let overlong = "x".repeat(2001);
    std::fs::write(
        &path,
        format!(
            r#"{{"autocorrect":{{"entries":[["wc","WordCraft"],["wc","Again"],["","empty"],["big","{overlong}"]],"exceptions":["dept.","dept.","bad\nword"],"initialCapsExceptions":["IDsX","IDsX"]}}}}"#
        ),
    )
    .unwrap();
    let PreferencesLoad::Loaded(prefs) = load_preferences(&path) else {
        panic!("a record with damaged lists still loads, cleaned");
    };
    assert_eq!(
        prefs.autocorrect.entries,
        [("wc".to_string(), "WordCraft".to_string())]
    );
    assert_eq!(prefs.autocorrect.exceptions, ["dept."]);
    assert_eq!(prefs.autocorrect.initial_caps_exceptions, ["IDsX"]);

    // Restoring a record that never came
    // through the loader cleans it the same
    // way, and books nothing.
    let mut v = view("Body text");
    let revision = v.content_revision();
    let mut raw = Preferences::default();
    raw.autocorrect.entries = vec![
        ("wc".into(), "WordCraft".into()),
        ("wc".into(), "Again".into()),
    ];
    v.restore_preferences(raw);
    assert_eq!(
        v.preferences_snapshot().autocorrect.entries,
        [("wc".to_string(), "WordCraft".to_string())]
    );
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty() && !v.can_undo());
}

#[test]
fn save_refuses_a_record_it_could_not_read_back() {
    let dir = TempDir::new("too-big-to-save");
    let path = dir.preferences();
    // Thousands of maximum-size replacements
    // pass the read cap once written: the
    // save refuses before touching the file,
    // so a standing record is never replaced
    // by one the next run would reject.
    let mut prefs = Preferences::default();
    prefs.autocorrect.entries = (0..4500)
        .map(|i| (format!("w{i}"), "é".repeat(2000)))
        .collect();
    let err = save_preferences(&path, &prefs).unwrap_err();
    assert!(err.contains("larger than"), "{err}");
    assert!(!path.exists(), "nothing was written");
}

/// No temporary save file stands beside
/// `path` after a refused or finished save.
fn assert_no_tmp_beside(path: &Path) {
    let beside: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        beside.iter().all(|name| !name.contains(".tmp-")),
        "no temporary file left: {beside:?}"
    );
}

#[test]
fn unusable_file_appearing_after_launch_is_never_overwritten() {
    let dir = TempDir::new("appears-unusable");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Startup: nothing stands, defaults, and
    // saving stands active.
    assert_eq!(
        load_preferences(&path),
        PreferencesLoad::Missing(Preferences::default())
    );
    let mut prefs = Preferences::default();
    prefs.autocorrect.entries = vec![("wc".into(), "WordCraft".into())];

    // A damaged file appears after launch (a
    // sync tool, a restore, an editor): the
    // save must refuse at commit time and
    // preserve the standing bytes exactly,
    // not replace them with the session.
    std::fs::write(&path, "{damaged after launch").unwrap();
    let err = save_preferences(&path, &prefs).unwrap_err();
    assert!(err.contains("damaged"), "{err}");
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{damaged after launch",
        "standing bytes preserved for repair"
    );
    assert_no_tmp_beside(&path);

    // The same protection for a file that
    // turns oversized after launch.
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_PREFERENCES_BYTES + 1).unwrap();
    drop(file);
    let err = save_preferences(&path, &prefs).unwrap_err();
    assert!(err.contains("larger than"), "{err}");
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        MAX_PREFERENCES_BYTES + 1,
        "oversized file preserved"
    );
    assert_no_tmp_beside(&path);

    // Explicit recovery: remove the unusable
    // file and the next save stands — no
    // restart is owed.
    std::fs::remove_file(&path).unwrap();
    save_preferences(&path, &prefs).unwrap();
    let PreferencesLoad::Loaded(standing) = load_preferences(&path) else {
        panic!("save after recovery stands");
    };
    assert_eq!(standing.autocorrect.entries, prefs.autocorrect.entries);

    // A valid file at startup that another
    // writer then replaces with a damaged one
    // is protected the same way.
    std::fs::write(&path, "not json either").unwrap();
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json either");
}

#[test]
fn usable_concurrent_record_resolves_last_writer_wins() {
    let dir = TempDir::new("concurrent-valid");
    let path = dir.preferences();
    // One writer's usable record stands…
    let mut other = Preferences::default();
    other.autocorrect.entries = vec![("btw".into(), "by the way".into())];
    save_preferences(&path, &other).unwrap();
    // …and this session's save replaces it
    // whole: last writer wins, never torn,
    // never merged. An empty file standing
    // there is a first run and saves over
    // the same way.
    let mut ours = Preferences::default();
    ours.autocorrect.entries = vec![("wc".into(), "WordCraft".into())];
    save_preferences(&path, &ours).unwrap();
    let PreferencesLoad::Loaded(standing) = load_preferences(&path) else {
        panic!("last writer's record stands");
    };
    assert_eq!(standing.autocorrect.entries, ours.autocorrect.entries);
    std::fs::write(&path, " \n").unwrap();
    save_preferences(&path, &other).unwrap();
    let PreferencesLoad::Loaded(standing) = load_preferences(&path) else {
        panic!("save over an empty file stands");
    };
    assert_eq!(standing.autocorrect.entries, other.autocorrect.entries);
}

#[cfg(unix)]
#[test]
fn non_regular_targets_refuse_at_once_and_stand() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::FileTypeExt;
    let dir = TempDir::new("non-regular");
    std::fs::create_dir_all(&*dir.0).unwrap();

    // A FIFO where the file should stand:
    // loading must refuse at once — a
    // blocking open would hang startup here
    // forever — and saving must preserve it.
    let fifo = dir.0.join("fifo-preferences.json");
    let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    let PreferencesLoad::Unusable(reason) = load_preferences(&fifo) else {
        panic!("a FIFO is unusable as preferences, not a hang");
    };
    assert!(reason.contains("is a FIFO"), "{reason}");
    let err = save_preferences(&fifo, &Preferences::default()).unwrap_err();
    assert!(err.contains("is a FIFO"), "{err}");
    assert!(
        std::fs::symlink_metadata(&fifo)
            .unwrap()
            .file_type()
            .is_fifo(),
        "the FIFO stands untouched"
    );
    assert_no_tmp_beside(&fifo);

    // A socket likewise.
    let socket = dir.0.join("socket-preferences.json");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let PreferencesLoad::Unusable(reason) = load_preferences(&socket) else {
        panic!("a socket is unusable as preferences");
    };
    assert!(reason.contains("is a socket"), "{reason}");
    let err = save_preferences(&socket, &Preferences::default()).unwrap_err();
    assert!(err.contains("is a socket"), "{err}");
    assert!(
        std::fs::symlink_metadata(&socket)
            .unwrap()
            .file_type()
            .is_socket(),
        "the socket stands untouched"
    );

    // A device is refused on load without
    // being read (no save is attempted
    // against a system device in a test).
    let PreferencesLoad::Unusable(reason) = load_preferences(Path::new("/dev/null")) else {
        panic!("a device is unusable as preferences");
    };
    assert!(reason.contains("is a device"), "{reason}");
}

#[cfg(unix)]
#[test]
fn symlink_to_regular_file_saves_through_link_standing() {
    let dir = TempDir::new("symlink-regular");
    let target = dir.0.join("linked").join("preferences.json");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut prefs = Preferences::default();
    prefs.autocorrect.entries = vec![("wc".into(), "WordCraft".into())];
    save_preferences(&target, &prefs).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();

    // The link loads as the record it points
    // at — a linked config file is allowed.
    let PreferencesLoad::Loaded(loaded) = load_preferences(&path) else {
        panic!("a link to a regular file loads");
    };
    assert_eq!(loaded.autocorrect.entries, prefs.autocorrect.entries);

    // Saving lands on the target; the link
    // itself stands, still pointing there,
    // and no regular file replaces it.
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    assert!(
        std::fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link stands"
    );
    assert_eq!(std::fs::read_link(&path).unwrap(), target);
    let PreferencesLoad::Loaded(standing) = load_preferences(&target) else {
        panic!("the target holds the saved record");
    };
    assert!(!standing.autocorrect.smart_quotes);
    assert_no_tmp_beside(&target);
    assert_no_tmp_beside(&path);
}

#[cfg(unix)]
#[test]
fn dangling_and_non_regular_links_stand_untouched() {
    let dir = TempDir::new("symlink-dangling");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let missing_target = dir.0.join("gone").join("preferences.json");
    std::os::unix::fs::symlink(&missing_target, &path).unwrap();

    // A dangling link is not a first run:
    // it is the user's arrangement standing
    // broken, named, and never replaced.
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("a dangling link is unusable, not missing");
    };
    assert!(reason.contains("symbolic link"), "{reason}");
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("symbolic link"), "{err}");
    assert_eq!(
        std::fs::read_link(&path).unwrap(),
        missing_target,
        "the dangling link stands untouched"
    );
    assert!(!missing_target.exists(), "nothing created through it");
    assert_no_tmp_beside(&path);

    // A link to a directory refuses as
    // non-regular, link standing.
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&*dir.0, &path).unwrap();
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("a link to a directory is unusable");
    };
    assert!(reason.contains("is a directory"), "{reason}");
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("is a directory"), "{err}");
    assert_eq!(std::fs::read_link(&path).unwrap(), dir.0.to_path_buf());
}

/// The raw JSON object standing in the
/// preferences file, for asserting what a
/// save preserved beside the known record.
fn standing_object(path: &Path) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()) {
        Ok(serde_json::Value::Object(map)) => map,
        other => panic!("standing preferences are an object: {other:?}"),
    }
}

#[test]
fn unknown_and_newer_content_survives_a_toggle_save() {
    let dir = TempDir::new("unknown-preserved");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // A record a newer version could have
    // written, read on rollback: a known
    // preference off, an unknown top-level
    // preference, a paper colour this version
    // does not know, and unknown keys nested
    // inside the known AutoCorrect, markup,
    // and marks objects.
    std::fs::write(
        &path,
        r#"{
          "checkSpelling": false,
          "futurePreference": {"level": 3, "modes": ["a", "b"]},
          "paperColor": "futurePaper",
          "autocorrect": {
            "smartQuotes": true,
            "entries": [["wc", "WordCraft"]],
            "futureAutoCorrect": {"voice": true}
          },
          "markup": {"comments": false, "futureMarkup": 7},
          "marks": {"tabs": true, "futureMark": "x"}
        }"#,
    )
    .unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("a known record with unknown content loads");
    };
    assert!(!prefs.check_spelling, "known preference stands");
    assert!(prefs.autocorrect.smart_quotes);
    assert_eq!(
        prefs.autocorrect.entries,
        [("wc".to_string(), "WordCraft".to_string())]
    );
    assert!(!prefs.markup.comments, "known nested field stands");
    assert!(prefs.marks.tabs, "known nested field stands");

    // The rollback toggle: one known option
    // changes, and everything this version
    // cannot represent must survive it.
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    let standing = standing_object(&path);
    assert_eq!(
        standing["futurePreference"],
        serde_json::json!({"level": 3, "modes": ["a", "b"]}),
        "unknown top-level preference preserved"
    );
    assert_eq!(
        standing["paperColor"],
        serde_json::json!("futurePaper"),
        "a newer value of a known field the session did not touch is preserved"
    );
    assert_eq!(standing["checkSpelling"], serde_json::json!(false));
    assert_eq!(
        standing["autocorrect"]["smartQuotes"],
        serde_json::json!(false),
        "the toggle saved"
    );
    assert_eq!(
        standing["autocorrect"]["futureAutoCorrect"],
        serde_json::json!({"voice": true}),
        "unknown nested AutoCorrect key preserved"
    );
    assert_eq!(
        standing["markup"]["futureMarkup"],
        serde_json::json!(7),
        "unknown nested markup key preserved"
    );
    assert_eq!(standing["markup"]["comments"], serde_json::json!(false));
    assert_eq!(
        standing["marks"]["futureMark"],
        serde_json::json!("x"),
        "unknown nested marks key preserved"
    );
    assert_eq!(standing["marks"]["tabs"], serde_json::json!(true));
    let PreferencesLoad::Loaded(reloaded) = load_preferences(&path) else {
        panic!("merged record loads back");
    };
    assert_eq!(reloaded, prefs, "projection after merge is the session");
    assert_no_tmp_beside(&path);
}

#[test]
fn unrecognized_object_is_refused_byte_for_byte() {
    let dir = TempDir::new("unrecognized");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Another program's JSON at a
    // misconfigured path: no recognized
    // preference at all. It must not be
    // accepted as defaults at startup, nor
    // replaced by the first toggle save.
    let foreign = "{\n  \"database\": {\"host\": \"example\"},\n  \"version\": 3\n}\n";
    std::fs::write(&path, foreign).unwrap();
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("an unrelated object is unusable, not defaults");
    };
    assert!(reason.contains("no recognized preferences"), "{reason}");
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("no recognized preferences"), "{err}");
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        foreign,
        "standing bytes preserved exactly"
    );
    assert_no_tmp_beside(&path);

    // The recognized legacy shapes still
    // work: an empty object is pure defaults,
    // and a sparse record with one known
    // preference loads with defaults for the
    // rest and saves its change.
    std::fs::write(&path, "{}").unwrap();
    assert_eq!(
        load_preferences(&path),
        PreferencesLoad::Loaded(Preferences::default()),
        "an empty object is a legacy defaults record"
    );
    std::fs::write(&path, r#"{"checkSpelling": false}"#).unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("a sparse legacy record loads");
    };
    assert!(!prefs.check_spelling);
    assert!(prefs.autocorrect.smart_quotes, "defaults for the rest");
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    let standing = standing_object(&path);
    assert_eq!(standing["checkSpelling"], serde_json::json!(false));
    assert_eq!(
        standing["autocorrect"]["smartQuotes"],
        serde_json::json!(false)
    );
}

#[test]
fn damaged_autocorrect_salvages_fields_and_preserves_the_damage() {
    let dir = TempDir::new("damaged-autocorrect");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // One damaged field inside AutoCorrect
    // must not default the whole sub-record:
    // the recoverable options and exceptions
    // beside it stand in the session.
    std::fs::write(
        &path,
        r#"{
          "checkSpelling": false,
          "autocorrect": {
            "enabled": false,
            "smartQuotes": false,
            "entries": "damaged-entries",
            "exceptions": ["dept."],
            "futureAutoCorrect": 7
          }
        }"#,
    )
    .unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("a record with one damaged AutoCorrect field loads");
    };
    assert!(!prefs.check_spelling);
    assert!(!prefs.autocorrect.enabled, "recoverable field salvaged");
    assert!(
        !prefs.autocorrect.smart_quotes,
        "recoverable field salvaged"
    );
    assert!(
        prefs.autocorrect.entries.is_empty(),
        "the damaged field alone defaults for the session"
    );
    assert_eq!(prefs.autocorrect.exceptions, ["dept."]);

    // A toggle elsewhere in AutoCorrect
    // saves, and the damaged value — which
    // the session did not touch — stands
    // preserved for repair or a newer
    // version, beside the unknown key.
    prefs.autocorrect.cap_days = false;
    save_preferences(&path, &prefs).unwrap();
    let standing = standing_object(&path);
    assert_eq!(
        standing["autocorrect"]["entries"],
        serde_json::json!("damaged-entries"),
        "damaged value preserved, not projected away"
    );
    assert_eq!(standing["autocorrect"]["enabled"], serde_json::json!(false));
    assert_eq!(standing["autocorrect"]["capDays"], serde_json::json!(false));
    assert_eq!(
        standing["autocorrect"]["futureAutoCorrect"],
        serde_json::json!(7)
    );
    let PreferencesLoad::Loaded(reloaded) = load_preferences(&path) else {
        panic!("merged record loads back");
    };
    assert_eq!(reloaded, prefs);

    // But a change to the damaged field
    // itself would replace content this
    // version cannot read: the save refuses,
    // names the field, and preserves the
    // standing bytes exactly.
    let before = std::fs::read(&path).unwrap();
    prefs.autocorrect.entries = vec![("wc".into(), "WordCraft".into())];
    let err = save_preferences(&path, &prefs).unwrap_err();
    assert!(err.contains("autocorrect.entries"), "{err}");
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "standing bytes preserved exactly"
    );
    assert_no_tmp_beside(&path);
}

#[test]
fn unknown_record_appearing_after_launch_is_preserved_at_commit() {
    let dir = TempDir::new("concurrent-unknown");
    let path = dir.preferences();
    // Startup: nothing stands, defaults, and
    // saving stands active.
    assert_eq!(
        load_preferences(&path),
        PreferencesLoad::Missing(Preferences::default())
    );
    // Another (newer) writer saves a record
    // with unknown content after launch: the
    // commit-time merge must preserve it the
    // same way as a record standing since
    // startup, while this session's known
    // change saves over the known fields.
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"checkSpelling": false, "futurePreference": [1, 2]}"#,
    )
    .unwrap();
    let mut prefs = Preferences::default();
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    let standing = standing_object(&path);
    assert_eq!(
        standing["futurePreference"],
        serde_json::json!([1, 2]),
        "concurrent unknown content preserved at commit time"
    );
    assert_eq!(
        standing["autocorrect"]["smartQuotes"],
        serde_json::json!(false),
        "the session change saved"
    );
    assert_no_tmp_beside(&path);
}

#[test]
fn unreadable_subrecords_refuse_and_stand() {
    let dir = TempDir::new("unreadable-subrecord");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();

    // A markup value from a newer version
    // this version cannot parse at all: the
    // record refuses whole at startup and at
    // commit time, bytes preserved, rather
    // than projecting defaults over it.
    let newer_markup = r#"{"checkSpelling": false, "markup": {"balloons": "futureMode"}}"#;
    std::fs::write(&path, newer_markup).unwrap();
    assert!(matches!(
        load_preferences(&path),
        PreferencesLoad::Unusable(_)
    ));
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), newer_markup);
    assert_no_tmp_beside(&path);

    // An AutoCorrect sub-record that is not
    // an object: the known preferences
    // beside it load, AutoCorrect defaults
    // for the session, and a toggle that
    // would replace the unreadable
    // sub-record refuses with it preserved.
    let damaged = r#"{"checkSpelling": false, "autocorrect": "damaged"}"#;
    std::fs::write(&path, damaged).unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("known preferences beside a damaged sub-record load");
    };
    assert!(!prefs.check_spelling);
    assert!(prefs.autocorrect.smart_quotes, "AutoCorrect defaults");
    prefs.autocorrect.smart_quotes = false;
    let err = save_preferences(&path, &prefs).unwrap_err();
    assert!(err.contains("`autocorrect`"), "{err}");
    assert!(err.contains("was not overwritten"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), damaged);
    assert_no_tmp_beside(&path);
}

#[test]
fn legacy_units_migrate_into_the_session_and_stand_until_superseded() {
    // Batch 43 (Dot PR #59 P3): retention
    // alone left a standing legacy choice
    // honoured nowhere — the file kept
    // `units` while the session followed
    // the region. The engine states the
    // migration: an older value other than
    // inches, the old default, carries
    // over on load.
    let dir = TempDir::new("legacy-units");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"units": "centimeters"}"#).unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("a legacy units record loads");
    };
    assert_eq!(
        serde_json::to_value(&prefs).unwrap()["measurementUnits"],
        serde_json::json!("centimeters"),
        "the legacy choice stands in the session, not only in the file"
    );

    // A save that does not move measurement
    // units retains the legacy key exactly
    // and writes no new key: migration is
    // a load-time carry-over, not a rewrite
    // of a record the session did not move.
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    let standing = standing_object(&path);
    assert_eq!(standing["units"], serde_json::json!("centimeters"));
    assert!(
        !standing.contains_key("measurementUnits"),
        "an unmoved session writes no measurementUnits: {standing:?}"
    );
    let PreferencesLoad::Loaded(reloaded) = load_preferences(&path) else {
        panic!("the retained legacy record loads back");
    };
    assert_eq!(reloaded, prefs, "and migrates the same way again");

    // Setting measurement units supersedes
    // the legacy key: the new key stands,
    // the old one goes.
    let mut moved = prefs.clone();
    moved.units =
        serde_json::from_value::<Preferences>(serde_json::json!({ "measurementUnits": "points" }))
            .unwrap()
            .units;
    save_preferences(&path, &moved).unwrap();
    let standing = standing_object(&path);
    assert_eq!(standing["measurementUnits"], serde_json::json!("points"));
    assert!(
        !standing.contains_key("units"),
        "the superseded legacy key goes: {standing:?}"
    );

    // Choosing follow-the-region supersedes
    // it too: null in the new key, no
    // legacy key left to migrate back.
    std::fs::write(&path, r#"{"units": "centimeters"}"#).unwrap();
    let PreferencesLoad::Loaded(mut auto) = load_preferences(&path) else {
        panic!("the legacy record loads again");
    };
    auto.units = None;
    save_preferences(&path, &auto).unwrap();
    let standing = standing_object(&path);
    assert_eq!(standing["measurementUnits"], serde_json::Value::Null);
    assert!(!standing.contains_key("units"), "{standing:?}");
    let PreferencesLoad::Loaded(reloaded) = load_preferences(&path) else {
        panic!("the superseding record loads back");
    };
    assert_eq!(reloaded.units, None, "nothing migrates back");
    assert_no_tmp_beside(&path);
}

#[test]
fn legacy_inches_and_unreadable_units_migrate_nothing() {
    let dir = TempDir::new("legacy-units-inches");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();

    // Inches was the old default, not a
    // choice: it projects as follow the
    // region, exactly as the engine's
    // record states, and stands retained
    // until measurement units are set.
    std::fs::write(&path, r#"{"units": "inches"}"#).unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("a legacy inches record loads");
    };
    assert_eq!(prefs.units, None, "the old default is no choice");
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    assert_eq!(standing_object(&path)["units"], serde_json::json!("inches"));

    // A legacy value this version cannot
    // read migrates nothing, refuses
    // nothing, and stands retained the
    // same way — until measurement units
    // are set, which supersede it.
    std::fs::write(&path, r#"{"units": "furlongs"}"#).unwrap();
    let PreferencesLoad::Loaded(mut prefs) = load_preferences(&path) else {
        panic!("an unreadable legacy value still loads the record");
    };
    assert_eq!(prefs.units, None);
    prefs.autocorrect.smart_quotes = false;
    save_preferences(&path, &prefs).unwrap();
    assert_eq!(
        standing_object(&path)["units"],
        serde_json::json!("furlongs"),
        "the unreadable legacy value stands retained"
    );
    prefs.units = serde_json::from_value::<Preferences>(
        serde_json::json!({ "measurementUnits": "millimeters" }),
    )
    .unwrap()
    .units;
    save_preferences(&path, &prefs).unwrap();
    let standing = standing_object(&path);
    assert_eq!(
        standing["measurementUnits"],
        serde_json::json!("millimeters")
    );
    assert!(!standing.contains_key("units"), "{standing:?}");

    // A record carrying the new key is the
    // newer record: the legacy key beside
    // it migrates nothing, null included.
    std::fs::write(
        &path,
        r#"{"units": "centimeters", "measurementUnits": null}"#,
    )
    .unwrap();
    let PreferencesLoad::Loaded(prefs) = load_preferences(&path) else {
        panic!("a newer record with a legacy key loads");
    };
    assert_eq!(
        prefs.units, None,
        "the new key's follow-the-region stands over the legacy key"
    );
    std::fs::write(
        &path,
        r#"{"units": "centimeters", "measurementUnits": "picas"}"#,
    )
    .unwrap();
    let PreferencesLoad::Loaded(prefs) = load_preferences(&path) else {
        panic!("a newer record with a legacy key loads");
    };
    assert_eq!(
        serde_json::to_value(&prefs).unwrap()["measurementUnits"],
        serde_json::json!("picas")
    );
    assert_no_tmp_beside(&path);
}

#[cfg(unix)]
#[test]
fn widened_app_preferences_tightened_at_load_override_preserved() {
    // Batch 351: a widened standing
    // default preferences file keeps
    // no group/world bits through
    // the startup load; a plain load
    // and an override file stand
    // exactly, a symlinked
    // arrangement's target is never
    // re-moded. Batch 352: an
    // unusable default file tightens
    // too — it is never overwritten,
    // so no save would ever
    // republish it private — while
    // its bytes stand for repair and
    // an unusable override stands
    // exact.
    use std::os::unix::fs::PermissionsExt;
    let mode_of = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    let dir = TempDir::new("widened-load");
    let path = dir.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{}").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        load_preferences(&path),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&path), 0o644, "plain load claims no ownership");
    assert!(matches!(
        load_preferences_file_owned(&path, false),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&path), 0o644, "override file stands exact");
    assert!(matches!(
        load_preferences_file_owned(&path, true),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&path), 0o600, "default file tightens at load");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
    // Symlinked arrangement: target
    // never re-moded through the link.
    let target = dir.0.join("elsewhere.json");
    std::fs::write(&target, "{}").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
    let link = dir.0.join("linked-preferences.json");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(matches!(
        load_preferences_file_owned(&link, true),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&target), 0o644, "link target stands exact");
    // Unusable default tightens;
    // bytes stand for repair.
    std::fs::write(&path, "not json").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        load_preferences_file_owned(&path, false),
        PreferencesLoad::Unusable(_)
    ));
    assert_eq!(mode_of(&path), 0o644, "unusable override stands exact");
    assert!(matches!(
        load_preferences_file_owned(&path, true),
        PreferencesLoad::Unusable(_)
    ));
    assert_eq!(mode_of(&path), 0o600, "unusable default tightens at load");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    // Batch 353: the standing folder
    // tightens at load too — neither a
    // preferences save nor dictionary
    // wiring runs at every launch, so a
    // widened default folder otherwise
    // stood wide with folder write
    // letting another user replace the
    // 0600 file inside. The shared-
    // folder exception (folder flag
    // cleared, file flag standing)
    // keeps the folder exact while the
    // file still tightens; a missing
    // folder is not created by loading.
    let folder = path.parent().unwrap().to_path_buf();
    std::fs::write(&path, "{}").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o775)).unwrap();
    assert!(matches!(
        load_preferences_provenance(&path, false, true),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&folder), 0o775, "shared folder stands exact");
    assert_eq!(mode_of(&path), 0o600, "default file still tightens");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        load_preferences_provenance(&path, true, true),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&folder), 0o700, "default folder tightens at load");
    assert_eq!(mode_of(&path), 0o600, "default file tightens at load");
    let missing = dir.0.join("absent").join("preferences.json");
    assert!(matches!(
        load_preferences_provenance(&missing, true, true),
        PreferencesLoad::Missing(_)
    ));
    assert!(
        !missing.parent().unwrap().exists(),
        "loading creates no folder"
    );
    // A symlinked folder is the user's
    // arrangement: target stands exact.
    let real = dir.0.join("real-folder");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("preferences.json"), "{}").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o775)).unwrap();
    let linked = dir.0.join("linked-folder");
    std::os::unix::fs::symlink(&real, &linked).unwrap();
    assert!(matches!(
        load_preferences_provenance(&linked.join("preferences.json"), true, true),
        PreferencesLoad::Loaded(_)
    ));
    assert_eq!(mode_of(&real), 0o775, "symlinked folder target stands");
}

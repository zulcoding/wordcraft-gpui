//! Batch 17 spellcheck tests: check-spelling-as-you-type
//! toggle, proofing language, and "do not check" through
//! the bridge API the GPUI toolbar uses. The engine owns
//! proofing (embedded SCOWL English dictionaries, layout
//! squiggles as `Draw::Line` wave/double strokes); these
//! tests pin that the bridge surfaces it honestly —
//! squiggles present exactly when enabled and the word is
//! wrong in the selection's language, the toggle is a
//! view preference (no dirty/undo/autosave), language is
//! an undoable selection format, and a bad tag is refused
//! before any command runs.

use super::*;
use crate::page_scene::LineStroke;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "spell".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

/// Spelling squiggles (red wave lines) on page 0.
fn squiggles(v: &mut DocumentView) -> usize {
    v.scene(0)
        .expect("scene")
        .lines()
        .filter(|l| l.stroke == LineStroke::Wave)
        .count()
}

#[test]
fn spellcheck_squiggle_toggle_is_view_only() {
    let mut v = view("The quik brown fox jumps over the lazy dog.");
    assert!(v.proofing_state().enabled, "proofing on by default");
    assert!(squiggles(&mut v) >= 1, "quik is flagged");
    assert!(!v.dirty() && !v.can_undo(), "clean start");
    let paint = v.paint_generation();
    let content = v.content_revision();
    let autosave_edits = v.edits_since_autosave();

    // Off: squiggles gone, scenes refreshed (paint
    // generation bump), but nothing about the document
    // changed — the content revision must not move, or
    // content-keyed confirmations/consent/autosave would
    // treat unchanged content as new (Dot PR #34 P3).
    assert!(!v.set_spellcheck(false).unwrap());
    assert!(!v.proofing_state().enabled);
    assert_eq!(squiggles(&mut v), 0, "no squiggles while off");
    assert!(v.paint_generation() > paint, "paint generation bumped");
    assert_eq!(v.content_revision(), content, "content revision unmoved");
    assert!(!v.dirty(), "toggle does not dirty");
    assert!(!v.can_undo(), "toggle adds no undo step");
    assert_eq!(
        v.edits_since_autosave(),
        autosave_edits,
        "toggle is not an autosave edit"
    );

    // Same value again: a true no-op, no relayout churn.
    let paint = v.paint_generation();
    assert!(!v.set_spellcheck(false).unwrap());
    assert_eq!(v.paint_generation(), paint, "same-value toggle is a no-op");
    assert_eq!(v.content_revision(), content, "still no content change");

    // Back on: the squiggle returns.
    assert!(v.set_spellcheck(true).unwrap());
    assert!(squiggles(&mut v) >= 1, "quik flagged again");
    assert!(!v.dirty() && !v.can_undo());
}

#[test]
fn correct_text_has_no_squiggle() {
    let mut v = view("The quick brown fox jumps over the lazy dog.");
    assert_eq!(squiggles(&mut v), 0, "correct English is clean");
}

#[test]
fn proofing_language_changes_what_is_flagged() {
    // "judgement" is British spelling; the en-US
    // dictionary does not carry it (it has "judgment").
    let mut v = view("Use good judgement today.");
    v.select_all().unwrap();
    v.set_proofing_language("en-GB").unwrap();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-GB"),
        "selection language reported"
    );
    assert_eq!(squiggles(&mut v), 0, "judgement is fine in en-GB");

    v.set_proofing_language("en-US").unwrap();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-US"));
    assert!(squiggles(&mut v) >= 1, "judgement is flagged in en-US");

    // Language is a selection format: undoable, one step
    // per pick, dirty while applied.
    assert!(v.dirty() && v.can_undo());
    v.undo().unwrap();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-GB"),
        "undo restores en-GB"
    );
    assert_eq!(squiggles(&mut v), 0);
    v.redo().unwrap();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-US"));
    assert!(squiggles(&mut v) >= 1);
}

#[test]
fn no_proof_suppresses_and_language_pick_clears_it() {
    let mut v = view("Use good judgement today.");
    v.select_all().unwrap();
    v.set_proofing_language("en-US").unwrap();
    assert!(squiggles(&mut v) >= 1, "flagged before no-proof");
    assert!(!v.proofing_state().no_proof);

    v.set_no_proof(true).unwrap();
    assert!(v.proofing_state().no_proof, "do-not-check reported");
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-US"),
        "language untouched by no-proof"
    );
    assert_eq!(squiggles(&mut v), 0, "no-proof suppresses squiggles");

    // Picking a language again clears do-not-check, so
    // the toolbar never claims a language is checked
    // while its flag suppresses proofing.
    v.set_proofing_language("en-US").unwrap();
    assert!(
        !v.proofing_state().no_proof,
        "language pick clears no-proof"
    );
    assert!(squiggles(&mut v) >= 1, "proofing active again");
}

#[test]
fn mixed_language_selection_reports_none() {
    let mut v = view("First paragraph here.\nSecond paragraph here.");
    v.select_paragraph().unwrap();
    v.set_proofing_language("en-GB").unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.select_paragraph().unwrap();
    v.set_proofing_language("en-US").unwrap();
    v.select_all().unwrap();
    assert_eq!(
        v.proofing_state().language,
        None,
        "mixed selection claims no single language"
    );
}

#[test]
fn invalid_language_refused_before_any_command() {
    let mut v = view("Plain text here.");
    v.select_all().unwrap();
    let revision = v.revision();
    for bad in ["", "e", "en US", "en_US", "-en", "en-", "en--US", "en-US!"] {
        assert!(v.set_proofing_language(bad).is_err(), "{bad:?} refused");
    }
    assert_eq!(v.revision(), revision, "refusal bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal dirties nothing");
}

#[test]
fn offered_languages_are_the_builtin_dictionaries() {
    // The menu must never offer a language nothing can
    // proof: every offered tag flags a nonsense word and
    // accepts ordinary English.
    for (tag, _name) in PROOFING_LANGUAGES {
        let mut v = view("The zzqxjv word here.");
        v.select_all().unwrap();
        v.set_proofing_language(tag).unwrap();
        assert_eq!(v.proofing_state().language.as_deref(), Some(tag));
        assert!(squiggles(&mut v) >= 1, "{tag} flags zzqxjv");
    }
}

/// Dot PR #34 P3 interaction: content-keyed state survives a
/// paint-only spellcheck toggle and is invalidated by a real
/// edit. Find matches do not go stale, a saved selection
/// still restores, and the autosave identity still matches
/// (same-content autosave is skipped — sentinel bytes prove
/// no rewrite); after an actual edit all three move.
#[test]
fn spellcheck_toggle_keeps_content_keyed_state_valid() {
    let mut v = view("The quik brown fox. The quik hare.");
    v.insert_text("Edit ").unwrap();
    assert!(v.dirty(), "dirty content arranged");
    let status = v.find("quik", false).unwrap();
    assert_eq!(status.total, 2, "two matches arranged: {status:?}");
    assert!(!v.find_stale(), "matches fresh");
    v.select_all().unwrap();
    let saved = v.save_selection();
    let selected = v.selected_text();

    // Autosave once, then plant sentinel bytes: a second
    // autosave at the same content revision must skip the
    // write entirely and leave the sentinel standing.
    let dir = super::test_support::temp_dir("spell-paint");
    let target = dir.join("recovery.docx");
    v.autosave_recovery_to(&target).unwrap();
    assert_eq!(
        v.last_autosaved_content_revision(),
        Some(v.content_revision())
    );
    std::fs::write(&target, b"sentinel").unwrap();

    let paint = v.paint_generation();
    let content = v.content_revision();
    assert!(!v.set_spellcheck(false).unwrap());
    assert!(v.paint_generation() > paint, "paint moved");
    assert_eq!(v.content_revision(), content, "content did not");
    assert!(!v.find_stale(), "find matches survive the toggle");
    assert!(
        v.restore_selection(&saved),
        "saved selection restores across the toggle"
    );
    assert_eq!(v.selected_text(), selected);
    // Batch 294: the planted sentinel is not the copy
    // this session wrote, so the same-content autosave
    // refuses it instead of adopting it — still no write.
    let err = v.autosave_recovery_to(&target).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{} already holds a recovery copy this session did not write — \
             it was not overwritten",
            target.display()
        )
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"sentinel",
        "same-content autosave after toggle writes nothing"
    );

    // A real edit moves the content revision: find goes
    // stale, the saved selection no longer restores, and
    // autosave writes fresh bytes over the sentinel.
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("New ").unwrap();
    assert!(v.content_revision() > content, "edit moves content");
    assert!(v.find_stale(), "find stale after a real edit");
    assert!(
        !v.restore_selection(&saved),
        "saved selection refused after a real edit"
    );
    v.autosave_recovery_to(&target).unwrap();
    assert_ne!(
        std::fs::read(&target).unwrap(),
        b"sentinel",
        "autosave rewrites after a real edit"
    );
}

// --- Batch 18: suggestions / ignore / add to dictionary ---
//
// Ignore and custom-dictionary words are process-global in
// the engine, so these tests use unique nonsense words no
// other fixture contains: ignoring/adding one can never
// un-flag another test's squiggle, whatever order the
// parallel test threads run in. Wiring a dictionary file
// goes further — it clears and reloads the whole global
// dictionary — so tests that wire one serialize on the
// shared lock in `doc_view` (Dot PR #35 P2 follow-up: two
// wiring tests racing cleared each other's reload).
#[test]
fn suggestions_at_caret_and_apply() {
    let mut v = view("The quik brown fox.");
    // Caret inside "quik" (bytes 4..8).
    v.set_paragraph_selection_bytes(5, 5);
    let content = v.content_revision();
    let issue = v.proofing_issue().unwrap().expect("quik is an issue");
    assert_eq!(issue.text, "quik");
    assert_eq!(issue.kind, ProofingIssueKind::Spelling);
    assert!(
        !issue.suggestions.is_empty(),
        "suggestions offered for quik"
    );
    let suggestion = issue.suggestions[0].clone();
    // Reading suggestions is pure.
    assert_eq!(v.content_revision(), content);
    assert!(!v.dirty() && !v.can_undo());

    // Stale expected word and non-suggestion are refused
    // before any command runs: text, dirty, undo unmoved.
    assert!(v.apply_suggestion("browm", "brown").is_err());
    assert!(v.apply_suggestion("quik", "banana").is_err());
    assert_eq!(v.paragraph_text(), "The quik brown fox.");
    assert!(!v.dirty() && !v.can_undo());

    // Applying a real suggestion replaces exactly the
    // flagged word, undoable as one step.
    v.apply_suggestion("quik", &suggestion).unwrap();
    assert_eq!(v.paragraph_text(), format!("The {suggestion} brown fox."));
    assert!(v.dirty() && v.can_undo());
    assert_eq!(squiggles(&mut v), 0, "fixed word no longer flagged");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "The quik brown fox.");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), format!("The {suggestion} brown fox."));
}

#[test]
fn no_issue_at_caret_refuses_every_action() {
    let mut v = view("The quick brown fox.");
    v.set_paragraph_selection_bytes(5, 5);
    assert_eq!(v.proofing_issue().unwrap(), None);
    let content = v.content_revision();
    // The engine's apply command alone would type at the
    // caret; the bridge guard must refuse all three.
    assert!(v.apply_suggestion("quick", "quik").is_err());
    assert!(v.ignore_all("quick").is_err());
    assert!(v.add_to_dictionary("quick").is_err());
    assert_eq!(v.paragraph_text(), "The quick brown fox.");
    assert_eq!(v.content_revision(), content);
    assert!(!v.dirty() && !v.can_undo());
}

#[test]
fn ignore_all_is_paint_only_and_session_wide() {
    let word = "zxqignorbatchzz";
    let mut v = view(&format!("A {word} here and {word} there."));
    assert!(squiggles(&mut v) >= 1, "nonsense word flagged");
    v.set_paragraph_selection_bytes(3, 3);
    let paint = v.paint_generation();
    let content = v.content_revision();
    let autosave_edits = v.edits_since_autosave();

    assert_eq!(v.ignore_all(word).unwrap(), word);
    assert_eq!(squiggles(&mut v), 0, "both occurrences ignored");
    assert!(v.paint_generation() > paint, "scenes refreshed");
    assert_eq!(v.content_revision(), content, "content unmoved");
    assert!(!v.dirty() && !v.can_undo(), "ignore is not an edit");
    assert_eq!(v.edits_since_autosave(), autosave_edits);

    // Session-wide (Word semantics): a fresh document
    // with the same word is not flagged either.
    let mut other = view(&format!("Another {word} entirely."));
    assert_eq!(squiggles(&mut other), 0, "ignored for the session");
}

#[test]
fn add_to_dictionary_persists_only_when_wired() {
    let _guard = dictionary_wire_guard();
    // Unwired: kept in memory, honestly reported as not
    // persisted.
    let session_word = "zxqsessionbatchzz";
    let mut v = view(&format!("A {session_word} word."));
    v.set_paragraph_selection_bytes(3, 3);
    assert!(squiggles(&mut v) >= 1);
    let (added, persisted) = v.add_to_dictionary(session_word).unwrap();
    assert_eq!(added, session_word);
    assert_eq!(
        persisted,
        DictionaryPersistence::SessionOnly,
        "no dictionary file wired, no persistence claim"
    );
    assert_eq!(squiggles(&mut v), 0, "word accepted in memory");

    // Wired: persisted to the file, paint-only, and a
    // fresh view wiring the same file loads it back.
    let word = "zxqdictbatchzz";
    let dir = super::test_support::temp_dir("dict");
    let dict = dir.join("nested").join("custom-dictionary.txt");
    let mut v = view(&format!("A {word} word."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(v.custom_dictionary_path(), Some(dict.as_path()));
    // Wiring again is a no-op; wiring must not truncate.
    v.wire_custom_dictionary(&dict).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    assert!(squiggles(&mut v) >= 1, "flagged before adding");
    let paint = v.paint_generation();
    let content = v.content_revision();
    let (added, persisted) = v.add_to_dictionary(word).unwrap();
    assert_eq!(added, word);
    assert_eq!(
        persisted,
        DictionaryPersistence::SavedToFile,
        "wired dictionary persists"
    );
    assert_eq!(squiggles(&mut v), 0, "added word accepted");
    assert!(v.paint_generation() > paint, "scenes refreshed");
    assert_eq!(v.content_revision(), content, "content unmoved");
    assert!(!v.dirty() && !v.can_undo(), "adding is not an edit");

    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(saved.contains(word), "word in dictionary file: {saved:?}");
    assert!(
        !saved.contains(session_word),
        "session-only word never reached the file: {saved:?}"
    );

    let mut reopened = view(&format!("A {word} again."));
    reopened.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(squiggles(&mut reopened), 0, "dictionary reloads");

    // Clean the process-global dictionary back up so no
    // other test inherits these words.
    reopened
        .run("file.options", serde_json::json!({ "removeWords": [word] }))
        .unwrap();
}

/// Batch 334: the dictionary file this app
/// creates is private (0600, batch 328), but
/// every later add/remove rewrites it through
/// the engine's pathname writer — nothing
/// pinned that rewrite keeping the standing
/// mode, so an engine bump (or a bridge
/// rewrite) that published at the umask
/// default would silently widen the user's
/// own words to group/world-readable, the
/// batch 333 mail-merge gap on the dictionary
/// path. Pin the contract at the bridge API:
/// standing 0600 and 0640 both survive an add
/// and a remove exactly, with the word
/// landing and leaving in the file.
#[cfg(unix)]
#[test]
fn dictionary_add_remove_preserve_standing_mode() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = dictionary_wire_guard();
    let dir = super::test_support::temp_dir("dict-mode");
    let dict = dir.join("custom-dictionary.txt");

    for (word, mode) in [("zxqdictmodeazz", 0o600), ("zxqdictmodebzz", 0o640)] {
        let mut v = view(&format!("A {word} word."));
        v.wire_custom_dictionary(&dict).unwrap();
        std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
            mode,
            "fixture mode stands before the add"
        );
        v.set_paragraph_selection_bytes(3, 3);
        assert!(squiggles(&mut v) >= 1, "flagged before adding");
        let (added, persisted) = v.add_to_dictionary(word).unwrap();
        assert_eq!(added, word);
        assert_eq!(persisted, DictionaryPersistence::SavedToFile);
        assert_eq!(
            std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
            mode,
            "standing mode preserved across the add"
        );
        assert!(
            std::fs::read_to_string(&dict).unwrap().contains(word),
            "word landed in the dictionary file"
        );

        v.remove_from_dictionary(word).unwrap();
        assert_eq!(
            std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
            mode,
            "standing mode preserved across the remove"
        );
        assert!(
            !std::fs::read_to_string(&dict).unwrap().contains(word),
            "word left the dictionary file"
        );
    }

    // Batch 362: the standing group
    // stands too across add and
    // remove. Stand the dictionary
    // under a second group when this
    // process has one and name the
    // branch that ran, as batch 359;
    // the wrapper below re-runs this
    // test in a child so the marker is
    // required, not captured away.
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
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    if let Some(gid) = alternate {
        println!("WC_DICT_GID_BRANCH alternate-group");
        let c_path = std::ffi::CString::new(dict.as_os_str().as_encoded_bytes()).unwrap();
        let rc = unsafe { libc::chown(c_path.as_ptr(), !0, gid) };
        assert_eq!(rc, 0, "fixture stands under the alternate group");
        assert_eq!(
            std::fs::metadata(&dict).unwrap().gid(),
            gid,
            "grouped fixture group read back before the add"
        );
    } else {
        println!("WC_DICT_GID_BRANCH same-group");
    }
    let standing_gid = std::fs::metadata(&dict).unwrap().gid();
    let mut v = view("A zxqdictgroupzz word.");
    v.wire_custom_dictionary(&dict).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    let (_, persisted) = v.add_to_dictionary("zxqdictgroupzz").unwrap();
    assert_eq!(persisted, DictionaryPersistence::SavedToFile);
    assert_eq!(
        std::fs::metadata(&dict).unwrap().gid(),
        standing_gid,
        "add keeps the standing group owner"
    );
    v.remove_from_dictionary("zxqdictgroupzz").unwrap();
    assert_eq!(
        std::fs::metadata(&dict).unwrap().gid(),
        standing_gid,
        "remove keeps the standing group owner"
    );
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "grouped mode stands across add and remove"
    );
}

/// Batch 362: re-run the grouped leg
/// in a child and require its branch
/// marker, as batch 360 did for
/// mail-merge.
#[cfg(unix)]
#[test]
fn dictionary_group_branch_is_named_in_child() {
    super::test_support::gid_branch_named_in_child(
        "doc_view::spellcheck_tests::dictionary_add_remove_preserve_standing_mode",
        "WC_DICT_GID_BRANCH",
    );
}

/// Batch 362 R2 (Dot PR #381 P2):
/// group is applied before the mode
/// widens again, and capture strips
/// group/world bits before the engine
/// can publish under the creator's
/// group.
#[cfg(unix)]
#[test]
fn dictionary_access_restored_group_before_mode() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = super::test_support::temp_dir("dict-access-order");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, "zxqdictorderzz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    let euid = unsafe { libc::geteuid() };
    let egid = unsafe { libc::getegid() };
    // Standing group differs by
    // construction; capture must strip
    // group bits before any publish.
    let mut standing = super::dictionary_standing_access(&dict).unwrap().unwrap();
    assert_eq!(standing.uid, euid);
    assert_eq!(standing.gid, egid);
    assert_eq!(standing.mode, 0o640);
    assert_eq!(standing.acl, None);
    // Dot PR #381 R3: capture strips
    // group bits even when standing
    // gid == egid (setgid directory
    // can give the replacement a
    // different group).
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o600,
        "capture makes publication private regardless of standing group"
    );
    standing.uid = euid + 1;
    standing.gid = egid + 1;
    super::restore_dictionary_access_with(
        &dict,
        Some(standing),
        |file, uid, gid| {
            assert_eq!(uid, euid + 1);
            assert_eq!(gid, egid + 1);
            assert_eq!(
                file.metadata().unwrap().permissions().mode() & 0o7777,
                0o600,
                "mode still private when group is applied"
            );
            true
        },
        super::apply_user_xattrs,
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "standing mode restored after group"
    );
    assert_eq!(std::fs::metadata(&dict).unwrap().gid(), egid);

    // Failure path: group repair
    // refused, mode must not widen
    // back under the wrong group.
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut standing = super::dictionary_standing_access(&dict).unwrap().unwrap();
    standing.gid = egid + 1;
    standing.mode = 0o640;
    super::restore_dictionary_access_with(
        &dict,
        Some(standing),
        |_, _, _| false,
        super::apply_user_xattrs,
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o600,
        "failed group repair leaves the file private"
    );

    // Dot PR #381 R2 P2: failed
    // pre-tightening refuses before
    // the engine writer can run;
    // standing bytes/mode intact.
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    let refused = super::dictionary_standing_access_with(&dict, euid, egid + 1, |_, _| {
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    });
    assert!(refused.is_err(), "precondition failure refuses the save");
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "standing mode intact after refusal"
    );
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        "zxqdictorderzz\n",
        "standing bytes intact after refusal"
    );
}

/// Batch 364: a grouped override
/// dictionary shared by ACL keeps
/// its named entries across add
/// and remove, with mode and group
/// (batches 334/362) — the engine
/// replacement inode dropped them.
#[cfg(target_os = "linux")]
#[test]
fn dictionary_acl_stands_across_add_remove() {
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let dir = super::test_support::temp_dir("dict-acl");
    let dict = dir.join("shared-dictionary.txt");
    std::fs::write(&dict, "zxqdictaclazz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    let acl = super::test_support::set_named_user_acl(&dict);
    super::test_support::set_user_xattr(&dict, b"user.wordcraft_tag\0", b"team");
    let mut v = view("A zxqdictaclbzz word.");
    v.wire_custom_dictionary(&dict).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    let (_, persisted) = v.add_to_dictionary("zxqdictaclbzz").unwrap();
    assert_eq!(persisted, DictionaryPersistence::SavedToFile);
    assert_eq!(
        super::test_support::acl_of(&dict),
        Some(acl.clone()),
        "named ACL entries stand across the add"
    );
    assert_eq!(
        super::test_support::user_xattr_of(&dict, c"user.wordcraft_tag"),
        Some(b"team".to_vec()),
        "user xattr stands across the add"
    );
    v.remove_from_dictionary("zxqdictaclbzz").unwrap();
    assert_eq!(
        super::test_support::acl_of(&dict),
        Some(acl),
        "named ACL entries stand across the remove"
    );
    assert_eq!(
        super::test_support::user_xattr_of(&dict, c"user.wordcraft_tag"),
        Some(b"team".to_vec()),
        "user xattr stands across the remove"
    );
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "mode stands with the ACL"
    );
}

/// Batch 367 R3 (Dot PR #386 P2):
/// a persistent xattr write
/// failure — every apply fails
/// after an earlier attribute
/// succeeded, after the engine
/// already replaced the inode —
/// must not report a saved
/// dictionary with partial tags,
/// and must not need new space to
/// recover: the reserved standing
/// inode renames back, so old
/// bytes, both attributes, ACL,
/// and mode stand throughout and
/// the error propagates. Batch
/// 368 (Dot PR #386 R3 P3): the
/// restored file must be that
/// same inode (dev/ino), not an
/// allocation-dependent copy
/// that merely matches contents.
#[cfg(target_os = "linux")]
#[test]
fn dictionary_xattr_failure_rolls_back_old_contents() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = super::test_support::temp_dir("dict-xattr-rollback");
    let dict = dir.join("tagged-dictionary.txt");
    std::fs::write(&dict, "zxqdictoldzz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    let acl = super::test_support::set_named_user_acl(&dict);
    super::test_support::set_user_xattr(&dict, b"user.wordcraft_a\0", b"one");
    super::test_support::set_user_xattr(&dict, b"user.wordcraft_b\0", b"two");
    let standing_meta = std::fs::metadata(&dict).unwrap();
    let standing_identity = (standing_meta.dev(), standing_meta.ino());
    let standing = super::dictionary_standing_access(&dict).unwrap();
    // The engine publish lands a
    // private replacement inode with
    // new bytes and no xattrs.
    let landed = dir.join("landed-tmp.txt");
    std::fs::write(&landed, "zxqdictoldzz\nzxqdictnewzz\n").unwrap();
    std::fs::set_permissions(&landed, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::rename(&landed, &dict).unwrap();
    let landed_meta = std::fs::metadata(&dict).unwrap();
    assert_ne!(
        (landed_meta.dev(), landed_meta.ino()),
        standing_identity,
        "landed replacement is a different inode"
    );
    // Fault injection: persistent
    // failure — the first attribute
    // lands, then every apply fails
    // (quota/space exhausted), so a
    // rollback needing a new inode
    // or metadata allocation would
    // fail too.
    let refused = super::restore_dictionary_access_with(
        &dict,
        standing,
        |_, _, _| true,
        |file, xattrs| {
            super::apply_user_xattrs(file, &xattrs[..1].to_vec())?;
            Err("injected xattr failure".into())
        },
    );
    let err = refused.unwrap_err();
    assert!(
        err.contains("previous contents and attributes were restored"),
        "failure propagates with rollback: {err}"
    );
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        "zxqdictoldzz\n",
        "old contents stand, not the landed bytes"
    );
    let restored_meta = std::fs::metadata(&dict).unwrap();
    assert_eq!(
        (restored_meta.dev(), restored_meta.ino()),
        standing_identity,
        "rollback restores the reserved standing inode itself, not a copy"
    );
    assert_eq!(
        super::test_support::user_xattr_of(&dict, c"user.wordcraft_a"),
        Some(b"one".to_vec()),
        "first attribute stands"
    );
    assert_eq!(
        super::test_support::user_xattr_of(&dict, c"user.wordcraft_b"),
        Some(b"two".to_vec()),
        "second attribute stands, not partial"
    );
    assert_eq!(super::test_support::acl_of(&dict), Some(acl), "ACL stands");
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "mode stands"
    );
    assert!(
        std::fs::read_dir(&dir).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".wc-dict-reserve-")),
        "no reserve name lingers"
    );
}

/// Batch 369: an owner that cannot
/// be restored on the landed
/// dictionary inode must not stand
/// as a saved dictionary under the
/// saver's uid — the reserved
/// standing inode renames back and
/// the error propagates, exactly
/// as the xattr failure above.
/// Batch 370 (Dot PR #388 P3):
/// capture through the effective-UID
/// seam with a differing saver and
/// no user xattr, so the owner-only
/// reserve branch itself is what
/// reserves the inode — deleting
/// that branch fails here instead
/// of passing on an xattr reserve.
#[cfg(target_os = "linux")]
#[test]
fn dictionary_owner_failure_rolls_back_old_contents() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = super::test_support::temp_dir("dict-owner-rollback");
    let dict = dir.join("owned-dictionary.txt");
    std::fs::write(&dict, "zxqdictownoldzz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    let standing_meta = std::fs::metadata(&dict).unwrap();
    let standing_identity = (standing_meta.dev(), standing_meta.ino());
    let egid = unsafe { libc::getegid() };
    // The saver differs from the
    // standing owner by construction
    // and the file carries no user
    // xattr, so only the owner-only
    // reserve branch can reserve it.
    let mut standing = super::dictionary_standing_access_with(
        &dict,
        standing_meta.uid() + 1,
        egid,
        |path, mode| {
            std::fs::File::open(path)?.set_permissions(std::fs::Permissions::from_mode(mode))
        },
    )
    .unwrap()
    .unwrap();
    assert!(standing.xattrs.is_empty(), "no xattr drives the reserve");
    assert!(
        standing.reserve.is_some(),
        "differing owner alone reserves the standing inode"
    );
    assert_eq!(standing.uid, standing_meta.uid());
    // The fixture process creates
    // the landed inode under its own
    // uid, so align the landed
    // expectation with it and put the
    // standing owner one uid away,
    // as a foreign-owned dictionary
    // stands to its saver.
    standing.landed_uid = standing_meta.uid();
    standing.uid = standing_meta.uid() + 1;
    let landed = dir.join("landed-tmp.txt");
    std::fs::write(&landed, "zxqdictownoldzz\nzxqdictownnewzz\n").unwrap();
    std::fs::set_permissions(&landed, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::rename(&landed, &dict).unwrap();
    let landed_meta = std::fs::metadata(&dict).unwrap();
    assert_ne!(
        (landed_meta.dev(), landed_meta.ino()),
        standing_identity,
        "landed replacement is a different inode"
    );
    let refused = super::restore_dictionary_access_with(
        &dict,
        Some(standing),
        |_, uid, _| {
            assert_eq!(uid, standing_meta.uid() + 1, "chown targets standing owner");
            false
        },
        super::apply_user_xattrs,
    );
    let err = refused.unwrap_err();
    assert!(
        err.contains("owner could not be kept")
            && err.contains("previous contents and attributes were restored"),
        "owner failure propagates with rollback: {err}"
    );
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        "zxqdictownoldzz\n",
        "old contents stand, not the landed bytes"
    );
    let restored_meta = std::fs::metadata(&dict).unwrap();
    assert_eq!(
        (restored_meta.dev(), restored_meta.ino()),
        standing_identity,
        "rollback restores the reserved standing inode itself"
    );
    assert_eq!(
        restored_meta.permissions().mode() & 0o7777,
        0o640,
        "mode stands"
    );
    assert_eq!(
        super::test_support::user_xattr_of(&dict, c"user.wordcraft_tag"),
        None,
        "no xattr was needed or invented"
    );
    assert!(
        std::fs::read_dir(&dir).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".wc-dict-reserve-")),
        "no reserve name lingers"
    );
}

/// Batch 364 R3 (Dot PR #383 R2
/// P2): a folder default ACL with
/// only base owner/group/other
/// entries is mode-equivalent —
/// the kernel omits the inherited
/// access xattr on the engine's
/// private publish, and the guard
/// must not mistake that absence
/// for a concurrent access change.
/// Uncontended add/remove succeed
/// and the standing grouped access
/// survives.
#[cfg(target_os = "linux")]
#[test]
fn dictionary_base_default_acl_save_stands() {
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let dir = super::test_support::temp_dir("dict-acl-base-default");
    super::test_support::set_default_acl_base(&dir);
    let dict = dir.join("grouped-dictionary.txt");
    std::fs::write(&dict, "zxqdictbaseazz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(super::test_support::acl_of(&dict), None);
    let mut v = view("A zxqdictbasebzz word.");
    v.wire_custom_dictionary(&dict).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    let (_, persisted) = v.add_to_dictionary("zxqdictbasebzz").unwrap();
    assert_eq!(persisted, DictionaryPersistence::SavedToFile);
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "grouped mode stands across the add"
    );
    assert_eq!(super::test_support::acl_of(&dict), None);
    v.remove_from_dictionary("zxqdictbasebzz").unwrap();
    assert_eq!(
        std::fs::metadata(&dict).unwrap().permissions().mode() & 0o7777,
        0o640,
        "grouped mode stands across the remove"
    );
    assert_eq!(super::test_support::acl_of(&dict), None);
}

/// Batch 364 R2 (Dot PR #383 P2):
/// an access change made during a
/// dictionary save aborts the
/// restore instead of being
/// overwritten by the captured
/// access — both on the source
/// object before publication and
/// on the landed inode at
/// publication (the multi-chunk
/// sync validates the same
/// boundary before every chunk).
#[cfg(target_os = "linux")]
#[test]
fn dictionary_access_change_at_publication_aborts() {
    use std::os::unix::fs::PermissionsExt;
    let dir = super::test_support::temp_dir("dict-acl-change");
    let mode_of = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;

    // Source leg: capture, then a
    // newer ACL decision on the
    // standing file before the
    // engine writer runs.
    let dict = dir.join("source-dictionary.txt");
    std::fs::write(&dict, "zxqdictchgazz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    super::test_support::set_named_user_acl(&dict);
    let standing = super::dictionary_standing_access(&dict).unwrap();
    assert_eq!(mode_of(&dict), 0o600, "capture publishes private");
    // ACL-only change at the same
    // private mode: the named entry
    // itself is the newer decision.
    let newer = super::test_support::set_named_user_acl_with(&dict, 6, 0);
    assert_eq!(mode_of(&dict), 0o600);
    let refused = super::restore_dictionary_access(&dict, standing);
    assert!(refused.is_err(), "source access change aborts the restore");
    assert_eq!(
        super::test_support::acl_of(&dict),
        Some(newer),
        "newer ACL stands exact, not overwritten"
    );
    assert_eq!(mode_of(&dict), 0o600, "mode not widened back");

    // Landed leg: capture, the
    // engine publish lands a private
    // replacement inode, then a
    // newer ACL decision lands on it
    // before the restore.
    let dict = dir.join("landed-dictionary.txt");
    std::fs::write(&dict, "zxqdictchgbzz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o640)).unwrap();
    super::test_support::set_named_user_acl(&dict);
    let standing = super::dictionary_standing_access(&dict).unwrap();
    let landed = dir.join("landed-tmp.txt");
    std::fs::write(&landed, "zxqdictchgbzz\nzxqdictchgczz\n").unwrap();
    std::fs::set_permissions(&landed, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::rename(&landed, &dict).unwrap();
    let newer = super::test_support::set_named_user_acl_with(&dict, 6, 0);
    assert_eq!(mode_of(&dict), 0o600);
    let refused = super::restore_dictionary_access(&dict, standing);
    assert!(refused.is_err(), "landed access change aborts the restore");
    assert_eq!(
        super::test_support::acl_of(&dict),
        Some(newer),
        "newer landed ACL stands exact"
    );
    assert_eq!(mode_of(&dict), 0o600, "landed mode not widened back");
}

/// Batch 350: this app's own default
/// dictionary standing widened
/// (legacy permissive umask or
/// external chmod) is tightened back
/// to private at wiring and again on
/// a coordinated act after a fresh
/// widening, words intact — the
/// engine saver preserves the
/// standing mode (batch 334), so
/// without this the wide mode stood
/// forever wherever the folder could
/// not be tightened. A dictionary
/// wired without ownership (the
/// user's override) keeps its
/// standing mode exactly.
#[cfg(unix)]
#[test]
fn widened_app_dictionary_tightened_override_preserved() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = dictionary_wire_guard();
    let dir = super::test_support::temp_dir("dict-tighten");
    let dict = dir.join("custom-dictionary.txt");
    let mode_of = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;

    // App-owned: widened standing file
    // tightens at wiring, word intact.
    std::fs::write(&dict, "zxqdictownazz\n").unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(mode_of(&dict), 0o644, "fixture stands widened");
    let mut v = view("A zxqdictownbzz word.");
    v.wire_custom_dictionary_owned(&dict, true).unwrap();
    assert_eq!(mode_of(&dict), 0o600, "wiring tightens the app dictionary");
    assert!(
        std::fs::read_to_string(&dict)
            .unwrap()
            .contains("zxqdictownazz"),
        "standing word intact"
    );

    // Widened again while wired: the
    // next act tightens before the
    // engine save can preserve 0666.
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o666)).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    let (added, persisted) = v.add_to_dictionary("zxqdictownbzz").unwrap();
    assert_eq!(added, "zxqdictownbzz");
    assert_eq!(persisted, DictionaryPersistence::SavedToFile);
    assert_eq!(mode_of(&dict), 0o600, "act tightens the widened dictionary");
    let text = std::fs::read_to_string(&dict).unwrap();
    assert!(text.contains("zxqdictownazz") && text.contains("zxqdictownbzz"));

    // Batch 353 sibling: folder
    // widened while wired, same-path
    // rewire tightens folder and file.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    v.wire_custom_dictionary_owned(&dict, true).unwrap();
    assert_eq!(mode_of(&dir), 0o700, "rewire tightens the app folder");
    assert_eq!(mode_of(&dict), 0o600, "rewire tightens the app dictionary");

    // Override control: no ownership
    // claimed, standing 0640 survives
    // wiring and the act exactly.
    let shared = dir.join("shared-dictionary.txt");
    std::fs::write(&shared, "zxqdictownczz\n").unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o640)).unwrap();
    let mut w = view("A zxqdictowndzz word.");
    w.wire_custom_dictionary(&shared).unwrap();
    assert_eq!(mode_of(&shared), 0o640, "override mode stands at wiring");
    w.set_paragraph_selection_bytes(3, 3);
    w.add_to_dictionary("zxqdictowndzz").unwrap();
    assert_eq!(
        mode_of(&shared),
        0o640,
        "override mode preserved across the act"
    );
}

/// Batch 335: a dictionary deleted
/// externally while wired is an
/// external reset the next act
/// preserves — and the engine saver
/// recreates the missing file. That
/// recreation must stand private
/// (0600) like the file this app
/// created at wiring (batch 328),
/// not at the umask default the
/// engine saver would publish a new
/// target with. Both coordinated
/// entry points are driven over a
/// confirmed absence: an add (whose
/// sync first carries the reset)
/// and a remove.
#[cfg(unix)]
#[test]
fn dictionary_recreated_after_external_deletion_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = dictionary_wire_guard();
    let dir = super::test_support::temp_dir("dict-recreate");
    let dict = dir.join("custom-dictionary.txt");
    let mode_of = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;

    let mut v = view("A plain word.");
    v.wire_custom_dictionary(&dict).unwrap();
    let first = "zxqdictrecreateazz";
    let report = v.add_custom_dictionary_word(first).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert_eq!(mode_of(&dict), 0o600, "wired dictionary stands private");

    // External deletion, then an add: the
    // reset stands (the first word does
    // not come back) and the recreated
    // file is private, holding exactly
    // the new word's save.
    std::fs::remove_file(&dict).unwrap();
    assert!(!dict.exists(), "dictionary confirmed absent before the add");
    let second = "zxqdictrecreatebzz";
    let report = v.add_custom_dictionary_word(second).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert_eq!(
        mode_of(&dict),
        0o600,
        "recreated dictionary stands private after the add"
    );
    let standing = std::fs::read_to_string(&dict).unwrap();
    assert!(standing.contains(second), "new word landed: {standing:?}");
    assert!(
        !standing.contains(first),
        "external reset preserved, first word not resurrected: {standing:?}"
    );

    // External deletion again, then a
    // remove: the recreated file still
    // stands private and the removed
    // word does not stand in it.
    std::fs::remove_file(&dict).unwrap();
    assert!(
        !dict.exists(),
        "dictionary confirmed absent before the remove"
    );
    let report = v.remove_custom_dictionary_word(second).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert_eq!(
        mode_of(&dict),
        0o600,
        "recreated dictionary stands private after the remove"
    );
    assert!(
        !std::fs::read_to_string(&dict).unwrap().contains(second),
        "removed word does not stand in the recreated file"
    );
}

/// Batch 336: the whole config folder
/// deleted externally while wired is
/// the same external reset as the
/// deleted file (batch 335), one level
/// up. The next coordinated act must
/// recreate the folder private (0700)
/// and the dictionary private (0600)
/// and save — not stay memory-only
/// forever because the lock marker has
/// nowhere to stand, while the
/// preferences save beside it already
/// recreates its folder. A parent that
/// now stands as a regular file is
/// left exactly as it stands and the
/// act stays memory-only.
#[cfg(unix)]
#[test]
fn dictionary_folder_recreated_after_external_deletion_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = dictionary_wire_guard();
    let dir = super::test_support::temp_dir("dict-folder-recreate");
    let config = dir.join("config");
    let dict = config.join("custom-dictionary.txt");
    let mode_of = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;

    let mut v = view("A plain word.");
    v.wire_custom_dictionary(&dict).unwrap();
    let first = "zxqdictfolderazz";
    let report = v.add_custom_dictionary_word(first).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert_eq!(mode_of(&config), 0o700, "wired folder stands private");
    assert_eq!(mode_of(&dict), 0o600, "wired dictionary stands private");

    // Whole folder deleted, then an add:
    // folder and dictionary recreated
    // private, reset preserved, word
    // saved.
    std::fs::remove_dir_all(&config).unwrap();
    assert!(
        !config.exists(),
        "config folder confirmed absent before the add"
    );
    let second = "zxqdictfolderbzz";
    let report = v.add_custom_dictionary_word(second).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert_eq!(
        mode_of(&config),
        0o700,
        "recreated folder stands private after the add"
    );
    assert_eq!(
        mode_of(&dict),
        0o600,
        "recreated dictionary stands private after the add"
    );
    let standing = std::fs::read_to_string(&dict).unwrap();
    assert!(standing.contains(second), "new word landed: {standing:?}");
    assert!(
        !standing.contains(first),
        "external reset preserved, first word not resurrected: {standing:?}"
    );

    // Whole folder deleted again, then a
    // remove: same recreation, removed
    // word does not stand.
    std::fs::remove_dir_all(&config).unwrap();
    assert!(
        !config.exists(),
        "config folder confirmed absent before the remove"
    );
    let report = v.remove_custom_dictionary_word(second).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert_eq!(
        mode_of(&config),
        0o700,
        "recreated folder stands private after the remove"
    );
    assert_eq!(
        mode_of(&dict),
        0o600,
        "recreated dictionary stands private after the remove"
    );
    assert!(
        !std::fs::read_to_string(&dict).unwrap().contains(second),
        "removed word does not stand in the recreated file"
    );

    // Parent now stands as a regular
    // file: left byte-exact, act stays
    // memory-only, nothing claimed saved.
    std::fs::remove_dir_all(&config).unwrap();
    std::fs::write(&config, b"sentinel").unwrap();
    let third = "zxqdictfolderczz";
    let report = v.add_custom_dictionary_word(third).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::NotSaved);
    assert_eq!(
        std::fs::read(&config).unwrap(),
        b"sentinel",
        "standing parent file untouched"
    );
}

/// Dot PR #35 P2: persistence is an exact dictionary
/// entry under the engine loader's rules, never a
/// substring. The file holds only a longer overlapping
/// entry containing the word, and the save is forced
/// to fail (the file is corrupted after wiring, so the
/// engine's save cannot decode it and is swallowed) —
/// the add must report not-persisted, the file must be
/// untouched, and a reload must flag the word again
/// while still accepting the overlapping entry.
#[test]
fn add_to_dictionary_forced_save_failure_overlapping_entry_not_persisted() {
    let _guard = dictionary_wire_guard();
    let word = "zxqoverlapbatchzz";
    let overlapping = format!("{word}extra");
    let dir = super::test_support::temp_dir("dict-overlap");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{overlapping}\n")).unwrap();

    let mut v = view(&format!("A {word} word."));
    v.wire_custom_dictionary(&dict).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    assert!(
        squiggles(&mut v) >= 1,
        "overlapping entry does not cover the word"
    );

    // Force the engine save to fail after wiring: the
    // file still contains the word as a substring (of
    // the overlapping entry) but no longer decodes, so
    // the save is swallowed with the file unchanged.
    let mut corrupt = format!("{overlapping}\n").into_bytes();
    corrupt.push(0xff);
    std::fs::write(&dict, &corrupt).unwrap();

    let content = v.content_revision();
    let (added, persisted) = v.add_to_dictionary(word).unwrap();
    assert_eq!(added, word);
    assert_eq!(
        persisted,
        DictionaryPersistence::NotSaved,
        "forced save failure + overlapping entry is not persistence"
    );
    assert_eq!(squiggles(&mut v), 0, "word still accepted in memory");
    assert_eq!(v.content_revision(), content, "content unmoved");
    assert!(!v.dirty() && !v.can_undo(), "adding is not an edit");
    assert_eq!(
        std::fs::read(&dict).unwrap(),
        corrupt,
        "failed save left the file byte-identical"
    );

    // Reload: restore the overlapping-only file, drop
    // the in-memory word, and wire a fresh view — the
    // word squiggles again (it never persisted), the
    // overlapping entry is accepted.
    std::fs::write(&dict, format!("{overlapping}\n")).unwrap();
    v.remove_from_dictionary(word).unwrap();
    let mut reopened = view(&format!("A {word} and {overlapping} here."));
    reopened.wire_custom_dictionary(&dict).unwrap();
    assert!(
        squiggles(&mut reopened) >= 1,
        "word flags again after reload"
    );
    let overlapping_at = 2 + word.len() + " and ".len();
    reopened.set_paragraph_selection_bytes(overlapping_at + 2, overlapping_at + 2);
    assert_eq!(
        reopened.proofing_issue().unwrap(),
        None,
        "overlapping entry itself reloads and is accepted"
    );

    // Clean the process-global dictionary back up.
    reopened.remove_from_dictionary(&overlapping).unwrap();
}

/// Dot PR #35 P2, loader rules directly: exact entries
/// count in every encoding the engine loader reads,
/// with its trim/case normalization; overlapping,
/// multi-word, malformed, and missing files do not.
#[test]
fn dictionary_file_contains_exact_loader_entries_only() {
    let word = "zxqexactbatchzz";
    let dir = super::test_support::temp_dir("dict-exact");
    let dict = dir.join("custom-dictionary.txt");
    let contains = |bytes: &[u8]| {
        std::fs::write(&dict, bytes).unwrap();
        DocumentView::dictionary_file_contains(&dict, word)
    };

    // Exact entry, with the loader's trim + lowercase.
    assert!(contains(
        format!("  {}  \n", word.to_uppercase()).as_bytes()
    ));
    assert!(contains(format!("other\n{word}\n").as_bytes()));
    // Overlapping entries and multi-word lines are not
    // the word, however much they contain it.
    assert!(!contains(format!("{word}extra\n").as_bytes()));
    assert!(!contains(format!("extra{word}\n").as_bytes()));
    assert!(!contains(format!("{word} extra\n").as_bytes()));
    // Encodings the loader reads: UTF-16LE/BE with BOM
    // and BOM-less UTF-16LE.
    let utf16 = |big_endian: bool, bom: &[u8]| {
        let mut bytes = bom.to_vec();
        for u in format!("{word}\r\n").encode_utf16() {
            bytes.extend_from_slice(&if big_endian {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            });
        }
        bytes
    };
    assert!(contains(&utf16(false, &[0xFF, 0xFE])), "UTF-16LE BOM");
    assert!(contains(&utf16(true, &[0xFE, 0xFF])), "UTF-16BE BOM");
    assert!(contains(&utf16(false, &[])), "BOM-less UTF-16LE");
    // Malformed and missing files reload as nothing.
    let mut malformed = format!("{word}\n").into_bytes();
    malformed.push(0xff);
    assert!(!contains(&malformed), "undecodable file");
    assert!(
        !DocumentView::dictionary_file_contains(&dir.join("missing.txt"), word),
        "missing file"
    );

    // A non-UTF-8 dictionary path is refused before
    // anything is created or wired (lossy wiring could
    // name a different file).
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bad = dir.join(std::ffi::OsStr::from_bytes(b"dict-\xff.txt"));
        let mut v = view("Plain text here.");
        let err = v.wire_custom_dictionary(&bad).unwrap_err();
        assert!(err.contains("non-UTF-8"), "honest refusal: {err}");
        assert!(!bad.exists(), "refusal creates nothing");
        assert_eq!(v.custom_dictionary_path(), None, "nothing claimed wired");
    }
}

#[test]
fn next_proofing_issue_selects_each_issue() {
    let mut v = view("The quik browm fox.");
    let first = v.next_proofing_issue().unwrap().expect("first issue");
    assert_eq!(first.text, "quik");
    assert_eq!(v.selected_text(), "quik", "issue selected (F7)");
    assert!(!v.dirty() && !v.can_undo(), "navigation is not an edit");
    let second = v.next_proofing_issue().unwrap().expect("second issue");
    assert_eq!(second.text, "browm");
    assert_eq!(v.selected_text(), "browm");
    // Wraps to the first issue rather than reporting done
    // while issues remain.
    let wrapped = v.next_proofing_issue().unwrap().expect("wraps");
    assert_eq!(wrapped.text, "quik");

    let mut clean = view("The quick brown fox.");
    assert_eq!(clean.next_proofing_issue().unwrap(), None, "check complete");
}

#[test]
fn proofing_issue_range_names_the_occurrence_not_the_caret() {
    // Batch 91: the bridge used to drop the engine's
    // flagged range, so two occurrences of one word
    // were indistinguishable and a moved underline
    // hid behind unchanged text. The range now rides
    // on the issue: identical text and ordered
    // suggestions, different ranges per occurrence,
    // and the range stands wherever inside the word
    // the caret asks from.
    let mut v = view("quik and quik.");
    v.set_paragraph_selection_bytes(1, 1);
    let first = v.proofing_issue().unwrap().expect("first quik flagged");
    assert_eq!(
        (first.start.clone(), first.end.clone()),
        (Pos::body(0, 0), Pos::body(0, 4)),
        "first occurrence range exact"
    );
    assert!(
        first.suggestions.len() >= 2,
        "a secondary suggestion stands: {:?}",
        first.suggestions
    );
    v.set_paragraph_selection_bytes(11, 11);
    let second = v.proofing_issue().unwrap().expect("second quik flagged");
    assert_eq!(
        (second.start.clone(), second.end.clone()),
        (Pos::body(0, 9), Pos::body(0, 13)),
        "second occurrence range exact"
    );
    assert_eq!(second.text, first.text);
    assert_eq!(
        second.suggestions, first.suggestions,
        "same word, same ordered suggestions; only the range tells them apart"
    );
    // Asking from another caret inside the same word
    // reports the same whole issue, range included —
    // the range is the word's, never the caret's.
    v.set_paragraph_selection_bytes(9, 9);
    assert_eq!(v.proofing_issue().unwrap(), Some(second.clone()));
    v.set_paragraph_selection_bytes(13, 13);
    assert_eq!(v.proofing_issue().unwrap(), Some(second));
    // F7 selects exactly the range the issue names.
    v.set_paragraph_selection_bytes(0, 0);
    let selected = v.next_proofing_issue().unwrap().expect("F7 finds quik");
    assert_eq!(selected, first);
    assert_eq!(
        v.paragraph_selection_bytes(),
        (selected.start.off, selected.end.off),
        "the F7 selection is the flagged range"
    );

    // A reply without a sane range is no issue at
    // all: missing, reversed, and paragraph-spanning
    // ranges refuse rather than dress a guessed range
    // up as the engine's.
    let reply = |start: serde_json::Value, end: serde_json::Value| {
        serde_json::json!({
            "text": "quik", "kind": "spelling", "message": "",
            "suggestions": ["quick"], "lang": "en-US",
            "start": start, "end": end,
        })
    };
    let pos =
        |block: u64, off: u64| serde_json::json!({ "story": "body", "path": [block], "off": off });
    assert!(DocumentView::parse_proofing_issue(&reply(pos(0, 0), pos(0, 4))).is_some());
    assert_eq!(
        DocumentView::parse_proofing_issue(&serde_json::json!({
            "text": "quik", "kind": "spelling", "suggestions": ["quick"],
        })),
        None,
        "no range, no issue"
    );
    assert_eq!(
        DocumentView::parse_proofing_issue(&reply(pos(0, 4), pos(0, 0))),
        None,
        "reversed range refused"
    );
    assert_eq!(
        DocumentView::parse_proofing_issue(&reply(pos(0, 0), pos(1, 4))),
        None,
        "paragraph-spanning range refused"
    );
}

#[test]
fn proofing_issue_range_shape_and_story_refuse_guessed_endpoints() {
    // Batch 92 (the batch-91 Dot P3): the range
    // fixture covered absent, reversed, and
    // paragraph-spanning ranges, but not a present
    // endpoint that does not decode as a `Pos`, nor
    // endpoints in different stories at the same
    // path and offsets. A regression that guessed a
    // default endpoint after a decode error, or
    // dropped the story comparison and compared
    // path and offsets only, would have passed it.
    // The check is shape, order, and same-paragraph
    // only: both endpoints decode exact, start not
    // after end, one story and one path.
    let reply = |start: serde_json::Value, end: serde_json::Value| {
        serde_json::json!({
            "text": "quik", "kind": "spelling", "message": "",
            "suggestions": ["quick"], "lang": "en-US",
            "start": start, "end": end,
        })
    };
    let body = |off: u64| serde_json::json!({ "story": "body", "path": [0], "off": off });
    let part =
        |id: u64, off: u64| serde_json::json!({ "story": { "part": id }, "path": [0], "off": off });

    // Positive controls first, so the refusals below
    // cannot pass by rejecting everything: a body
    // range and a same-part range both parse, exact.
    let issue =
        DocumentView::parse_proofing_issue(&reply(body(0), body(4))).expect("body range parses");
    assert_eq!((issue.start, issue.end), (Pos::body(0, 0), Pos::body(0, 4)));
    let issue = DocumentView::parse_proofing_issue(&reply(part(7, 0), part(7, 4)))
        .expect("same-part range parses");
    assert_eq!(
        (issue.start, issue.end),
        (
            Pos::new(StoryRef::Part(7), wordcraft_engine::doc::Path(vec![0]), 0),
            Pos::new(StoryRef::Part(7), wordcraft_engine::doc::Path(vec![0]), 4),
        ),
        "a part story is carried exact, not refused or flattened to body"
    );

    // Present but unparseable endpoints, in either
    // seat: no issue, never a guessed default
    // standing in for the endpoint that failed.
    let unparseable: Vec<(&str, serde_json::Value)> = vec![
        ("a bare string", serde_json::json!("quik")),
        ("a bare number", serde_json::json!(4)),
        ("null", serde_json::Value::Null),
        (
            "no offset",
            serde_json::json!({ "story": "body", "path": [0] }),
        ),
        ("no story", serde_json::json!({ "path": [0], "off": 0 })),
        (
            "offset as string",
            serde_json::json!({ "story": "body", "path": [0], "off": "4" }),
        ),
        (
            "negative offset",
            serde_json::json!({ "story": "body", "path": [0], "off": -1 }),
        ),
        (
            "path as string",
            serde_json::json!({ "story": "body", "path": "0", "off": 0 }),
        ),
        (
            "negative path index",
            serde_json::json!({ "story": "body", "path": [-1], "off": 0 }),
        ),
        (
            "unknown story",
            serde_json::json!({ "story": "nowhere", "path": [0], "off": 0 }),
        ),
        (
            "part id as string",
            serde_json::json!({ "story": { "part": "7" }, "path": [0], "off": 0 }),
        ),
    ];
    for (label, bad) in &unparseable {
        assert_eq!(
            DocumentView::parse_proofing_issue(&reply(bad.clone(), body(4))),
            None,
            "unparseable start ({label}) is no issue"
        );
        assert_eq!(
            DocumentView::parse_proofing_issue(&reply(body(0), bad.clone())),
            None,
            "unparseable end ({label}) is no issue"
        );
    }

    // Different stories at the identical path and
    // offsets are different paragraphs: the story
    // comparison, not path or offset, refuses them.
    for (label, start, end) in [
        ("body to part", body(0), part(7, 4)),
        ("part to body", part(7, 0), body(4)),
        ("part to other part", part(7, 0), part(8, 4)),
    ] {
        assert_eq!(
            DocumentView::parse_proofing_issue(&reply(start, end)),
            None,
            "cross-story range ({label}) refused"
        );
    }
}

#[test]
fn proofing_issue_fields_refuse_defaulted_or_dropped_values() {
    // Batch 93: the range was held exact (batches
    // 91–92) while the rest of the reply was not —
    // a missing or mistyped `message` or `lang`
    // defaulted to empty, a missing or mistyped
    // `suggestions` defaulted to an empty list,
    // and a non-text suggestion was dropped,
    // silently renumbering the panel's picks. The
    // engine always sends all three, so anything
    // else is a malformed reply: no issue, never
    // an issue with invented or dropped fields.
    let reply = || {
        serde_json::json!({
            "text": "quik", "kind": "spelling",
            "message": "Not in the dictionary",
            "suggestions": ["quick", "quirk"], "lang": "en-US",
            "start": { "story": "body", "path": [0], "off": 0 },
            "end": { "story": "body", "path": [0], "off": 4 },
        })
    };

    // Positive controls first, exact: the full
    // reply, and the empty values the engine
    // itself sends — a spelling issue's empty
    // message, an empty suggestion list, and the
    // empty tag of a language with no code — so
    // the refusals cannot pass by rejecting
    // everything or by treating empty as absent.
    let issue = DocumentView::parse_proofing_issue(&reply()).expect("full reply parses");
    assert_eq!(issue.message, "Not in the dictionary");
    assert_eq!(issue.suggestions, ["quick", "quirk"]);
    assert_eq!(issue.language, "en-US");
    let mut empty = reply();
    empty["message"] = serde_json::json!("");
    empty["suggestions"] = serde_json::json!([]);
    empty["lang"] = serde_json::json!("");
    let issue = DocumentView::parse_proofing_issue(&empty).expect("empty values parse");
    assert_eq!(issue.message, "");
    assert!(issue.suggestions.is_empty());
    assert_eq!(issue.language, "");

    // Each field missing or mistyped refuses,
    // one field at a time off the valid reply.
    for field in ["message", "suggestions", "lang"] {
        let mut missing = reply();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            DocumentView::parse_proofing_issue(&missing),
            None,
            "missing {field} is no issue"
        );
        for (label, bad) in [
            ("null", serde_json::Value::Null),
            ("a number", serde_json::json!(4)),
            ("a bool", serde_json::json!(true)),
            ("an object", serde_json::json!({ "value": "quick" })),
        ] {
            let mut mistyped = reply();
            mistyped[field] = bad;
            assert_eq!(
                DocumentView::parse_proofing_issue(&mistyped),
                None,
                "{field} as {label} is no issue"
            );
        }
    }
    // The two text fields also refuse a list, and
    // the list refuses a bare string — the shapes
    // a defaulting parse would have papered over.
    for field in ["message", "lang"] {
        let mut mistyped = reply();
        mistyped[field] = serde_json::json!(["en-US"]);
        assert_eq!(
            DocumentView::parse_proofing_issue(&mistyped),
            None,
            "{field} as a list is no issue"
        );
    }
    let mut mistyped = reply();
    mistyped["suggestions"] = serde_json::json!("quick");
    assert_eq!(
        DocumentView::parse_proofing_issue(&mistyped),
        None,
        "suggestions as a bare string is no issue"
    );

    // A non-text suggestion refuses in any seat —
    // first, middle, or last — never dropped so
    // the surviving picks renumber.
    for (label, suggestions) in [
        ("first", serde_json::json!([null, "quick", "quirk"])),
        ("middle", serde_json::json!(["quick", 4, "quirk"])),
        ("last", serde_json::json!(["quick", "quirk", true])),
        ("only", serde_json::json!([{ "text": "quick" }])),
    ] {
        let mut dropped = reply();
        dropped["suggestions"] = suggestions;
        assert_eq!(
            DocumentView::parse_proofing_issue(&dropped),
            None,
            "non-text suggestion ({label}) is no issue"
        );
    }
}

/// Every mutating proofing act, refused in a
/// read-only document (batch 90): each error must
/// name its own engine command and the protection,
/// so a refusal learned before anything runs shows
/// the same reason the guard's own run would. With
/// `suggestion` absent only the language and
/// do-not-check acts run — applying a suggestion
/// needs the caret on a flagged word, and at a
/// plain caret its bridge refusal ("no issue")
/// never reaches the guard, so claiming it there
/// would pin nothing. A seeded redo stack is
/// checked after every act, not only at the end,
/// so no single refusal can clear it behind the
/// others.
fn refused_proofing_acts(v: &mut DocumentView, suggestion: Option<&str>, seeded_redo: bool) {
    let acts = if suggestion.is_some() { 3 } else { 2 };
    for act in 0..acts {
        let (command, result) = match act {
            0 => ("review.language", v.set_proofing_language("en-GB")),
            1 => ("review.language", v.set_no_proof(true)),
            _ => (
                "review.applySuggestion",
                v.apply_suggestion("quik", suggestion.expect("suggestion act")),
            ),
        };
        let err = result.unwrap_err();
        assert!(
            err.contains(command) && err.contains("protected"),
            "{command}: {err}"
        );
        if seeded_redo {
            assert!(v.can_redo(), "refused {command} keeps the seeded redo");
        }
    }
}

#[test]
fn refused_proofing_acts_keep_autocap_pronoun_continuation() {
    // Batch 90 (the batch-68 class, beside batch
    // 85's formatting acts and batch 86's picture
    // acts): the AutoCorrect continuation behind an
    // auto-capitalised `I ` — Backspace restores
    // the lowercase `i` the user typed — is
    // engine-private state no snapshot covers. The
    // proofing language and do-not-check acts ran
    // straight into the protected guard, so a
    // refusal that changed nothing ate the reversal
    // and the Backspace after it left `I` standing.
    // The guard's refusal is now asked for at the
    // standing selection before either runs, and
    // the reversal survives both. Applying a
    // suggestion is pinned by the seeded-redo and
    // mixed-exception cases below: it needs the
    // caret on a flagged word, and a caret standing
    // behind `I ` has no issue to apply.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "I Tail",
        "AutoCorrect capitalised the pronoun"
    );
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let proofing = v.proofing_state();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_proofing_acts(&mut v, None, false);
    assert_eq!(v.paragraph_text(), "I Tail", "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret exact"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(
        v.proofing_state(),
        proofing,
        "refusals keep language and do-not-check exact"
    );
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused proofing acts"
    );
}

#[test]
fn refused_proofing_acts_keep_seeded_redo() {
    // Batch 90 (the batch-82/83 lesson): the
    // autocap case above snapshots `can_redo` after
    // fresh typing, so it stands false throughout —
    // a refusal that cleared a populated redo stack
    // would pass it, and it cannot reach the
    // suggestion act at all. Here the caret stands
    // on the flagged word, the redo stack is seeded
    // first (an edit made and undone, `can_redo`
    // true), all three refused proofing acts run
    // against it in a read-only document, and the
    // consumers are Redo itself and then the
    // refused suggestion: Redo must still apply
    // exactly the undone edit, whole body compared
    // against the body captured right after the
    // original edit, not a substring, and the
    // suggestion then lands on the same word.
    let mut v = view("The quik brown fox.");
    v.set_paragraph_selection_bytes(5, 5);
    let issue = v.proofing_issue().unwrap().expect("quik is an issue");
    assert_eq!(issue.text, "quik");
    let suggestion = issue.suggestions[0].clone();
    v.set_paragraph_selection_bytes(0, 0);
    let unseeded = v.paragraph_text();
    v.insert_text("Seed ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "Seed The quik brown fox.",
        "the seeded edit lands"
    );
    let seeded = v.paragraph_text();
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo seeded");
    assert_eq!(
        v.paragraph_text(),
        unseeded,
        "undo took the seeded edit back, exactly"
    );
    // Back onto the flagged word for the acts.
    v.set_paragraph_selection_bytes(5, 5);
    assert!(v.can_redo(), "moving the caret keeps the seeded redo");
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let proofing = v.proofing_state();
    let flagged = squiggles(&mut v);
    assert!(flagged >= 1, "quik flagged before the refusals");
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_proofing_acts(&mut v, Some(&suggestion), true);
    assert!(v.can_redo(), "refused proofing acts keep the seeded redo");
    assert_eq!(v.paragraph_text(), unseeded, "refusals edit nothing");
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(
        v.proofing_state(),
        proofing,
        "refusals keep language and do-not-check exact"
    );
    assert_eq!(
        squiggles(&mut v),
        flagged,
        "the flagged word still squiggles exactly as before"
    );
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Redo still applies exactly the
    // undone edit, in the body that stood through
    // the refusals.
    v.redo().unwrap();
    assert_eq!(
        v.paragraph_text(),
        seeded,
        "redo reapplies the seeded edit exactly, whole body, nothing twice"
    );
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
    // And the refused suggestion lands on the same
    // word once protection lifts (quik now stands
    // at bytes 9..13, behind the seeded prefix).
    v.set_paragraph_selection_bytes(10, 10);
    v.apply_suggestion("quik", &suggestion).unwrap();
    assert_eq!(
        v.paragraph_text(),
        format!("Seed The {suggestion} brown fox."),
        "the refused suggestion lands exactly after the refusals"
    );
    assert_eq!(squiggles(&mut v), 0, "fixed word no longer flagged");
}

#[test]
fn refused_proofing_acts_keep_pending_caret_format() {
    // Batch 90, the batch-85 Dot P3 lesson applied
    // up front: the autocap and seeded-redo
    // fixtures check text and proofing state, but a
    // refusal that cleared pending caret formatting
    // without touching those would pass them — and
    // the next typed character would lose its
    // style. Seed non-default pending formatting at
    // a collapsed caret, refuse the language and
    // do-not-check acts read-only (the suggestion
    // act needs a flagged word at the caret, which
    // a pending-format caret between words has not
    // got), then type: the inserted run must carry
    // the pending format exactly, and the text
    // after it keeps its own.
    let mut v = view("Tail");
    let original = v.font_state();
    v.toggle_bold().unwrap();
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    assert_eq!(v.paragraph_text(), "Tail", "pending edits no text");
    let (format, font, proofing) = v.toolbar_state();
    assert!(format.bold && !format.italic && !format.underline);
    assert_eq!(
        font,
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
            underline_color: Some(FontColor::Auto),
        },
        "pending state seeded at the caret"
    );
    let content = v.content_revision();
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_proofing_acts(&mut v, None, false);
    assert_eq!(v.paragraph_text(), "Tail", "refusals edit nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    let (format_after, font_after, proofing_after) = v.toolbar_state();
    assert_eq!(format_after, format, "refusals keep pending B/I/U");
    assert_eq!(font_after, font, "refusals keep pending font state");
    assert_eq!(
        proofing_after, proofing,
        "refusals keep pending language and do-not-check exact"
    );
    v.session.doc.settings.protection = None;
    // The consumer: the next typed character takes
    // the pending format the refusals stood through.
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "XTail");
    v.set_paragraph_selection_bytes(0, 1);
    assert_eq!(v.selected_text(), "X");
    let (typed_format, typed_font, _) = v.toolbar_state();
    assert_eq!(typed_format, format, "typed run keeps pending B/I/U");
    assert_eq!(typed_font, font, "typed run keeps pending font state");
    v.set_paragraph_selection_bytes(1, 5);
    assert_eq!(v.selected_text(), "Tail");
    assert_eq!(v.font_state(), original, "existing text keeps its format");
}

#[test]
fn proofing_acts_inside_editable_exception_land_and_outside_refuse_exactly() {
    // Batch 90 (the batch-88 lesson): the fixtures
    // above pin a blanket read-only refusal and
    // unprotected success, so a preflight that
    // rejected every proofing command in a
    // protected document — editable exception or
    // not — would pass them, and the
    // outside-exception path (the probe lets the
    // act through because an exception the author
    // may edit stands, the engine run changes the
    // word, and the protected post-check refuses
    // it late) was never read back. Here one
    // flagged word stands inside an editable
    // exception and one outside it: all three acts
    // land inside with exact readback, all three
    // refuse outside with the post-check wording
    // and exact readback after each one, and the
    // inside word is still editable after the
    // outside refusals.
    let mut v = view("The quik fox.\nThe quik hare.");

    // The first paragraph stays editable for
    // everyone; the second stands outside.
    v.session.sel = Selection {
        anchor: Pos::body(0, 0),
        focus: Pos::body(1, 0),
    };
    v.run("review.restrict", serde_json::json!({ "exception": "add" }))
        .unwrap();
    v.run("review.restrict", serde_json::json!({ "mode": "readOnly" }))
        .unwrap();
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("readOnly"),
        "mixed protection stands"
    );

    // Inside the exception every act lands. The
    // exception's start marker is one 3-byte object
    // character before "The", so the flagged word
    // stands at bytes 7..11 and byte 8 is inside it.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(8, 8);
    let issue = v.proofing_issue().unwrap().expect("inside quik flagged");
    assert_eq!(issue.text, "quik");
    assert_eq!(
        (issue.start.clone(), issue.end.clone()),
        (Pos::body(0, 7), Pos::body(0, 11)),
        "inside flagged range exact, marker included in the offsets"
    );
    assert!(!issue.suggestions.is_empty(), "suggestions offered inside");
    let mut content = v.content_revision();
    v.set_proofing_language("en-US").unwrap();
    assert!(v.content_revision() > content, "language pick lands inside");
    content = v.content_revision();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-US"),
        "inside word carries the picked language"
    );
    assert!(!v.proofing_state().no_proof);
    v.set_no_proof(true).unwrap();
    assert!(v.content_revision() > content, "do-not-check lands inside");
    content = v.content_revision();
    assert!(v.proofing_state().no_proof, "inside word not checked");
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-US"),
        "do-not-check leaves the language standing"
    );
    v.set_proofing_language("en-GB").unwrap();
    assert!(
        v.content_revision() > content,
        "second language pick lands inside"
    );
    content = v.content_revision();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-GB"));
    assert!(
        !v.proofing_state().no_proof,
        "language pick clears do-not-check inside"
    );
    // The en-GB pick re-proofs the word, and its
    // suggestion list is that dictionary's own —
    // the pick applied is read fresh from the
    // issue as it now stands.
    let issue = v
        .proofing_issue()
        .unwrap()
        .expect("inside quik still flagged");
    assert_eq!(issue.text, "quik");
    let suggestion = issue.suggestions[0].clone();
    v.apply_suggestion("quik", &suggestion).unwrap();
    assert!(v.content_revision() > content, "suggestion lands inside");
    assert_eq!(
        v.paragraph_text(),
        format!("The {suggestion} fox."),
        "inside word fixed exactly"
    );
    assert!(squiggles(&mut v) >= 1, "the outside word still squiggles");

    // Outside the exception every act refuses
    // late, with the post-check wording — never
    // the blanket protected wording, which would
    // mean the exception was ignored — and the
    // word, body, selection, proofing state, and
    // history stand exact after each refusal.
    v.nav("caret.paraDown", false).unwrap();
    // The exception's end marker is one 3-byte
    // object character at this paragraph's head
    // too, so the flagged word stands at bytes
    // 7..11 and byte 8 is inside it.
    v.set_paragraph_selection_bytes(8, 8);
    assert_eq!(v.paragraph_text(), "The quik hare.");
    let body = v.session.doc.plain_text(StoryRef::Body);
    let paragraph = v.paragraph_text();
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let redo = v.can_redo();
    let proofing = v.proofing_state();
    // The outside word carries no pick of its own
    // and reports the document default (en-US),
    // whatever the inside picks were — distinct
    // from the en-GB pick refused below, so a
    // refusal that landed would move this
    // readback. Its suggestion is likewise read
    // fresh under its own standing language, not
    // borrowed from the inside word's en-GB list.
    assert_eq!(
        proofing.language.as_deref(),
        Some("en-US"),
        "outside word reports the document default"
    );
    assert!(!proofing.no_proof, "outside word is checked");
    let issue = v.proofing_issue().unwrap().expect("outside quik flagged");
    assert_eq!(issue.text, "quik");
    // Batch 91 (the batch-90 Dot P3): the squiggle
    // count alone cannot see a refusal that moves
    // the underline or drops a secondary suggestion
    // while keeping the first, so the whole issue —
    // flagged range and the ordered suggestion list
    // included — is pinned here and re-read exact
    // after every refusal below. At least two
    // suggestions must stand, or dropping the
    // secondary one would pin nothing.
    assert_eq!(
        (issue.start.clone(), issue.end.clone()),
        (Pos::body(1, 7), Pos::body(1, 11)),
        "outside flagged range exact, end marker included in the offsets"
    );
    assert!(
        issue.suggestions.len() >= 2,
        "a secondary suggestion stands to be dropped: {:?}",
        issue.suggestions
    );
    let outside_issue = issue.clone();
    let outside_suggestion = issue.suggestions[0].clone();
    let flagged = squiggles(&mut v);
    assert!(flagged >= 1, "outside quik flagged before the refusals");
    v.session.also_selected = vec![Pos::body(0, 0)];
    for act in 0..3 {
        let (command, result) = match act {
            0 => ("review.language", v.set_proofing_language("en-GB")),
            1 => ("review.language", v.set_no_proof(true)),
            _ => (
                "review.applySuggestion",
                v.apply_suggestion("quik", &outside_suggestion),
            ),
        };
        let err = result.unwrap_err();
        assert!(
            err.contains(command) && err.contains("only the editable regions"),
            "{command}: {err}"
        );
        assert_eq!(
            v.session.doc.plain_text(StoryRef::Body),
            body,
            "refused {command} edits nothing"
        );
        assert_eq!(v.paragraph_text(), paragraph);
        assert_eq!(
            v.paragraph_selection_bytes(),
            selection,
            "refused {command} leaves the caret exact"
        );
        assert_eq!(v.save_selection(), saved, "saved selection stays exact");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert_eq!(v.paint_generation(), paint, "refusal repaints nothing");
        assert_eq!(v.edits_since_save(), edits, "refusal save-counts nothing");
        assert_eq!(v.dirty(), dirty, "refusal keeps dirty");
        assert_eq!(v.can_undo(), undo, "refusal keeps undo");
        assert_eq!(v.can_redo(), redo, "refusal keeps redo");
        assert_eq!(
            v.proofing_state(),
            proofing,
            "refused {command} keeps language and do-not-check exact"
        );
        assert_eq!(
            squiggles(&mut v),
            flagged,
            "refused {command} keeps the squiggle exact"
        );
        assert_eq!(
            v.proofing_issue().unwrap(),
            Some(outside_issue.clone()),
            "refused {command} keeps the flagged range and the ordered \
             suggestions exact, not only the first suggestion"
        );
        assert_eq!(
            v.session.also_selected,
            vec![Pos::body(0, 0)],
            "the secondary selection stands through the refusal"
        );
    }
    v.session.also_selected.clear();
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("readOnly"),
        "the outside refusals lift no protection"
    );

    // The consumer: the inside word kept its fix
    // through the outside refusals and is still
    // editable — the exception survived them. The
    // marker and "The " precede it, so byte 8
    // stands inside the fixed word.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(8, 8);
    assert_eq!(
        v.paragraph_text(),
        format!("The {suggestion} fox."),
        "inside fix stands exact through the outside refusals"
    );
    v.set_no_proof(true).unwrap();
    assert!(
        v.proofing_state().no_proof,
        "inside word still editable after the outside refusals"
    );
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(8, 8);
    assert_eq!(
        v.paragraph_text(),
        "The quik hare.",
        "the outside word stands exact through it all"
    );
    assert_eq!(v.proofing_state(), proofing);
    assert_eq!(
        v.proofing_issue().unwrap(),
        Some(outside_issue),
        "the outside range and ordered suggestions stand through the inside edit too"
    );
    // Once protection lifts, the refused suggestion
    // lands on that same outside word.
    v.session.doc.settings.protection = None;
    v.apply_suggestion("quik", &outside_suggestion).unwrap();
    assert_eq!(
        v.paragraph_text(),
        format!("The {outside_suggestion} hare."),
        "the refused suggestion lands outside once protection lifts"
    );
    assert_eq!(squiggles(&mut v), 0, "no flagged word remains");
}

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
//! cleaned by
//! the engine's own rule, and loading or
//! restoring books no dirty flag, content
//! revision, or undo step.

use super::*;

/// A fresh temporary folder per test, removed
/// on drop — tests never touch real config.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!(
            "wc-prefs-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn preferences(&self) -> PathBuf {
        self.0.join("wordcraft-gpui").join("preferences.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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
    let beside: Vec<_> = std::fs::read_dir(&dir.0)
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
    std::fs::create_dir_all(&dir.0).unwrap();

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
    std::os::unix::fs::symlink(&dir.0, &path).unwrap();
    let PreferencesLoad::Unusable(reason) = load_preferences(&path) else {
        panic!("a link to a directory is unusable");
    };
    assert!(reason.contains("is a directory"), "{reason}");
    let err = save_preferences(&path, &Preferences::default()).unwrap_err();
    assert!(err.contains("is a directory"), "{err}");
    assert_eq!(std::fs::read_link(&path).unwrap(), dir.0);
}

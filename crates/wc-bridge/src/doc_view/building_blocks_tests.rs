//! Batch 40 tests: building blocks panel engine
//! (engine `insert.quickParts` / `insert.autoText`)
//! through the bridge API the shell uses. Read
//! honesty (session and document stores as they
//! stand, galleries apart, reading never mutating
//! and a protected document still listing), save
//! honesty (selection required, names checked,
//! replace reported, a document save undoable and
//! kept in the file, a session save neither), and
//! insert / delete honesty (whole-row
//! re-verification, the session shadow refused,
//! a later duplicate refused instead of landing
//! on the first entry, duplicates counted,
//! stale rows and protected refusals change
//! nothing) and the list limit (the 10,000th
//! save lands, a new name past it refuses
//! before mutating, replacing at the limit
//! stands allowed) are all pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b40".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

/// Select `text`'s first occurrence in the body.
fn select(v: &mut DocumentView, text: &str) {
    let start = body_text(v).find(text).unwrap();
    v.set_paragraph_selection_bytes(start, start + text.len());
    assert!(v.has_selection());
}

fn session_row(state: &BuildingBlocksState, name: &str) -> BuildingBlockRow {
    state
        .session
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no session block {name:?} in {state:?}"))
        .clone()
}

fn document_row(state: &BuildingBlocksState, name: &str) -> BuildingBlockRow {
    state
        .document
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no document block {name:?} in {state:?}"))
        .clone()
}

/// A document glossary entry as an imported file
/// might carry it, pushed straight into the
/// glossary the way the engine reads it.
fn glossary_entry(
    v: &mut DocumentView,
    name: &str,
    gallery: &str,
    category: &str,
    description: &str,
    text: &str,
) {
    v.session
        .doc
        .glossary
        .push(wordcraft_engine::doc::BuildingBlock {
            name: name.into(),
            gallery: gallery.into(),
            category: category.into(),
            description: description.into(),
            blocks: vec![std::sync::Arc::new(wordcraft_engine::doc::Block::Para(
                wordcraft_engine::doc::Paragraph::with_text(
                    text,
                    wordcraft_engine::doc::CharProps::default(),
                ),
            ))],
            ..Default::default()
        });
}

#[test]
fn read_lists_both_stores_without_mutating() {
    let mut v = view("Kind regards, Ann");
    select(&mut v, "Kind regards, Ann");
    v.save_building_block("Closing", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    glossary_entry(
        &mut v,
        "Signature",
        "docParts",
        "General",
        "Sign-off",
        "Ann",
    );
    glossary_entry(&mut v, "Disclaimer", "autoTxt", "Legal", "", "No warranty.");
    v.set_paragraph_selection_bytes(2, 2);
    let revision = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.gallery, BuildingBlockGallery::QuickParts);
    assert!(!state.has_selection);
    assert_eq!(state.session.len(), 1);
    assert_eq!(session_row(&state, "Closing").category, "");
    assert_eq!(state.document.len(), 1);
    let signature = document_row(&state, "Signature");
    assert_eq!(signature.category, "General");
    assert_eq!(signature.description, "Sign-off");
    // The AutoText gallery lists its own document
    // entries; the one session store stands in
    // both listings, as the engine keeps it.
    let autotext = v
        .building_blocks_state(BuildingBlockGallery::AutoText)
        .unwrap();
    assert_eq!(autotext.document.len(), 1);
    assert_eq!(document_row(&autotext, "Disclaimer").category, "Legal");
    assert_eq!(autotext.session.len(), 1);
    // Reading is pure: no revision, dirty, or
    // selection move. (The session save above
    // booked no undo step either; the glossary
    // entries were pushed by the test itself.)
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.paragraph_selection_bytes(), selection);
}

#[test]
fn save_session_block_is_no_edit_and_inserts() {
    let mut v = view("Kind regards, Ann");
    select(&mut v, "Kind regards, Ann");
    let revision = v.content_revision();
    let report = v
        .save_building_block("  Closing  ", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    // The trimmed name is the name stored.
    assert_eq!(report.name, "Closing");
    assert_eq!(report.where_, BuildingBlockWhere::Session);
    assert!(!report.replaced);
    // A session save is no document edit: no
    // revision, dirty flag, or undo step, and the
    // selection stands where it was.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.selected_text(), "Kind regards, Ann");
    // Insert at the document end.
    v.nav("caret.docEnd", false).unwrap();
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert!(!state.has_selection);
    v.insert_building_block(&session_row(&state, "Closing"))
        .unwrap();
    assert!(
        body_text(&v).trim_end().ends_with("Kind regards, Ann"),
        "{}",
        body_text(&v)
    );
    // One undo step takes the insert back; the
    // session block itself stands.
    assert!(v.can_undo());
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "Kind regards, Ann");
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.session.len(), 1);
}

#[test]
fn save_document_block_is_undoable_and_kept_in_the_file() {
    let mut v = view("Kind regards, Ann");
    select(&mut v, "Kind regards, Ann");
    let report = v
        .save_building_block("Closing", BuildingBlockGallery::AutoText, true)
        .unwrap();
    assert_eq!(report.where_, BuildingBlockWhere::Document);
    assert!(!report.replaced);
    assert!(v.dirty());
    assert!(v.can_undo());
    let state = v
        .building_blocks_state(BuildingBlockGallery::AutoText)
        .unwrap();
    assert_eq!(document_row(&state, "Closing").category, "General");
    assert!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .is_empty()
    );
    // Kept in the file: save and reopen, the
    // entry stands in its gallery.
    let dir = std::env::temp_dir().join(format!("wc-bridge-blocks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Closing.docx");
    v.save_to(&path).unwrap();
    let reopened = DocumentView::open_path(&path).unwrap();
    let state = reopened
        .building_blocks_state(BuildingBlockGallery::AutoText)
        .unwrap();
    assert_eq!(state.document.len(), 1);
    assert_eq!(document_row(&state, "Closing").name, "Closing");
    assert!(state.session.is_empty());
    // One undo step takes the save back.
    v.undo().unwrap();
    assert!(
        v.building_blocks_state(BuildingBlockGallery::AutoText)
            .unwrap()
            .document
            .is_empty()
    );
}

#[test]
fn save_replacing_a_name_reports_it() {
    let mut v = view("First closing. Second closing.");
    select(&mut v, "First closing.");
    let first = v
        .save_building_block("Closing", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    assert!(!first.replaced);
    select(&mut v, "Second closing.");
    let second = v
        .save_building_block("Closing", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    assert!(second.replaced);
    // Still one entry, holding the second text.
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 1);
    v.nav("caret.docEnd", false).unwrap();
    v.insert_building_block(&document_row(&state, "Closing"))
        .unwrap();
    assert!(
        body_text(&v).trim_end().ends_with("Second closing."),
        "{}",
        body_text(&v)
    );
    // A session save over its own name replaces
    // the same way, and reports it.
    select(&mut v, "First closing.");
    let session_first = v
        .save_building_block("Scratch", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    assert!(!session_first.replaced);
    let session_second = v
        .save_building_block("Scratch", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    assert!(session_second.replaced);
}

#[test]
fn save_refuses_without_selection_or_a_name() {
    let mut v = view("Body text");
    v.set_paragraph_selection_bytes(2, 2);
    let revision = v.content_revision();
    for err in [
        v.save_building_block("Closing", BuildingBlockGallery::QuickParts, false)
            .unwrap_err(),
        v.save_building_block("Closing", BuildingBlockGallery::QuickParts, true)
            .unwrap_err(),
    ] {
        assert!(err.contains("select the content"), "{err}");
    }
    select(&mut v, "Body");
    for name in ["", "   ", "bad\nname", &"x".repeat(256)] {
        let err = v
            .save_building_block(name, BuildingBlockGallery::QuickParts, false)
            .unwrap_err();
        assert!(err.contains("1 to 255"), "{err}");
    }
    // Nothing landed, nothing booked.
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert!(state.session.is_empty() && state.document.is_empty());
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn insert_replaces_the_selection() {
    let mut v = view("Dear [name], welcome.");
    select(&mut v, "welcome");
    v.save_building_block("Greeting", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    select(&mut v, "[name]");
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert!(state.has_selection);
    v.insert_building_block(&session_row(&state, "Greeting"))
        .unwrap();
    assert_eq!(body_text(&v).trim(), "Dear welcome, welcome.");
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "Dear [name], welcome.");
}

#[test]
fn session_block_shadows_document_row_until_deleted() {
    let mut v = view("Document closing. Session closing.");
    select(&mut v, "Document closing.");
    v.save_building_block("Closing", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    select(&mut v, "Session closing.");
    v.save_building_block("Closing", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    v.nav("caret.docEnd", false).unwrap();
    // The document row refuses: the engine would
    // insert the session block under its name.
    let err = v
        .insert_building_block(&document_row(&state, "Closing"))
        .unwrap_err();
    assert!(err.contains("shadows"), "{err}");
    assert_eq!(body_text(&v).trim(), "Document closing. Session closing.");
    // The session row inserts the session block.
    v.insert_building_block(&session_row(&state, "Closing"))
        .unwrap();
    assert!(
        body_text(&v).trim_end().ends_with("Session closing."),
        "{}",
        body_text(&v)
    );
    v.undo().unwrap();
    // Deleting the session block unshadows the
    // document entry, which then inserts its own
    // content; the report counts it standing.
    let report = v
        .delete_building_block(&session_row(&state, "Closing"))
        .unwrap();
    assert_eq!(report.where_, BuildingBlockWhere::Session);
    assert_eq!(report.remaining_in_document, 1);
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert!(state.session.is_empty());
    v.nav("caret.docEnd", false).unwrap();
    v.insert_building_block(&document_row(&state, "Closing"))
        .unwrap();
    assert!(
        body_text(&v).trim_end().ends_with("Document closing."),
        "{}",
        body_text(&v)
    );
}

#[test]
fn delete_document_entry_is_undoable_and_counts_duplicates() {
    let mut v = view("Body text");
    glossary_entry(&mut v, "Closing", "docParts", "General", "", "First.");
    glossary_entry(&mut v, "Closing", "docParts", "Legal", "", "Second.");
    glossary_entry(&mut v, "Closing", "autoTxt", "General", "", "AutoText one.");
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 2);
    // The first entry of the name goes; the
    // duplicate stands and is counted, and the
    // AutoText entry of the same name is not
    // this gallery's to take.
    let report = v
        .delete_building_block(&document_row(&state, "Closing"))
        .unwrap();
    assert_eq!(report.where_, BuildingBlockWhere::Document);
    assert_eq!(report.remaining_in_document, 1);
    assert!(v.dirty());
    assert!(v.can_undo());
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 1);
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::AutoText)
            .unwrap()
            .document
            .len(),
        1
    );
    v.undo().unwrap();
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .len(),
        2
    );
}

#[test]
fn stale_rows_refuse_insert_and_delete() {
    let mut v = view("Kind regards, Ann");
    select(&mut v, "Kind regards, Ann");
    v.save_building_block("Closing", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    let row = document_row(&state, "Closing");
    // A row whose category no longer stands as
    // shown is not the row the panel showed.
    let mut stale = row.clone();
    stale.category = "Legal".into();
    for err in [
        v.insert_building_block(&stale).unwrap_err(),
        v.delete_building_block(&stale).unwrap_err(),
    ] {
        assert!(err.contains("no longer stands"), "{err}");
    }
    // A row in the other gallery stands nowhere
    // in that gallery's document list.
    let mut other_gallery = row.clone();
    other_gallery.gallery = BuildingBlockGallery::AutoText;
    assert!(v.delete_building_block(&other_gallery).is_err());
    // Deleted under the panel, the captured row
    // refuses a second delete instead of the
    // engine's silent success.
    v.delete_building_block(&row).unwrap();
    let err = v.delete_building_block(&row).unwrap_err();
    assert!(err.contains("no longer stands"), "{err}");
    assert!(v.insert_building_block(&row).is_err());
    assert_eq!(body_text(&v).trim(), "Kind regards, Ann");
}

#[test]
fn protected_document_refuses_acts_but_lists() {
    let mut v = view("Kind regards, Ann");
    select(&mut v, "Kind regards, Ann");
    v.save_building_block("Closing", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    v.save_building_block("Scratch", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    let document = document_row(&state, "Closing");
    let session = session_row(&state, "Scratch");
    v.session.doc.settings.protection = Some("readOnly".into());
    // Listing still lists: protection guards
    // editing, not reading.
    let listed = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(listed.document.len(), 1);
    assert_eq!(listed.session.len(), 1);
    select(&mut v, "Kind regards");
    let revision = v.content_revision();
    // Every act refuses through the engine
    // guard, the session save and delete
    // included — the panel does not route
    // around it.
    for err in [
        v.save_building_block("New", BuildingBlockGallery::QuickParts, false)
            .unwrap_err(),
        v.save_building_block("New", BuildingBlockGallery::QuickParts, true)
            .unwrap_err(),
        v.insert_building_block(&document).unwrap_err(),
        v.insert_building_block(&session).unwrap_err(),
        v.delete_building_block(&document).unwrap_err(),
        v.delete_building_block(&session).unwrap_err(),
    ] {
        assert!(!err.is_empty());
    }
    assert_eq!(v.content_revision(), revision);
    assert_eq!(body_text(&v).trim(), "Kind regards, Ann");
    let listed = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(listed.document.len(), 1);
    assert_eq!(listed.session.len(), 1);
}

#[test]
fn later_duplicate_refuses_instead_of_taking_the_first() {
    let mut v = view("Body text");
    glossary_entry(
        &mut v,
        "Closing",
        "docParts",
        "General",
        "First one",
        "First.",
    );
    glossary_entry(
        &mut v,
        "Closing",
        "docParts",
        "Legal",
        "Second one",
        "Second.",
    );
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 2);
    let first = state.document[0].clone();
    let second = state.document[1].clone();
    assert_eq!(first.category, "General");
    assert_eq!(second.category, "Legal");
    v.nav("caret.docEnd", false).unwrap();
    // The engine targets by name and would take
    // the first entry: a click on the second row
    // refuses, for insert and delete alike, and
    // both entries stand with nothing booked.
    for err in [
        v.insert_building_block(&second).unwrap_err(),
        v.delete_building_block(&second).unwrap_err(),
    ] {
        assert!(err.contains("more than once"), "{err}");
        assert!(err.contains("first entry"), "{err}");
    }
    assert_eq!(body_text(&v).trim(), "Body text");
    assert!(!v.dirty());
    assert!(!v.can_undo());
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 2);
    // The first entry itself acts, and inserts
    // its own content exactly.
    v.insert_building_block(&first).unwrap();
    assert!(
        body_text(&v).trim_end().ends_with("First."),
        "{}",
        body_text(&v)
    );
    assert!(!body_text(&v).contains("Second."));
    v.undo().unwrap();
    // Deleting the first entry leaves the second
    // standing alone, now actionable with its
    // own content.
    let report = v.delete_building_block(&first).unwrap();
    assert_eq!(report.remaining_in_document, 1);
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 1);
    assert_eq!(state.document[0].category, "Legal");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_building_block(&state.document[0]).unwrap();
    assert!(
        body_text(&v).trim_end().ends_with("Second."),
        "{}",
        body_text(&v)
    );
}

#[test]
fn identical_duplicate_rows_refuse() {
    let mut v = view("Body text");
    // Same name, category, and description: the
    // rows are indistinguishable, so neither
    // click can say which entry was meant.
    glossary_entry(&mut v, "Closing", "docParts", "General", "", "First.");
    glossary_entry(&mut v, "Closing", "docParts", "General", "", "Second.");
    let state = v
        .building_blocks_state(BuildingBlockGallery::QuickParts)
        .unwrap();
    assert_eq!(state.document.len(), 2);
    assert_eq!(state.document[0], state.document[1]);
    for row in &state.document {
        for err in [
            v.insert_building_block(row).unwrap_err(),
            v.delete_building_block(row).unwrap_err(),
        ] {
            // The refusal names the identical-row
            // ambiguity itself — not the later-
            // duplicate wording, whose "delete
            // the first entry first" advice this
            // same gate would refuse for the
            // first row too (Dot PR #57 P3).
            assert!(err.contains("identical rows"), "{err}");
            assert!(err.contains("cannot be told apart"), "{err}");
            assert!(!err.contains("not its first entry"), "{err}");
            assert!(!err.contains("delete the first entry first"), "{err}");
        }
    }
    assert_eq!(body_text(&v).trim(), "Body text");
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .len(),
        2
    );
}

#[test]
fn save_at_the_list_limit_refuses_new_names_before_mutating() {
    // Session store: 9,999 standing, the 10,000th
    // save lands, a new name past it refuses with
    // the store untouched and still listable, and
    // replacing a standing name stands allowed.
    let mut v = view("Kind regards, Ann");
    select(&mut v, "Kind regards, Ann");
    v.save_building_block("Seed", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    let seed = v.session.building_blocks["Seed"].clone();
    for i in 0..9_998 {
        v.session
            .building_blocks
            .insert(format!("Block {i:05}"), seed.clone());
    }
    assert_eq!(v.session.building_blocks.len(), 9_999);
    select(&mut v, "Kind regards, Ann");
    let report = v
        .save_building_block("Last", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    assert!(!report.replaced);
    assert_eq!(v.session.building_blocks.len(), 10_000);
    let err = v
        .save_building_block("Overflow", BuildingBlockGallery::QuickParts, false)
        .unwrap_err();
    assert!(err.contains("delete one"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    // Nothing landed, nothing booked, and the
    // list still reads at exactly the limit.
    assert_eq!(v.session.building_blocks.len(), 10_000);
    assert!(!v.session.building_blocks.contains_key("Overflow"));
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .session
            .len(),
        10_000
    );
    let report = v
        .save_building_block("Last", BuildingBlockGallery::QuickParts, false)
        .unwrap();
    assert!(report.replaced);
    assert_eq!(v.session.building_blocks.len(), 10_000);

    // Document store, same boundary in the chosen
    // gallery: the refused save books no revision
    // or undo step over the 10,000 standing.
    let mut v = view("Kind regards, Ann");
    for i in 0..9_999 {
        glossary_entry(
            &mut v,
            &format!("Block {i:05}"),
            "docParts",
            "General",
            "",
            "Text.",
        );
    }
    select(&mut v, "Kind regards, Ann");
    let report = v
        .save_building_block("Last", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    assert!(!report.replaced);
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .len(),
        10_000
    );
    let revision = v.content_revision();
    let err = v
        .save_building_block("Overflow", BuildingBlockGallery::QuickParts, true)
        .unwrap_err();
    assert!(err.contains("delete one"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .len(),
        10_000
    );
    assert!(
        !v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .iter()
            .any(|row| row.name == "Overflow")
    );
    // Replacing at the limit stands allowed, and
    // one undo takes only that replace back: the
    // refused save booked nothing. (Different
    // content, so the replace is a real edit.)
    select(&mut v, "Kind regards");
    let report = v
        .save_building_block("Last", BuildingBlockGallery::QuickParts, true)
        .unwrap();
    assert!(report.replaced);
    v.undo().unwrap();
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .len(),
        10_000
    );
    v.undo().unwrap();
    assert_eq!(
        v.building_blocks_state(BuildingBlockGallery::QuickParts)
            .unwrap()
            .document
            .len(),
        9_999
    );
}

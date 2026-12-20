//! Batch 39 tests: templates / styles organizer
//! (engine `tools.templates`, `tools.attachTemplate`,
//! `tools.detachTemplate`, `tools.linkStyles`,
//! `tools.updateStyles`, `styles.organizer`,
//! `styles.copyFrom`, `styles.rename`,
//! `styles.delete`) through the bridge API the
//! shell uses. Read honesty (the stored reference
//! and flag, reading never opening the named
//! file), attach/detach/link no-ops, update and
//! copy from a real template file (added /
//! replaced / skipped, bases along, one undo
//! step), and rename / delete with stale-row,
//! built-in, duplicate, and protected refusals
//! are all pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b39".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn add_style(
    v: &mut DocumentView,
    id: &str,
    name: &str,
    kind: wordcraft_engine::doc::StyleKind,
    based_on: Option<&str>,
) {
    let style = wordcraft_engine::doc::Style {
        id: id.into(),
        name: name.into(),
        kind,
        based_on: based_on.map(str::to_string),
        ..Default::default()
    };
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .styles
        .push(style);
}

/// A real template file on disk: a changed
/// Heading 1, a custom "Callout" based on a
/// custom "Box", and a paragraph "Sidebar" —
/// the kind-mismatch case against a character
/// "Sidebar" in the document (no built-in style
/// carries that name, so the mismatch is the
/// one the copy meets). Saved as .docx
/// bytes under a .dotx name, as a template file
/// stands.
fn template_file(tag: &str) -> (super::test_support::TestTempDir, PathBuf) {
    let dir = super::test_support::temp_dir(&format!("templates-{tag}"));
    let mut t = view("Template body");
    std::sync::Arc::make_mut(&mut t.session.doc.styles)
        .get_mut("Heading1")
        .unwrap()
        .chr
        .size = Some(31.0);
    add_style(
        &mut t,
        "Box",
        "Box",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Normal"),
    );
    add_style(
        &mut t,
        "Callout",
        "Callout",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Box"),
    );
    add_style(
        &mut t,
        "SidebarPara",
        "Sidebar",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Normal"),
    );
    let docx = dir.join("Report.docx");
    t.save_to(&docx).unwrap();
    let dotx = dir.join("Report.dotx");
    std::fs::copy(&docx, &dotx).unwrap();
    (dir, dotx)
}

fn row<'a>(styles: &'a [OrganizerStyle], name: &str) -> &'a OrganizerStyle {
    styles
        .iter()
        .find(|style| style.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no style {name:?} in {styles:?}"))
}

#[test]
fn read_reports_stored_state_without_mutating() {
    let mut v = view("Body text");
    v.set_paragraph_selection_bytes(2, 2);
    let revision = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    let state = v.templates_state().unwrap();
    assert_eq!(state.attached, None);
    assert!(!state.link_styles);
    let normal = row(&state.document_styles, "Normal");
    assert!(normal.built_in);
    assert_eq!(normal.kind, "paragraph");
    assert!(row(&state.document_styles, "Heading 1").built_in);
    // Reading is pure: no revision, dirty, undo,
    // or selection move.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.paragraph_selection_bytes(), selection);
    // A stored reference stands exactly as stored,
    // and reading it does not read the file: the
    // path names nothing on disk, yet the read
    // succeeds and changes nothing.
    v.session.doc.settings.attached_template = Some("file:///C:/Templates/Report & Co.dotx".into());
    v.session.doc.settings.link_styles = true;
    let state = v.templates_state().unwrap();
    assert_eq!(
        state.attached.as_deref(),
        Some("file:///C:/Templates/Report & Co.dotx")
    );
    assert!(state.link_styles);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
}

#[test]
fn attach_link_detach_are_honest_no_ops_when_standing() {
    let mut v = view("Body text");
    // Empty paths refuse before anything runs.
    assert!(v.attach_template("   ").is_err());
    assert!(!v.dirty());
    assert!(!v.can_undo());
    // Attaching records the reference only: the
    // file need not exist, and no style moves.
    assert!(v.attach_template("  Missing.dotx  ").unwrap());
    assert_eq!(
        v.templates_state().unwrap().attached.as_deref(),
        Some("Missing.dotx"),
        "the reference is trimmed"
    );
    assert!(v.dirty());
    let revision = v.content_revision();
    assert!(!v.attach_template("Missing.dotx").unwrap());
    assert_eq!(v.content_revision(), revision, "already attached: no-op");
    // The auto-update flag, likewise.
    assert!(v.set_link_styles(true).unwrap());
    let revision = v.content_revision();
    assert!(!v.set_link_styles(true).unwrap());
    assert_eq!(v.content_revision(), revision);
    // Detach takes the reference and the flag;
    // detaching again is a no-op.
    assert!(v.detach_template().unwrap());
    let state = v.templates_state().unwrap();
    assert_eq!(state.attached, None);
    assert!(!state.link_styles);
    let revision = v.content_revision();
    assert!(!v.detach_template().unwrap());
    assert_eq!(v.content_revision(), revision);
    // Each real act was one undo step.
    v.undo().unwrap();
    let state = v.templates_state().unwrap();
    assert_eq!(state.attached.as_deref(), Some("Missing.dotx"));
    assert!(state.link_styles);
    v.undo().unwrap();
    assert!(!v.templates_state().unwrap().link_styles);
    v.undo().unwrap();
    assert_eq!(v.templates_state().unwrap().attached, None);
    assert!(!v.can_undo());
}

#[test]
fn organizer_lists_and_copies_from_a_template_file() {
    let (_dir, path) = template_file("copy");
    let path = path.to_string_lossy().into_owned();
    let mut v = view("Body text");
    add_style(
        &mut v,
        "SidebarChar",
        "Sidebar",
        wordcraft_engine::doc::StyleKind::Character,
        None,
    );
    let revision = v.content_revision();
    let file = v.organizer_file(&path).unwrap();
    assert_eq!(file.path, path);
    let callout = row(&file.styles, "Callout").clone();
    assert!(!callout.built_in);
    assert_eq!(callout.kind, "paragraph");
    // Listing reads the file and changes nothing.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    // Copy brings the missing base along, named
    // in the report.
    let report = v.copy_style_from(&file, &callout).unwrap();
    assert_eq!(report.added, ["Box", "Callout"]);
    assert!(report.replaced.is_empty(), "{report:?}");
    assert!(report.skipped.is_empty(), "{report:?}");
    assert_eq!(
        v.session
            .doc
            .styles
            .get("Callout")
            .unwrap()
            .based_on
            .as_deref(),
        Some("Box")
    );
    // A same-name style of the same kind is
    // replaced: Heading 1 takes the template's.
    let heading = row(&file.styles, "Heading 1").clone();
    let report = v.copy_style_from(&file, &heading).unwrap();
    assert!(
        report
            .replaced
            .iter()
            .any(|name| name.eq_ignore_ascii_case("heading 1")),
        "{report:?}"
    );
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().chr.size,
        Some(31.0)
    );
    // A same-name style of another kind is
    // skipped, and this document's stands.
    let quote = row(&file.styles, "Sidebar").clone();
    let report = v.copy_style_from(&file, &quote).unwrap();
    assert_eq!(report.skipped, ["Sidebar"]);
    assert_eq!(
        v.session.doc.styles.get("SidebarChar").unwrap().kind,
        wordcraft_engine::doc::StyleKind::Character
    );
    // A row that no longer stands as shown
    // refuses with nothing changed.
    let mut stale = callout.clone();
    stale.name = "Not Callout".into();
    let revision = v.content_revision();
    let err = v.copy_style_from(&file, &stale).unwrap_err();
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    // Missing and style-less files refuse the
    // same way.
    for bad in ["/nonexistent/x.dotx", "notes.txt"] {
        assert!(v.organizer_file(bad).is_err(), "{bad}");
    }
    assert_eq!(v.content_revision(), revision);
}

#[test]
fn organizer_copy_uses_the_listed_snapshot_bytes() {
    let (_dir, path) = template_file("snapshot");
    let path = path.to_string_lossy().into_owned();
    let mut v = view("Body text");
    let file = v.organizer_file(&path).unwrap();
    let heading = row(&file.styles, "Heading 1").clone();
    let callout = row(&file.styles, "Callout").clone();
    // The file changes under the listing: its
    // Heading 1 now stands at another size and
    // Callout is gone from it. The copy must
    // still bring the styles as listed, from
    // the snapshot bytes — never the changed
    // definitions under the shown rows.
    let mut changed = view("Changed body");
    std::sync::Arc::make_mut(&mut changed.session.doc.styles)
        .get_mut("Heading1")
        .unwrap()
        .chr
        .size = Some(99.0);
    let docx = Path::new(&path).with_file_name("Report.docx");
    changed.save_to(&docx).unwrap();
    std::fs::copy(&docx, &path).unwrap();
    let report = v.copy_style_from(&file, &heading).unwrap();
    assert!(
        report
            .replaced
            .iter()
            .any(|name| name.eq_ignore_ascii_case("heading 1")),
        "{report:?}"
    );
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().chr.size,
        Some(31.0),
        "the listed definition copies, not the changed file's"
    );
    // Even with the file gone, the listing's
    // snapshot still copies what it showed;
    // listing again is how a changed file is
    // picked up.
    std::fs::remove_file(&path).unwrap();
    let report = v.copy_style_from(&file, &callout).unwrap();
    assert_eq!(report.added, ["Box", "Callout"]);
    assert!(v.organizer_file(&path).is_err(), "the file is gone");
}

#[test]
fn base_kind_conflict_refuses_copy_and_update() {
    let (_dir, path) = template_file("basekind");
    let path = path.to_string_lossy().into_owned();
    // This document's "Box" is a character
    // style; the template's Callout is based on
    // its paragraph "Box". Copying Callout must
    // not leave it based on the character style
    // with the real base silently unbrought —
    // the whole copy refuses, nothing changed.
    let mut v = view("Body text");
    add_style(
        &mut v,
        "BoxChar",
        "Box",
        wordcraft_engine::doc::StyleKind::Character,
        None,
    );
    let file = v.organizer_file(&path).unwrap();
    let callout = row(&file.styles, "Callout").clone();
    let revision = v.content_revision();
    let err = v.copy_style_from(&file, &callout).unwrap_err();
    assert!(err.contains("based on \"Box\""), "{err}");
    assert!(err.contains("character"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert!(v.session.doc.styles.get("Callout").is_none());
    assert_eq!(
        v.session.doc.styles.get("BoxChar").unwrap().kind,
        wordcraft_engine::doc::StyleKind::Character
    );
    // Update from the attached template meets
    // the same dependency and refuses whole:
    // no style, default, or revision moves, and
    // the attachment itself stands.
    let mut v = view("Body text");
    add_style(
        &mut v,
        "BoxChar",
        "Box",
        wordcraft_engine::doc::StyleKind::Character,
        None,
    );
    assert!(v.attach_template(&path).unwrap());
    let revision = v.content_revision();
    let err = v.update_styles_from_template().unwrap_err();
    assert!(err.contains("based on \"Box\""), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.session.doc.styles.get("Callout").is_none());
    assert_ne!(
        v.session.doc.styles.get("Heading1").unwrap().chr.size,
        Some(31.0)
    );
    assert_eq!(
        v.templates_state().unwrap().attached.as_deref(),
        Some(path.as_str())
    );
}

#[test]
fn update_styles_reads_the_attached_template_once() {
    let (_dir, path) = template_file("update");
    let path = path.to_string_lossy().into_owned();
    let mut v = view("Body text");
    // Nothing attached: refuse before any read.
    let err = v.update_styles_from_template().unwrap_err();
    assert!(err.contains("no template is attached"), "{err}");
    assert!(!v.dirty());
    assert!(v.attach_template(&path).unwrap());
    // Attaching alone moved no style.
    assert!(v.session.doc.styles.get("Callout").is_none());
    let report = v.update_styles_from_template().unwrap();
    assert!(
        report.added.iter().any(|name| name == "Callout"),
        "{report:?}"
    );
    assert!(
        report
            .replaced
            .iter()
            .any(|name| name.eq_ignore_ascii_case("heading 1")),
        "{report:?}"
    );
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().chr.size,
        Some(31.0)
    );
    // One undo step restores the styles as they
    // stood; the attachment itself stands.
    v.undo().unwrap();
    assert!(v.session.doc.styles.get("Callout").is_none());
    assert_ne!(
        v.session.doc.styles.get("Heading1").unwrap().chr.size,
        Some(31.0)
    );
    assert_eq!(
        v.templates_state().unwrap().attached.as_deref(),
        Some(path.as_str())
    );
    // An attached file that cannot be read
    // refuses with nothing changed.
    assert!(v.attach_template("/nonexistent/x.dotx").unwrap());
    let revision = v.content_revision();
    assert!(v.update_styles_from_template().is_err());
    assert_eq!(v.content_revision(), revision);
    assert!(v.session.doc.styles.get("Callout").is_none());
}

#[test]
fn rename_and_delete_custom_styles_only() {
    let mut v = view("Styled paragraph");
    add_style(
        &mut v,
        "Callout",
        "Callout",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Normal"),
    );
    // The paragraph uses the style by id.
    let paths = v.session.doc.para_paths(StoryRef::Body);
    for path in &paths {
        if let Ok(para) = v.session.doc.para_mut(StoryRef::Body, path) {
            para.props.style = Some("Callout".into());
        }
    }
    let styled = |v: &DocumentView| {
        v.session
            .doc
            .para_paths(StoryRef::Body)
            .iter()
            .filter_map(|path| v.session.doc.para(StoryRef::Body, path))
            .any(|para| para.props.style.as_deref() == Some("Callout"))
    };
    let state = v.templates_state().unwrap();
    let callout = row(&state.document_styles, "Callout").clone();
    let normal = row(&state.document_styles, "Normal").clone();
    // Built-in styles keep their names and stand.
    let revision = v.content_revision();
    assert!(v.rename_style(&normal, "Plain").is_err());
    assert!(v.delete_style(&normal).is_err());
    assert_eq!(v.content_revision(), revision);
    // Empty, duplicate (any casing), and stale
    // rows refuse; the standing name is a no-op.
    assert!(v.rename_style(&callout, "  ").is_err());
    assert!(v.rename_style(&callout, "normal").is_err());
    let mut stale = callout.clone();
    stale.kind = "character".into();
    assert!(v.rename_style(&stale, "Aside").is_err());
    assert!(v.delete_style(&stale).is_err());
    assert!(!v.rename_style(&callout, "Callout").unwrap());
    assert_eq!(v.content_revision(), revision);
    // Rename moves the name only: the id and the
    // paragraph using it stand.
    assert!(v.rename_style(&callout, "  Aside  ").unwrap());
    let state = v.templates_state().unwrap();
    let aside = row(&state.document_styles, "Aside").clone();
    assert_eq!(aside.id, "Callout");
    assert!(styled(&v));
    // Delete restyles its paragraphs to the base
    // and reports it; one undo restores both.
    let report = v.delete_style(&aside).unwrap();
    assert_eq!(report.deleted, ["Callout"]);
    assert!(report.restyled >= 1, "{report:?}");
    assert!(v.session.doc.styles.get("Callout").is_none());
    assert!(!styled(&v));
    v.undo().unwrap();
    assert_eq!(v.session.doc.styles.get("Callout").unwrap().name, "Aside");
    v.undo().unwrap();
    assert_eq!(v.session.doc.styles.get("Callout").unwrap().name, "Callout");
}

#[test]
fn protected_document_refuses_edits_but_reads() {
    let (_dir, path) = template_file("protected");
    let path = path.to_string_lossy().into_owned();
    let mut v = view("Body text");
    add_style(
        &mut v,
        "Callout",
        "Callout",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Normal"),
    );
    assert!(v.attach_template(&path).unwrap());
    let state = v.templates_state().unwrap();
    let callout = row(&state.document_styles, "Callout").clone();
    let file = v.organizer_file(&path).unwrap();
    let heading = row(&file.styles, "Heading 1").clone();
    v.session.doc.settings.protection = Some("readOnly".into());
    // Reading still reads: protection guards
    // editing, not reading.
    assert_eq!(
        v.templates_state().unwrap().attached.as_deref(),
        Some(path.as_str())
    );
    assert!(!v.organizer_file(&path).unwrap().styles.is_empty());
    let revision = v.content_revision();
    for err in [
        v.attach_template("Other.dotx").unwrap_err(),
        v.detach_template().unwrap_err(),
        v.set_link_styles(true).unwrap_err(),
        v.update_styles_from_template().unwrap_err(),
        v.copy_style_from(&file, &heading).unwrap_err(),
        v.rename_style(&callout, "Aside").unwrap_err(),
        v.delete_style(&callout).unwrap_err(),
    ] {
        assert!(err.contains("protected"), "{err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert_eq!(v.session.doc.styles.get("Callout").unwrap().name, "Callout");
}

#[test]
fn formatting_limited_document_blocks_style_imports() {
    let (_dir, path) = template_file("formatting");
    let path = path.to_string_lossy().into_owned();
    let mut v = view("Body text");
    add_style(
        &mut v,
        "Callout",
        "Callout",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Normal"),
    );
    assert!(v.attach_template(&path).unwrap());
    let file = v.organizer_file(&path).unwrap();
    let heading = row(&file.styles, "Heading 1").clone();
    let state = v.templates_state().unwrap();
    let callout = row(&state.document_styles, "Callout").clone();
    // Formatting limited to a selection of styles:
    // copying styles in, updating from the
    // template, and deleting a style are direct
    // formatting the engine refuses; the template
    // reference and a rename are not, and stand.
    v.session.doc.settings.protection = Some("none".into());
    v.session.doc.settings.protect_formatting = true;
    let revision = v.content_revision();
    assert!(v.copy_style_from(&file, &heading).is_err());
    assert!(v.update_styles_from_template().is_err());
    assert!(v.delete_style(&callout).is_err());
    assert_eq!(v.content_revision(), revision);
    assert!(v.rename_style(&callout, "Aside").unwrap());
    assert_eq!(v.session.doc.styles.get("Callout").unwrap().name, "Aside");
}

#[test]
fn organizer_parser_rejects_empty_name_and_malformed_rows() {
    // The strict parser the panel stands on: a
    // well-formed list parses as shown, and any
    // row without a non-empty id and name, a
    // known kind, and a built-in flag — or an id
    // named twice, or no list at all — refuses
    // instead of standing repaired.
    let good = serde_json::json!([
        { "id": "Callout", "name": "Callout", "type": "paragraph", "builtIn": false },
        { "id": "Normal", "name": "Normal", "type": "paragraph", "builtIn": true },
    ]);
    let styles = DocumentView::parse_organizer_styles(Some(&good), "file").unwrap();
    assert_eq!(styles.len(), 2);
    assert_eq!(styles[0].name, "Callout");
    assert!(!styles[0].built_in);
    for bad in [
        serde_json::json!([{ "id": "X", "name": "", "type": "paragraph", "builtIn": false }]),
        serde_json::json!([{ "id": "X", "name": "   ", "type": "paragraph", "builtIn": false }]),
        serde_json::json!([{ "id": "X", "type": "paragraph", "builtIn": false }]),
        serde_json::json!([{ "id": "", "name": "X", "type": "paragraph", "builtIn": false }]),
        serde_json::json!([{ "name": "X", "type": "paragraph", "builtIn": false }]),
        serde_json::json!([{ "id": "X", "name": "X", "type": "sidebar", "builtIn": false }]),
        serde_json::json!([{ "id": "X", "name": "X", "builtIn": false }]),
        serde_json::json!([{ "id": "X", "name": "X", "type": "paragraph" }]),
        serde_json::json!([
            { "id": "X", "name": "X", "type": "paragraph", "builtIn": false },
            { "id": "X", "name": "Y", "type": "character", "builtIn": false },
        ]),
        serde_json::json!({ "id": "X", "name": "X", "type": "paragraph", "builtIn": false }),
    ] {
        assert!(
            DocumentView::parse_organizer_styles(Some(&bad), "file").is_err(),
            "{bad}"
        );
    }
    assert!(DocumentView::parse_organizer_styles(None, "file").is_err());
}

#[test]
fn organizer_listing_resolves_relative_and_file_url_paths() {
    let (dir, path) = template_file("resolved");
    let mut v = view("Body text");
    // A relative reference stands against this
    // document's folder, exactly as the engine
    // resolves it; the typed path is what the
    // listing names, and the copy runs from the
    // resolved file's snapshot.
    v.session.path = Some(dir.join("Doc.docx"));
    let revision = v.content_revision();
    let file = v.organizer_file("Report.dotx").unwrap();
    assert_eq!(file.path, "Report.dotx");
    let callout = row(&file.styles, "Callout").clone();
    assert_eq!(v.content_revision(), revision, "listing mutates nothing");
    let report = v.copy_style_from(&file, &callout).unwrap();
    assert_eq!(report.added, ["Box", "Callout"]);
    // A percent-encoded file: URL names the
    // local file it resolves to, spaces and all.
    let spaced = dir.join("Report & Co.dotx");
    std::fs::copy(&path, &spaced).unwrap();
    let url = format!("file://{}/Report%20%26%20Co.dotx", dir.display());
    let file = v.organizer_file(&url).unwrap();
    assert_eq!(file.path, url);
    assert_eq!(row(&file.styles, "Callout").kind, "paragraph");
    // Another machine is never followed: a
    // network share and a non-local URL refuse
    // before any read, nothing changed.
    let revision = v.content_revision();
    for bad in [
        "\\\\host\\share\\Report.dotx",
        "//host/share/Report.dotx",
        "https://example.com/Report.dotx",
    ] {
        let err = v.organizer_file(bad).unwrap_err();
        assert!(err.contains("not a local file"), "{bad}: {err}");
    }
    assert_eq!(v.content_revision(), revision);
}

#[test]
fn organizer_listing_refuses_oversize_and_non_regular_files() {
    // The listing read is the engine's capped
    // document read, not a raw uncapped one: a
    // file over the engine's 2 GB cap and a
    // non-regular file (here a folder wearing a
    // .dotx name; a pipe or device likewise)
    // refuse before their bytes are read whole,
    // and this document stands untouched.
    let (dir, _path) = template_file("capped");
    let mut v = view("Body text");
    let revision = v.content_revision();
    let big = dir.join("Big.dotx");
    std::fs::File::create(&big)
        .unwrap()
        .set_len((2u64 << 30) + 1)
        .unwrap();
    let err = v.organizer_file(&big.to_string_lossy()).unwrap_err();
    assert!(err.contains("larger than 2 GB"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    let folder = dir.join("Folder.dotx");
    std::fs::create_dir(&folder).unwrap();
    let err = v.organizer_file(&folder.to_string_lossy()).unwrap_err();
    assert!(err.contains("not a file"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn refused_style_copy_keeps_autocap_pronoun_continuation() {
    // Batch 75 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected style copy or
    // template style update into the guard and
    // rolling back cleared it, so a refusal that
    // changed nothing ate the reversal and the
    // Backspace after it left `I` standing. The
    // guard's refusal is now asked for at the
    // standing selection before anything runs, and a
    // formatting-limited document's refusal beside it
    // in the engine's own order and wording, so no
    // command runs, no snapshot restores, and the
    // reversal survives both refusals of both acts.
    let (_dir, path) = template_file("autocap");
    let path = path.to_string_lossy().into_owned();
    let mut v = view("Tail");
    assert!(v.attach_template(&path).unwrap());
    let file = v.organizer_file(&path).unwrap();
    let heading = row(&file.styles, "Heading 1").clone();
    v.nav("caret.docStart", false).unwrap();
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
    let heading_size = v
        .session
        .doc
        .styles
        .get("Heading1")
        .and_then(|style| style.chr.size);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.update_styles_from_template().unwrap_err();
    assert!(
        err.contains("tools.updateStyles") && err.contains("protected"),
        "{err}"
    );
    let err = v.copy_style_from(&file, &heading).unwrap_err();
    assert!(
        err.contains("styles.copyFrom") && err.contains("protected"),
        "{err}"
    );
    // Formatting limited to the document's styles:
    // both acts are direct formatting the engine
    // refuses, in its wording, before either runs.
    v.session.doc.settings.protection = Some("none".into());
    v.session.doc.settings.protect_formatting = true;
    let err = v.update_styles_from_template().unwrap_err();
    assert!(
        err.contains("tools.updateStyles")
            && err.contains("formatting is limited to the document's styles"),
        "{err}"
    );
    let err = v.copy_style_from(&file, &heading).unwrap_err();
    assert!(
        err.contains("styles.copyFrom")
            && err.contains("formatting is limited to the document's styles"),
        "{err}"
    );
    assert_eq!(
        v.session
            .doc
            .styles
            .get("Heading1")
            .and_then(|style| style.chr.size),
        heading_size,
        "no template style copied in"
    );
    assert_eq!(v.paragraph_text(), "I Tail", "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret where they found it"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    v.session.doc.settings.protect_formatting = false;
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused style copies"
    );
}

#[cfg(unix)]
#[test]
fn template_update_fifo_refuses_at_once_and_stands() {
    // Batch 288: update-styles handed the
    // attached pathname to the engine
    // reader with no non-regular guard,
    // so a FIFO at the attached `.dotx`
    // pathname blocked that open and
    // hung the UI thread — the batch 282
    // `open_path` hang on the template
    // side. The reference comes from the
    // document, so the file standing
    // there need not be the one that was
    // attached.
    if !super::tests::fifo_deadline_child(
        "doc_view::templates_tests::template_update_fifo_refuses_at_once_and_stands",
    ) {
        return;
    }
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::FileTypeExt;
    // Batch 289: every refusal below is
    // held to an exact snapshot of the
    // attachment (reference + auto-update
    // flag) and the whole style table,
    // taken after the attach that set the
    // leg up. Revision-unchanged plus
    // "Callout absent" (batch 288) would
    // still pass a refusal that mutated
    // an existing style in place without
    // bumping the revision, or swapped
    // the attachment it refused under.
    fn snapshot(v: &DocumentView) -> (Option<String>, bool, String) {
        (
            v.session.doc.settings.attached_template.clone(),
            v.session.doc.settings.link_styles,
            format!("{:?}", v.session.doc.styles),
        )
    }
    let dir = super::test_support::temp_dir("template-fifo");
    let mut v = view("Body text");
    // An existing custom style with
    // distinct standing values, so the
    // snapshot has something a silent
    // in-place mutation could move.
    add_style(
        &mut v,
        "Existing",
        "Existing",
        wordcraft_engine::doc::StyleKind::Paragraph,
        Some("Normal"),
    );
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .get_mut("Existing")
        .unwrap()
        .chr
        .size = Some(17.0);
    v.session.doc.settings.link_styles = true;
    let fifo = dir.join("planted.dotx");
    let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    assert!(v.attach_template(&fifo.to_string_lossy()).unwrap());
    let standing = snapshot(&v);
    // A protected document still refuses
    // as protected, not by the template's
    // shape — the guard asks the
    // protection refusals first.
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    let err = v.update_styles_from_template().unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert_eq!(snapshot(&v), standing, "protected refusal mutates nothing");
    v.session.doc.settings.protection = Some("none".into());
    v.session.doc.settings.protect_formatting = true;
    let err = v.update_styles_from_template().unwrap_err();
    assert_eq!(
        err,
        "tools.updateStyles: formatting is limited to the document's styles"
    );
    assert_eq!(v.content_revision(), revision);
    assert_eq!(
        snapshot(&v),
        standing,
        "formatting-limited refusal mutates nothing"
    );
    v.session.doc.settings.protection = None;
    v.session.doc.settings.protect_formatting = false;
    // Unprotected, the FIFO refuses by
    // name, exact and path-qualified,
    // and stands untouched; no style
    // moves and nothing mutates.
    let err = v.update_styles_from_template().unwrap_err();
    assert_eq!(
        err,
        format!(
            "{} is not a regular file — styles cannot be updated from it",
            fifo.display()
        ),
        "FIFO template refuses by name"
    );
    assert!(
        std::fs::symlink_metadata(&fifo)
            .unwrap()
            .file_type()
            .is_fifo(),
        "the FIFO stands untouched"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.session.doc.styles.get("Callout").is_none());
    assert_eq!(snapshot(&v), standing, "FIFO refusal mutates nothing");
    // A relative reference is checked
    // where the engine would resolve
    // it — against this document's
    // folder — and refused under the
    // name as attached.
    v.session.path = Some(dir.join("Doc.docx"));
    assert!(v.attach_template("planted.dotx").unwrap());
    let standing = snapshot(&v);
    let revision = v.content_revision();
    let err = v.update_styles_from_template().unwrap_err();
    assert_eq!(
        err,
        "planted.dotx is not a regular file — styles cannot be updated from it"
    );
    assert_eq!(v.content_revision(), revision);
    assert_eq!(
        snapshot(&v),
        standing,
        "relative-reference refusal mutates nothing"
    );
    v.session.path = None;
    // A symlink to a device, and a
    // directory wearing a template
    // name, are not templates either.
    for (name, make) in [("device.dotx", true), ("folder.dotx", false)] {
        let path = dir.join(name);
        if make {
            std::os::unix::fs::symlink("/dev/null", &path).unwrap();
        } else {
            std::fs::create_dir(&path).unwrap();
        }
        assert!(v.attach_template(&path.to_string_lossy()).unwrap());
        let standing = snapshot(&v);
        let revision = v.content_revision();
        let err = v.update_styles_from_template().unwrap_err();
        assert_eq!(
            err,
            format!(
                "{} is not a regular file — styles cannot be updated from it",
                path.display()
            )
        );
        assert_eq!(v.content_revision(), revision);
        assert_eq!(snapshot(&v), standing, "{name} refusal mutates nothing");
    }
    // The engine's extension rule still
    // wins over the non-regular check:
    // a directory wearing a `.txt` name
    // gets the extension refusal, never
    // the non-regular one.
    let txt_folder = dir.join("folder.txt");
    std::fs::create_dir(&txt_folder).unwrap();
    assert!(v.attach_template(&txt_folder.to_string_lossy()).unwrap());
    let standing = snapshot(&v);
    let err = v.update_styles_from_template().unwrap_err();
    assert!(
        err.contains("is not a document or template with styles"),
        "{err}"
    );
    assert!(!err.contains("not a regular file"), "{err}");
    assert_eq!(snapshot(&v), standing, "extension refusal mutates nothing");
    // A missing path and a non-local
    // reference keep the engine's own
    // errors — never the non-regular
    // refusal synthesized for a file
    // that does not stand.
    let missing = dir.join("missing.dotx");
    assert!(v.attach_template(&missing.to_string_lossy()).unwrap());
    let standing = snapshot(&v);
    let revision = v.content_revision();
    let err = v.update_styles_from_template().unwrap_err();
    assert!(!err.contains("not a regular file"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert_eq!(snapshot(&v), standing, "missing-path error mutates nothing");
    assert!(v.attach_template("https://example.com/T.dotx").unwrap());
    let standing = snapshot(&v);
    let err = v.update_styles_from_template().unwrap_err();
    assert!(err.contains("is not a local file"), "{err}");
    assert!(!err.contains("not a regular file"), "{err}");
    assert!(v.session.doc.styles.get("Callout").is_none());
    assert_eq!(snapshot(&v), standing, "non-local error mutates nothing");
    // The ordinary path still updates: a
    // symlink to a regular template
    // through the link, referent
    // byte-exact.
    let (_tdir, template) = template_file("fifo-link");
    let referent = std::fs::read(&template).unwrap();
    let linked = dir.join("linked.dotx");
    std::os::unix::fs::symlink(&template, &linked).unwrap();
    assert!(v.attach_template(&linked.to_string_lossy()).unwrap());
    let report = v.update_styles_from_template().unwrap();
    assert!(
        report.added.iter().any(|name| name == "Callout"),
        "{report:?}"
    );
    assert_eq!(
        std::fs::read(&template).unwrap(),
        referent,
        "updating through the link leaves the referent byte-exact"
    );
    // The seeded existing style, which the
    // template does not carry, stands at
    // its distinct size through the update
    // — the value every refusal snapshot
    // above was holding exact.
    assert_eq!(
        v.session
            .doc
            .styles
            .get("Existing")
            .and_then(|style| style.chr.size),
        Some(17.0)
    );
    super::tests::fifo_child_done(
        "doc_view::templates_tests::template_update_fifo_refuses_at_once_and_stands",
    );
}

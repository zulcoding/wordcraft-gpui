//! Batch 34 tests: document properties / inspector
//! (engine core + custom properties,
//! `file.properties`) through the bridge API the
//! shell uses. Read-only inspection, apply with
//! no-op / undo / protected / validation honesty,
//! custom add / update / delete with typed, linked,
//! duplicate, and case honesty, and a `.docx`
//! round-trip included.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b34".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn edit(title: &str) -> DocumentPropertyEdit {
    DocumentPropertyEdit {
        title: title.to_string(),
        subject: "Quarterly".into(),
        author: "Ada".into(),
        keywords: "alpha, beta".into(),
        comments: "First line\nSecond line".into(),
        category: "Report".into(),
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("wc-bridge-properties-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn inspector_reads_core_and_custom_without_mutating() {
    let mut v = view("Body text.");
    v.session.doc.core.title = "Stored title".into();
    v.session.doc.core.creator = "Stored author".into();
    v.session.doc.core.last_modified_by = "Editor".into();
    v.session.doc.core.created = "2026-01-01T00:00:00Z".into();
    v.session.doc.core.modified = "2026-01-02T00:00:00Z".into();
    v.session.doc.core.revision = 7;
    v.session
        .doc
        .custom_props
        .push(wordcraft_engine::doc::CustomProp {
            name: "Project".into(),
            kind: "lpwstr".into(),
            value: "Atlas".into(),
            link_target: Some("ProjectMark".into()),
            odf_user_field: false,
        });
    v.session
        .doc
        .custom_props
        .push(wordcraft_engine::doc::CustomProp {
            name: "Count".into(),
            kind: "i4".into(),
            value: "42".into(),
            link_target: None,
            odf_user_field: false,
        });

    let content = v.content_revision();
    let dirty = v.dirty();
    let can_undo = v.can_undo();
    let props = v.document_properties();
    assert_eq!(props.title, "Stored title");
    assert_eq!(props.author, "Stored author");
    assert_eq!(props.last_modified_by, "Editor");
    assert_eq!(props.created, "2026-01-01T00:00:00Z");
    assert_eq!(props.modified, "2026-01-02T00:00:00Z");
    assert_eq!(props.revision, 7);
    assert_eq!(props.custom.len(), 2);
    assert!(props.custom[0].is_text());
    assert_eq!(props.custom[0].link_target.as_deref(), Some("ProjectMark"));
    assert!(!props.custom[1].is_text());
    assert_eq!(props.custom[1].kind, "i4");
    // Reading is not an edit: no revision, dirty, or
    // undo change stands behind the inspector.
    assert_eq!(v.content_revision(), content);
    assert_eq!(v.dirty(), dirty);
    assert_eq!(v.can_undo(), can_undo);
}

#[test]
fn apply_sets_the_six_undoes_and_no_ops_when_unchanged() {
    let mut v = view("Body text.");
    let content = v.content_revision();
    assert!(v.apply_document_properties(&edit("Report")).unwrap());
    let props = v.document_properties();
    assert_eq!(props.title, "Report");
    assert_eq!(props.subject, "Quarterly");
    assert_eq!(props.author, "Ada");
    assert_eq!(props.keywords, "alpha, beta");
    // A line break in comments stands exactly.
    assert_eq!(props.comments, "First line\nSecond line");
    assert_eq!(props.category, "Report");
    assert!(v.dirty(), "a property change is an unsaved change");
    assert!(v.content_revision() > content);

    // Applying what already stands changes nothing:
    // no revision bump, no new undo step.
    let content = v.content_revision();
    assert!(!v.apply_document_properties(&edit("Report")).unwrap());
    assert_eq!(v.content_revision(), content, "no-op bumps nothing");

    // One undo takes the whole apply back.
    v.undo().unwrap();
    assert_eq!(v.document_properties().title, "");
    assert_eq!(v.document_properties().author, "");
    v.redo().unwrap();
    assert_eq!(v.document_properties().title, "Report");

    // Spaces stand literally, never trimmed.
    let mut spaced = edit("  Report  ");
    spaced.author = " Ada ".into();
    assert!(v.apply_document_properties(&spaced).unwrap());
    assert_eq!(v.document_properties().title, "  Report  ");
    assert_eq!(v.document_properties().author, " Ada ");

    // Clearing is an edit too.
    assert!(
        v.apply_document_properties(&DocumentPropertyEdit::default())
            .unwrap()
    );
    assert_eq!(v.document_properties(), DocumentProperties::default());
}

#[test]
fn apply_refuses_control_characters_and_oversize_whole() {
    let mut v = view("Body text.");
    v.apply_document_properties(&edit("Kept")).unwrap();
    let content = v.content_revision();

    let mut bad = edit("New");
    bad.keywords = "alpha\u{7}beta".into();
    let err = v.apply_document_properties(&bad).unwrap_err();
    assert!(err.contains("XML cannot carry"), "{err}");

    let mut bad = edit("New");
    bad.comments = "marker \u{fffc}".into();
    assert!(v.apply_document_properties(&bad).is_err());

    let mut bad = edit("New");
    bad.title = "x".repeat(1024 * 1024 + 1);
    let err = v.apply_document_properties(&bad).unwrap_err();
    assert!(err.contains("1 MiB"), "{err}");

    // Every refusal is whole: the title the bad
    // edits carried never landed.
    assert_eq!(v.document_properties().title, "Kept");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
}

#[test]
fn non_xml_characters_refuse_and_the_boundary_round_trips() {
    // U+FFFE / U+FFFF are not control characters,
    // but XML 1.0 cannot carry them even as
    // character references: the saved file's
    // serializer drops them silently. Accepting
    // them would claim a value the next save
    // loses, so every property surface refuses
    // them whole — the editable six, a custom
    // value, and a custom name (saved as an XML
    // attribute value, dropped the same way).
    let mut v = view("Body text.");
    v.apply_document_properties(&edit("Kept")).unwrap();
    v.set_custom_document_property("Project", "Atlas").unwrap();
    let content = v.content_revision();

    for bad_char in ['\u{fffe}', '\u{ffff}'] {
        let mut bad = edit("New");
        bad.title = format!("Title{bad_char}");
        let err = v.apply_document_properties(&bad).unwrap_err();
        assert!(err.contains("XML cannot carry"), "{err}");

        let mut bad = edit("New");
        bad.comments = format!("note{bad_char}");
        assert!(v.apply_document_properties(&bad).is_err());

        let err = v
            .set_custom_document_property("Project", &format!("Atlas{bad_char}"))
            .unwrap_err();
        assert!(err.contains("XML cannot carry"), "{err}");
        let err = v
            .set_custom_document_property(&format!("Proj{bad_char}ect"), "Atlas")
            .unwrap_err();
        assert!(err.contains("XML cannot carry"), "{err}");
    }

    // Every refusal is whole: nothing landed, no
    // revision bumped behind one.
    assert_eq!(v.document_properties().title, "Kept");
    assert_eq!(v.document_properties().custom.len(), 1);
    assert_eq!(v.document_properties().custom[0].value, "Atlas");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // The boundary the serializer does carry —
    // U+FFFD, just below the refused pair, and an
    // astral noncharacter, which XML 1.0 allows —
    // is accepted and survives a save/reopen
    // exactly, in a core field, a custom name,
    // and a custom value alike. Refusing those
    // would be stricter than the file format.
    let dir = temp_dir("non-xml-boundary");
    let mut boundary = edit("Kept \u{fffd} \u{1fffe}");
    boundary.comments = "note \u{fffd}".into();
    v.apply_document_properties(&boundary).unwrap();
    v.set_custom_document_property("Proj\u{fffd}ect", "Atlas \u{fffd} \u{1fffe}")
        .unwrap();
    let path = dir.join("boundary.docx");
    v.save_to(&path).unwrap();

    let reopened = DocumentView::open_path(&path).unwrap();
    let props = reopened.document_properties();
    assert_eq!(props.title, "Kept \u{fffd} \u{1fffe}");
    assert_eq!(props.comments, "note \u{fffd}");
    let custom = props
        .custom
        .iter()
        .find(|prop| prop.name == "Proj\u{fffd}ect")
        .expect("boundary custom name survives");
    assert_eq!(custom.value, "Atlas \u{fffd} \u{1fffe}");
}

#[test]
fn protected_document_refuses_changes_not_reads_or_no_ops() {
    let mut v = view("Body text.");
    v.apply_document_properties(&edit("Kept")).unwrap();
    v.set_custom_document_property("Project", "Atlas").unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());

    // The inspector still reads.
    assert_eq!(v.document_properties().title, "Kept");
    // An unchanged apply asks for no change and
    // stands as a no-op even here.
    assert!(!v.apply_document_properties(&edit("Kept")).unwrap());
    assert_eq!(
        v.set_custom_document_property("Project", "Atlas")
            .unwrap()
            .value,
        "Atlas"
    );

    let content = v.content_revision();
    let err = v.apply_document_properties(&edit("Changed")).unwrap_err();
    assert!(err.contains("protection"), "{err}");
    assert!(v.set_custom_document_property("Project", "Other").is_err());
    assert!(v.set_custom_document_property("New", "x").is_err());
    assert!(v.remove_custom_document_property("Project").is_err());
    assert_eq!(v.document_properties().title, "Kept");
    assert_eq!(v.document_properties().custom.len(), 1);
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    v.session.doc.settings.protection = None;
    assert!(v.apply_document_properties(&edit("Changed")).unwrap());
    assert_eq!(v.document_properties().title, "Changed");
}

#[test]
fn custom_add_update_case_link_and_delete() {
    let mut v = view("Body text.");
    // Name trimmed, value literal.
    let added = v
        .set_custom_document_property("  Project  ", " Atlas ")
        .unwrap();
    assert_eq!(added.name, "Project");
    assert_eq!(added.value, " Atlas ");
    assert!(added.is_text());

    // Same name in another case updates in place and
    // keeps the file spelling; the return says so.
    let updated = v.set_custom_document_property("project", "Beacon").unwrap();
    assert_eq!(updated.name, "Project");
    assert_eq!(updated.value, "Beacon");
    assert_eq!(v.document_properties().custom.len(), 1);

    // Setting what stands is a no-op.
    let content = v.content_revision();
    v.set_custom_document_property("Project", "Beacon").unwrap();
    assert_eq!(v.content_revision(), content, "no-op bumps nothing");

    // A linked property keeps its bookmark link when
    // its text value is set.
    v.session.doc.custom_props[0].link_target = Some("ProjectMark".into());
    let linked = v
        .set_custom_document_property("Project", "Compass")
        .unwrap();
    assert_eq!(linked.link_target.as_deref(), Some("ProjectMark"));

    // Delete by the shown name; deleting again
    // refuses instead of claiming a second deletion.
    v.remove_custom_document_property("Project").unwrap();
    assert!(v.document_properties().custom.is_empty());
    let err = v.remove_custom_document_property("Project").unwrap_err();
    assert!(err.contains("no custom property"), "{err}");

    // Undo restores the deleted property.
    v.undo().unwrap();
    assert_eq!(v.document_properties().custom.len(), 1);
    assert_eq!(v.document_properties().custom[0].value, "Compass");

    // Setting the standing value under another case
    // is still a no-op.
    let content = v.content_revision();
    v.set_custom_document_property("project", "Compass")
        .unwrap();
    assert_eq!(
        v.content_revision(),
        content,
        "case-only no-op bumps nothing"
    );

    // A file property spelled with surrounding
    // spaces is updated in place under its exact
    // spelling, never duplicated beside itself.
    v.session.doc.custom_props[0].name = " Project ".into();
    let spaced = v.set_custom_document_property("Project", "Delta").unwrap();
    assert_eq!(spaced.name, " Project ");
    assert_eq!(spaced.value, "Delta");
    assert_eq!(v.document_properties().custom.len(), 1);
}

#[test]
fn custom_typed_and_duplicate_properties_refuse_honestly() {
    let mut v = view("Body text.");
    v.session
        .doc
        .custom_props
        .push(wordcraft_engine::doc::CustomProp {
            name: "Count".into(),
            kind: "i4".into(),
            value: "42".into(),
            link_target: None,
            odf_user_field: false,
        });
    let content = v.content_revision();
    // Setting a typed property would convert it to
    // text: refused whole, kind and value stand.
    let err = v.set_custom_document_property("count", "43").unwrap_err();
    assert!(err.contains("i4") && err.contains("convert"), "{err}");
    assert_eq!(v.document_properties().custom[0].kind, "i4");
    assert_eq!(v.document_properties().custom[0].value, "42");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    // Deleting it is the explicit act and works.
    v.remove_custom_document_property("Count").unwrap();
    assert!(v.document_properties().custom.is_empty());

    // Duplicate names differing only in case: set
    // and delete both refuse rather than acting on
    // the first / every match behind one row.
    for name in ["Project", "project"] {
        v.session
            .doc
            .custom_props
            .push(wordcraft_engine::doc::CustomProp {
                name: name.into(),
                kind: "lpwstr".into(),
                value: "x".into(),
                link_target: None,
                odf_user_field: false,
            });
    }
    let err = v.set_custom_document_property("Project", "y").unwrap_err();
    assert!(err.contains("more than one"), "{err}");
    let err = v.remove_custom_document_property("Project").unwrap_err();
    assert!(err.contains("more than one"), "{err}");
    assert_eq!(v.document_properties().custom.len(), 2);

    // Name validation: empty, overlong, control.
    assert!(v.set_custom_document_property("   ", "x").is_err());
    assert!(
        v.set_custom_document_property(&"n".repeat(256), "x")
            .is_err()
    );
    assert!(v.set_custom_document_property("bad\u{7}name", "x").is_err());
    assert!(
        v.set_custom_document_property("Ok", &"x".repeat(1024 * 1024 + 1))
            .is_err()
    );
}

#[test]
fn setting_a_title_clears_the_accessibility_doc_title_tip() {
    // Batch 33 left the docTitle finding report-only
    // for want of a title editor; this panel is it.
    let mut v = view("Plain body.");
    let rules = |v: &mut DocumentView| {
        v.accessibility_state()
            .issues
            .iter()
            .map(|issue| issue.rule.clone())
            .collect::<Vec<_>>()
    };
    assert!(rules(&mut v).contains(&"docTitle".to_string()));
    v.apply_document_properties(&edit("Now titled")).unwrap();
    assert!(!rules(&mut v).contains(&"docTitle".to_string()));
}

#[test]
fn properties_round_trip_docx() {
    let dir = temp_dir("round-trip");
    let mut v = view("Body text.");
    v.apply_document_properties(&edit("Round trip")).unwrap();
    v.set_custom_document_property("Project", "Atlas").unwrap();
    v.session
        .doc
        .custom_props
        .push(wordcraft_engine::doc::CustomProp {
            name: "Count".into(),
            kind: "i4".into(),
            value: "42".into(),
            link_target: None,
            odf_user_field: false,
        });
    let path = dir.join("properties.docx");
    v.save_to(&path).unwrap();

    let reopened = DocumentView::open_path(&path).unwrap();
    let props = reopened.document_properties();
    assert_eq!(props.title, "Round trip");
    assert_eq!(props.subject, "Quarterly");
    assert_eq!(props.author, "Ada");
    assert_eq!(props.keywords, "alpha, beta");
    assert_eq!(props.category, "Report");
    let project = props
        .custom
        .iter()
        .find(|prop| prop.name == "Project")
        .expect("custom text property survives");
    assert_eq!(project.value, "Atlas");
    assert!(project.is_text());
    let count = props
        .custom
        .iter()
        .find(|prop| prop.name == "Count")
        .expect("typed custom property survives");
    assert_eq!(count.kind, "i4");
    assert_eq!(count.value, "42");
}

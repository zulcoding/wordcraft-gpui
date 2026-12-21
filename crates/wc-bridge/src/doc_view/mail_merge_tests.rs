//! Batch 29 tests: mail merge panel (engine
//! `mailings.start` / `mailings.recipients` /
//! `mailings.insertField` / `mailings.addressBlock`
//! / `mailings.greetingLine` / `mailings.rules` /
//! `mailings.preview` / `mailings.goToRecord` /
//! `mailings.findRecipient` / `mailings.finish`)
//! through the bridge API the shell uses. Recipient
//! loading, field insert, preview and navigation,
//! refusal and protected honesty, finish to a file,
//! and `.docx` round-trip included.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b29".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn temp_dir(tag: &str) -> super::test_support::TestTempDir {
    super::test_support::temp_dir(&format!("mail-merge-{tag}"))
}

#[test]
fn recipients_fields_preview_and_navigation() {
    // A letter template: fields insert at the caret
    // replacing the selection, show placeholders
    // before any list loads, and are collected as
    // unknown until a list can fill them.
    let mut v = view("Dear NAME, welcome to CITY.");
    v.set_paragraph_selection_bytes(5, 9);
    let shown = v.insert_merge_field("Name").unwrap();
    assert_eq!(shown, "«Name»", "placeholder before recipients");
    v.set_paragraph_selection_bytes(21, 25);
    assert_eq!(v.selected_text(), "CITY");
    v.insert_merge_field("City").unwrap();
    let state = v.mail_merge_state();
    assert_eq!(state.kind, None, "no kind started yet: {state:?}");
    assert_eq!(state.doc_fields, ["Name", "City"]);
    assert_eq!(state.unknown_fields, ["Name", "City"]);
    assert!(state.has_merge_fields);
    assert_eq!((state.records, state.record), (0, 0));
    assert!(!state.preview);
    assert!(
        body_text(&v).contains("Dear «Name», welcome to «City»."),
        "placeholders stand: {:?}",
        body_text(&v)
    );
    // Preview and navigation refuse with no list.
    let content = v.content_revision();
    assert!(v.set_mail_merge_preview(true).is_err());
    assert!(v.go_to_mail_merge_record(1).is_err());
    assert!(v.find_mail_merge_recipient("Ada").is_err());
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // One undo takes back the last field insert,
    // selection and all; redo stands it again.
    v.undo().unwrap();
    assert_eq!(v.mail_merge_state().doc_fields, ["Name"]);
    v.redo().unwrap();
    assert_eq!(v.mail_merge_state().doc_fields, ["Name", "City"]);

    // Start letters and load a list: fields and
    // records read back, unknowns clear, and the
    // placeholders still stand until preview.
    assert_eq!(
        v.set_mail_merge_kind(MailMergeKind::Letters).unwrap(),
        MailMergeKind::Letters
    );
    let loaded = v
        .load_mail_merge_csv("Name,City\nAda,London\nGrace,Paris\n")
        .unwrap();
    assert_eq!(
        loaded,
        MailMergeRecipients::Loaded {
            fields: vec!["Name".to_string(), "City".to_string()],
            records: 2,
            sheet: None,
        }
    );
    let state = v.mail_merge_state();
    assert_eq!(state.kind, Some(MailMergeKind::Letters));
    assert_eq!((state.records, state.source_records), (2, 2));
    assert!(state.unknown_fields.is_empty(), "{state:?}");
    assert!(body_text(&v).contains("«Name»"), "not previewing yet");

    // Preview shows record 1's values; navigation
    // clamps past the end and reports the record
    // that stands; find jumps and a miss changes
    // nothing; preview off restores placeholders.
    let state = v.set_mail_merge_preview(true).unwrap();
    assert!(state.preview && state.record == 1, "{state:?}");
    assert!(
        body_text(&v).contains("Dear Ada, welcome to London."),
        "record 1 values: {:?}",
        body_text(&v)
    );
    let state = v.go_to_mail_merge_record(99).unwrap();
    assert_eq!(state.record, 2, "clamped to the last record");
    assert!(body_text(&v).contains("Dear Grace, welcome to Paris."));
    let state = v.find_mail_merge_recipient("london").unwrap();
    assert_eq!(state.record, 1, "find is case-insensitive");
    let content = v.content_revision();
    assert!(v.find_mail_merge_recipient("Nowhere").is_err());
    assert_eq!(v.mail_merge_state().record, 1, "a miss moves nothing");
    assert_eq!(v.content_revision(), content, "a miss bumps nothing");
    let state = v.set_mail_merge_preview(false).unwrap();
    assert!(!state.preview);
    assert!(body_text(&v).contains("Dear «Name»"), "placeholders back");

    // Address block and greeting line compose from
    // the list's columns; the rules insert as fields.
    let mut v = view("Hello\n");
    v.nav("caret.end", false).unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv(
        "FirstName,LastName,Address,City,PostalCode\nAda,Lovelace,12 Analytical Way,London,12345\n",
    )
    .unwrap();
    let shown = v.insert_greeting_line().unwrap();
    assert_eq!(shown, "«GreetingLine»");
    v.insert_text("\n").unwrap();
    v.insert_address_block().unwrap();
    v.insert_text("\n").unwrap();
    assert_eq!(v.insert_merge_rule(MailMergeRule::MergeRec).unwrap(), "");
    v.insert_merge_rule(MailMergeRule::Next).unwrap();
    v.set_mail_merge_preview(true).unwrap();
    let text = body_text(&v);
    assert!(text.contains("Dear Ada Lovelace,"), "greeting: {text:?}");
    assert!(text.contains("Ada Lovelace"), "address name: {text:?}");
    assert!(
        text.contains("12 Analytical Way"),
        "address street: {text:?}"
    );
    assert!(text.contains("London, 12345"), "address city: {text:?}");
    assert!(v.mail_merge_state().has_merge_fields);
}

#[test]
fn refusals_parse_and_protected_honesty() {
    // Bad field names refuse before any command:
    // selection, document, and revision stand.
    let mut v = view("Keep me");
    v.set_paragraph_selection_bytes(0, 4);
    let content = v.content_revision();
    for bad in ["", "   ", "Na\nme", "Na\u{1}me"] {
        assert!(v.insert_merge_field(bad).is_err(), "refused: {bad:?}");
    }
    assert!(v.insert_merge_field(&"N".repeat(201)).is_err());
    assert_eq!(body_text(&v), "Keep me");
    assert_eq!(v.selected_text(), "Keep", "selection intact");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // The document-field collection parses as the
    // engine does: MERGEFIELDX is not a merge field,
    // a quoted name keeps its spaces, a switch is
    // not part of the name, and MERGEFIELD"City"
    // names City. An IF on another field is not
    // mail merge's; an IF on a merge field is.
    let mut v = view("Fields: ");
    v.nav("caret.end", false).unwrap();
    for instr in [
        "MERGEFIELDX Nope",
        "mergefield \"First Name\" \\* Upper",
        "MERGEFIELD\"City\"",
        "IF { PAGE } = \"1\" \"one\" \"many\"",
    ] {
        v.run(
            "insert.field",
            serde_json::json!({ "instr": instr, "result": "" }),
        )
        .unwrap();
    }
    let state = v.mail_merge_state();
    assert_eq!(state.doc_fields, ["First Name", "City"], "{state:?}");
    assert!(state.has_merge_fields);
    let mut v = view("Plain ");
    v.nav("caret.end", false).unwrap();
    v.run(
        "insert.field",
        serde_json::json!({ "instr": "IF { PAGE } = \"1\" \"one\" \"many\"", "result": "" }),
    )
    .unwrap();
    assert!(
        !v.mail_merge_state().has_merge_fields,
        "an IF on PAGE is not a merge field"
    );

    // Column matching: case-insensitive, underscores
    // for spaces only when unambiguous. Two headers
    // that differ only by case make First_Name
    // ambiguous, so it stands unknown, not guessed.
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("First_Name").unwrap();
    v.load_mail_merge_csv("First Name,City\nAda,London\n")
        .unwrap();
    assert!(
        v.mail_merge_state().unknown_fields.is_empty(),
        "underscore matches the one spaced header"
    );
    v.session.merge.headers = vec!["First Name".to_string(), "first name".to_string()];
    assert_eq!(
        v.mail_merge_state().unknown_fields,
        ["First_Name"],
        "ambiguous underscore name fills nothing"
    );

    // Inside a generated list's entries an insert
    // refuses: the next update would delete it.
    let mut v = view("Smith v. Jones, 123 U.S. 456, held it.");
    v.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    v.mark_authority_citation("Smith v. Jones, 123 U.S. 456")
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_authorities().unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    let content = v.content_revision();
    assert!(v.insert_merge_field("Name").is_err(), "inside entries");
    assert!(v.insert_address_block().is_err(), "inside entries");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // A protected document refuses insert, preview,
    // navigation, find, and finish; the kind and the
    // recipient list (session state) still load, and
    // the shown results stay as they were.
    let dir = temp_dir("protected");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let before = body_text(&v);
    assert!(v.insert_merge_field("City").is_err(), "protected insert");
    assert!(v.set_mail_merge_preview(true).is_err(), "protected preview");
    assert!(v.go_to_mail_merge_record(2).is_err(), "protected go-to");
    assert!(
        v.find_mail_merge_recipient("Grace").is_err(),
        "protected find"
    );
    let target = dir.join("merged.docx");
    assert!(
        v.finish_mail_merge(&target, false).is_err(),
        "protected finish"
    );
    assert!(!target.exists(), "protected finish writes nothing");
    assert_eq!(body_text(&v), before, "protected refusals mutate nothing");
    assert_eq!(
        v.set_mail_merge_kind(MailMergeKind::Directory).unwrap(),
        MailMergeKind::Directory,
        "kind is session state"
    );
    let loaded = v.load_mail_merge_csv("Name\nHopper\n").unwrap();
    assert!(
        matches!(loaded, MailMergeRecipients::Loaded { records: 1, .. }),
        "list loads in a protected document: {loaded:?}"
    );
    assert_eq!(
        body_text(&v),
        before,
        "shown results stay as they were in a protected document"
    );
    v.session.doc.settings.protection = None;
}

#[test]
fn finish_to_file_letters_directory_current_and_refusals() {
    let dir = temp_dir("finish");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.insert_text(" of ").unwrap();
    v.insert_merge_field("City").unwrap();
    v.insert_text(".").unwrap();
    v.load_mail_merge_csv("Name,City\nAda,London\nGrace,Paris\n")
        .unwrap();

    // Refusals write nothing: no kind, a kind not
    // finished here, a non-.docx target.
    let target = dir.join("merged.docx");
    assert!(v.finish_mail_merge(&target, false).is_err(), "no kind yet");
    v.set_mail_merge_kind(MailMergeKind::Envelopes).unwrap();
    assert!(
        v.finish_mail_merge(&target, false).is_err(),
        "envelopes not finished as letters"
    );
    v.set_mail_merge_kind(MailMergeKind::Normal).unwrap();
    assert!(v.finish_mail_merge(&target, false).is_err(), "normal");
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    assert!(
        v.finish_mail_merge(&dir.join("merged.txt"), false).is_err(),
        "merged document is .docx"
    );
    assert!(!target.exists(), "refusals write nothing");

    // Letters finish to a file: both records, page
    // break between, no placeholders left, and the
    // template stands exactly as it was.
    let template_text = body_text(&v);
    let content = v.content_revision();
    let records = v.finish_mail_merge(&target, false).unwrap();
    assert_eq!(records, 2);
    assert_eq!(body_text(&v), template_text, "template unchanged");
    assert_eq!(v.content_revision(), content, "finish edits no template");
    assert_eq!(v.path(), None, "template path unchanged");
    let merged = DocumentView::open_path(&target).unwrap();
    let text = body_text(&merged);
    assert!(text.contains("Dear Ada of London."), "letter 1: {text:?}");
    assert!(text.contains("Dear Grace of Paris."), "letter 2: {text:?}");
    assert!(!text.contains('«'), "no placeholders merged: {text:?}");
    assert!(text.contains('\u{c}'), "page break between letters");
    assert!(!merged.mail_merge_state().has_merge_fields);

    // Current record only, after previewing record 2.
    v.set_mail_merge_preview(true).unwrap();
    v.go_to_mail_merge_record(2).unwrap();
    let current = dir.join("current.docx");
    assert_eq!(v.finish_mail_merge(&current, true).unwrap(), 1);
    let text = body_text(&DocumentView::open_path(&current).unwrap());
    assert!(text.contains("Dear Grace of Paris."), "{text:?}");
    assert!(!text.contains("Ada"), "only the current record: {text:?}");

    // Directory: records join without page breaks.
    v.set_mail_merge_preview(false).unwrap();
    v.set_mail_merge_kind(MailMergeKind::Directory).unwrap();
    let directory = dir.join("directory.docx");
    assert_eq!(v.finish_mail_merge(&directory, false).unwrap(), 2);
    let text = body_text(&DocumentView::open_path(&directory).unwrap());
    assert!(text.contains("Dear Ada of London."), "{text:?}");
    assert!(text.contains("Dear Grace of Paris."), "{text:?}");
    assert!(!text.contains('\u{c}'), "no page break in a directory");

    // The template's own file is refused as target.
    let template = dir.join("template.docx");
    v.save_to(&template).unwrap();
    let template_bytes = std::fs::read(&template).unwrap();
    assert!(v.finish_mail_merge(&template, false).is_err());
    assert_eq!(
        std::fs::read(&template).unwrap(),
        template_bytes,
        "template file untouched"
    );

    // No recipients, no merge fields, and an unknown
    // field each refuse before writing.
    let mut bare = view("Dear ");
    bare.nav("caret.end", false).unwrap();
    bare.insert_merge_field("Name").unwrap();
    bare.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    assert!(
        bare.finish_mail_merge(&dir.join("bare.docx"), false)
            .is_err(),
        "no recipients"
    );
    bare.load_mail_merge_csv("City\nLondon\n").unwrap();
    let err = bare
        .finish_mail_merge(&dir.join("bare.docx"), false)
        .unwrap_err();
    assert!(err.contains("«Name»"), "unknown field named: {err}");
    assert!(!dir.join("bare.docx").exists(), "refusal writes nothing");
    let mut plain = view("No fields here.");
    plain.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    plain.load_mail_merge_csv("Name\nAda\n").unwrap();
    assert!(
        plain
            .finish_mail_merge(&dir.join("plain.docx"), false)
            .is_err(),
        "no merge fields"
    );

    // A SKIPIF dropping every record finishes with
    // zero merged — reported as zero, file written.
    let mut skipped = view("Dear ");
    skipped.nav("caret.end", false).unwrap();
    skipped
        .run(
            "insert.field",
            serde_json::json!({
                "instr": "SKIPIF { MERGEFIELD City } = \"London\"",
                "result": ""
            }),
        )
        .unwrap();
    skipped.insert_merge_field("Name").unwrap();
    skipped.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    skipped
        .load_mail_merge_csv("Name,City\nAda,London\nGrace,London\n")
        .unwrap();
    let skipped_path = dir.join("skipped.docx");
    assert_eq!(skipped.finish_mail_merge(&skipped_path, false).unwrap(), 0);
    assert!(skipped_path.exists(), "empty merged document written");
}

#[test]
fn recipients_file_header_and_docx_round_trip() {
    let dir = temp_dir("files");
    // Recipients from a CSV file; a wrong extension
    // and a missing file refuse with the list as it
    // was.
    let csv = dir.join("people.csv");
    std::fs::write(&csv, "Name,City\nAda,London\n").unwrap();
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    let loaded = v.load_mail_merge_recipients(&csv, None).unwrap();
    assert!(
        matches!(loaded, MailMergeRecipients::Loaded { records: 1, .. }),
        "{loaded:?}"
    );
    assert!(
        v.load_mail_merge_recipients(&dir.join("people.docx"), None)
            .is_err(),
        "wrong extension refused"
    );
    assert!(
        v.load_mail_merge_recipients(&dir.join("missing.csv"), None)
            .is_err(),
        "missing file refused"
    );
    assert_eq!(
        v.mail_merge_state().records,
        1,
        "refusals keep the loaded list"
    );

    // A merge field in the header is collected, and
    // letters merge it per record.
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    v.insert_text("For ").unwrap();
    v.insert_merge_field("Name").unwrap();
    v.close_header_footer().unwrap();
    assert_eq!(v.mail_merge_state().doc_fields, ["Name"]);
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    let merged_path = dir.join("header-merged.docx");
    assert_eq!(v.finish_mail_merge(&merged_path, false).unwrap(), 2);
    let merged = DocumentView::open_path(&merged_path).unwrap();
    let headers: Vec<String> = merged
        .session
        .doc
        .parts
        .iter()
        .filter(|(_, part)| part.kind == wordcraft_engine::doc::PartKind::Header)
        .map(|(id, _)| merged.session.doc.plain_text(StoryRef::Part(*id)))
        .collect();
    assert!(
        headers.iter().any(|h| h.contains("For Ada")),
        "header merged for record 1: {headers:?}"
    );
    assert!(
        headers.iter().any(|h| h.contains("For Grace")),
        "header merged for record 2: {headers:?}"
    );

    // The template round-trips .docx with its merge
    // fields; kind and recipients are session state
    // and do not come back with it.
    let template = dir.join("template.docx");
    v.save_to(&template).unwrap();
    let mut reopened = DocumentView::open_path(&template).unwrap();
    let state = reopened.mail_merge_state();
    assert_eq!(state.doc_fields, ["Name"], "fields survive: {state:?}");
    assert_eq!(state.kind, None, "kind is session state");
    assert_eq!(state.records, 0, "recipients are session state");
    assert!(state.has_merge_fields);
    assert!(reopened.set_mail_merge_preview(true).is_err());
}

/// Dot PR #46 P2: the column an `IF` / `NEXTIF` /
/// `SKIPIF` rule tests is preflighted like a direct
/// field. A rule column the list cannot fill stands
/// in `doc_fields` / `unknown_fields` (so heading
/// and check-errors name it) and Finish refuses
/// before writing — a pre-existing target keeps its
/// bytes, no output replaces it. Without this the
/// engine compares the missing column against empty
/// and silently branches, advances, or skips wrong.
#[test]
fn rule_columns_preflight_refuses_finish_without_output() {
    let dir = temp_dir("rule-columns");
    for (tag, instr) in [
        ("if", "IF { MERGEFIELD Missing } = \"x\" \"yes\" \"no\""),
        ("nextif", "NEXTIF { MERGEFIELD Missing } = \"x\""),
        ("skipif", "SKIPIF { MERGEFIELD Missing } = \"x\""),
        // Lower-case keyword and a quoted name parse
        // as the engine parses them.
        ("quoted", "skipif { mergefield \"Miss ing\" } = \"x\""),
    ] {
        let mut v = view("Dear ");
        v.nav("caret.end", false).unwrap();
        v.run(
            "insert.field",
            serde_json::json!({ "instr": instr, "result": "" }),
        )
        .unwrap();
        v.insert_merge_field("Name").unwrap();
        v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
        v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
        let missing = if tag == "quoted" {
            "Miss ing"
        } else {
            "Missing"
        };
        let state = v.mail_merge_state();
        assert_eq!(
            state.doc_fields,
            [missing, "Name"],
            "{tag}: rule column collected: {state:?}"
        );
        assert_eq!(state.unknown_fields, [missing], "{tag}: {state:?}");
        let target = dir.join(format!("{tag}.docx"));
        std::fs::write(&target, b"sentinel").unwrap();
        let content = v.content_revision();
        let err = v.finish_mail_merge(&target, false).unwrap_err();
        assert!(
            err.contains(&format!("«{missing}»")),
            "{tag}: missing rule column named: {err}"
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"sentinel",
            "{tag}: refusal writes no output over the target"
        );
        assert_eq!(v.content_revision(), content, "{tag}: template stands");
    }

    // A NEXTIF / SKIPIF naming no merge field still
    // evaluates in the engine, against the empty
    // column name — that stands unknown and refuses
    // the same way, rather than skipping every
    // record whose comparison against empty holds.
    for (tag, instr) in [
        ("skipif-page", "SKIPIF { PAGE } = \"\""),
        ("nextif-bare", "NEXTIF = \"\""),
    ] {
        let mut v = view("Dear ");
        v.nav("caret.end", false).unwrap();
        v.run(
            "insert.field",
            serde_json::json!({ "instr": instr, "result": "" }),
        )
        .unwrap();
        v.insert_merge_field("Name").unwrap();
        v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
        v.load_mail_merge_csv("Name\nAda\n").unwrap();
        assert_eq!(v.mail_merge_state().unknown_fields, [""], "{tag}");
        let target = dir.join(format!("{tag}.docx"));
        assert!(v.finish_mail_merge(&target, false).is_err(), "{tag}");
        assert!(!target.exists(), "{tag}: refusal writes nothing");
    }

    // Positive controls: a rule column the list can
    // fill — underscores for spaces included — is
    // known and finishes; an IF on another field is
    // not mail merge's and blocks nothing. A rule
    // column also standing as a direct field is
    // collected once.
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.run(
        "insert.field",
        serde_json::json!({
            "instr": "IF { MERGEFIELD First_Name } = \"Ada\" \"yes\" \"no\"",
            "result": ""
        }),
    )
    .unwrap();
    v.run(
        "insert.field",
        serde_json::json!({
            "instr": "IF { PAGE } = \"1\" \"one\" \"many\"",
            "result": ""
        }),
    )
    .unwrap();
    v.insert_merge_field("First_Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("First Name\nAda\nGrace\n").unwrap();
    let state = v.mail_merge_state();
    assert_eq!(
        state.doc_fields,
        ["First_Name"],
        "collected once: {state:?}"
    );
    assert!(state.unknown_fields.is_empty(), "{state:?}");
    let target = dir.join("rule-ok.docx");
    assert_eq!(v.finish_mail_merge(&target, false).unwrap(), 2);
    let text = body_text(&DocumentView::open_path(&target).unwrap());
    assert!(text.contains("yes"), "rule branch merged: {text:?}");
    assert!(text.contains("no"), "rule branch merged: {text:?}");
}

/// Dot PR #46 P1: distinct recipients / finish paths
/// differing only in a non-UTF-8 byte collapse onto
/// the same lossy string — loading or writing
/// through that string could read a different list,
/// or overwrite a different file, than the one
/// picked (the replacement-character file standing
/// by). Both refuse before any command runs, the
/// loaded list and the bystander file stand, and
/// the same work under UTF-8 names succeeds.
#[cfg(unix)]
#[test]
fn non_utf8_recipients_and_finish_paths_refused_without_mutation() {
    use std::os::unix::ffi::OsStrExt;

    let dir = temp_dir("non-utf8");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();

    // Recipients: two distinct non-UTF-8 lists and
    // the lossy-collision file they would both name.
    let a = dir.join(std::ffi::OsStr::from_bytes(b"people-\xff.csv"));
    let b = dir.join(std::ffi::OsStr::from_bytes(b"people-\xfe.csv"));
    assert_ne!(a, b, "distinct paths on disk");
    assert_eq!(
        a.to_string_lossy(),
        b.to_string_lossy(),
        "…that a lossy conversion would collapse into one"
    );
    std::fs::write(&a, "Name\nMallory\n").unwrap();
    std::fs::write(&b, "Name\nMallory\n").unwrap();
    std::fs::write(dir.join("people-\u{fffd}.csv"), "Name\nMallory\n").unwrap();
    let content = v.content_revision();
    for bad in [&a, &b] {
        let err = v.load_mail_merge_recipients(bad, None).unwrap_err();
        assert!(err.contains("non-UTF-8"), "honest refusal: {err}");
    }
    assert_eq!(v.mail_merge_state().records, 2, "loaded list stands");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");

    // Finish: two distinct non-UTF-8 targets and
    // the lossy-collision file, holding sentinel
    // bytes a lossy write would overwrite.
    let a = dir.join(std::ffi::OsStr::from_bytes(b"merged-\xff.docx"));
    let b = dir.join(std::ffi::OsStr::from_bytes(b"merged-\xfe.docx"));
    let collision = dir.join("merged-\u{fffd}.docx");
    std::fs::write(&collision, b"sentinel").unwrap();
    let template_text = body_text(&v);
    for bad in [&a, &b] {
        let err = v.finish_mail_merge(bad, false).unwrap_err();
        assert!(err.contains("non-UTF-8"), "honest refusal: {err}");
        assert!(!bad.exists(), "refusal writes no output");
    }
    assert_eq!(
        std::fs::read(&collision).unwrap(),
        b"sentinel",
        "the lossy-collision file is untouched"
    );
    assert_eq!(body_text(&v), template_text, "template stands");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");

    // Positive controls: UTF-8 names load and finish.
    let csv = dir.join("people.csv");
    std::fs::write(&csv, "Name\nAda\nGrace\n").unwrap();
    assert!(matches!(
        v.load_mail_merge_recipients(&csv, None).unwrap(),
        MailMergeRecipients::Loaded { records: 2, .. }
    ));
    let target = dir.join("merged.docx");
    assert_eq!(v.finish_mail_merge(&target, false).unwrap(), 2);
    assert!(target.exists(), "UTF-8 target written");
}

/// Dot PR #46 (89): undo/redo swapped the document
/// but not the session's preview record, so the
/// body, the panel heading (preview + record from
/// `mail_merge_state`), and a current-record Finish
/// could each name a different recipient. The
/// preview record now travels with history: undo
/// restores the record the restored document shows,
/// redo restores the one it returns to, and body,
/// heading, and current-record export agree at
/// every step.
#[test]
fn undo_redo_restores_preview_record_body_heading_and_export() {
    let dir = temp_dir("undo-preview");
    let current_export = |v: &mut DocumentView, tag: &str| {
        let path = dir.join(format!("{tag}.docx"));
        assert_eq!(v.finish_mail_merge(&path, true).unwrap(), 1, "{tag}");
        body_text(&DocumentView::open_path(&path).unwrap())
    };
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.insert_text(" of ").unwrap();
    v.insert_merge_field("City").unwrap();
    v.insert_text(".").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name,City\nAda,London\nGrace,Paris\n")
        .unwrap();

    // Preview record 1, then record 2: body, heading
    // state, and current export all name Grace.
    v.set_mail_merge_preview(true).unwrap();
    let state = v.go_to_mail_merge_record(2).unwrap();
    assert!(state.preview && state.record == 2, "{state:?}");
    assert!(
        body_text(&v).contains("Dear Grace of Paris."),
        "body: {}",
        body_text(&v)
    );
    let text = current_export(&mut v, "record2");
    assert!(text.contains("Dear Grace of Paris."), "{text:?}");
    assert!(!text.contains("Ada"), "only record 2: {text:?}");

    // Undo the navigation: record 1 everywhere, not
    // a record-1 body under a record-2 heading
    // exporting Grace.
    v.undo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 1, "heading: {state:?}");
    assert!(
        body_text(&v).contains("Dear Ada of London."),
        "body: {}",
        body_text(&v)
    );
    let text = current_export(&mut v, "undo-record1");
    assert!(text.contains("Dear Ada of London."), "export: {text:?}");
    assert!(!text.contains("Grace"), "only record 1: {text:?}");

    // Redo returns to record 2 everywhere.
    v.redo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 2, "heading: {state:?}");
    assert!(body_text(&v).contains("Dear Grace of Paris."));
    let text = current_export(&mut v, "redo-record2");
    assert!(text.contains("Dear Grace of Paris."), "export: {text:?}");

    // Undo twice more crosses Preview Results itself:
    // placeholders stand, the heading claims no
    // preview, and the current record is record 1.
    v.undo().unwrap();
    v.undo().unwrap();
    let state = v.mail_merge_state();
    assert!(!state.preview && state.record == 1, "heading: {state:?}");
    assert!(
        body_text(&v).contains("Dear «Name» of «City»."),
        "body: {}",
        body_text(&v)
    );
    let text = current_export(&mut v, "undo-preview-off");
    assert!(text.contains("Dear Ada of London."), "export: {text:?}");

    // Redo twice stands preview record 2 again.
    v.redo().unwrap();
    v.redo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 2, "heading: {state:?}");
    assert!(body_text(&v).contains("Dear Grace of Paris."));

    // An ordinary edit while previewing record 2
    // keeps the record through its own undo/redo:
    // restoration, not invalidation on any history
    // move.
    v.nav("caret.end", false).unwrap();
    v.insert_text("!").unwrap();
    v.undo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 2, "heading: {state:?}");
    assert!(body_text(&v).contains("Dear Grace of Paris."));
    assert!(!body_text(&v).contains('!'), "edit undone");
    v.redo().unwrap();
    assert!(body_text(&v).contains("Dear Grace of Paris.!"));

    // A new edit after undoing to record 1 branches
    // history: redo replays the branch at record 1,
    // never the abandoned record-2 navigation.
    v.undo().unwrap();
    v.undo().unwrap();
    assert_eq!(v.mail_merge_state().record, 1);
    v.nav("caret.end", false).unwrap();
    v.insert_text("?").unwrap();
    assert!(!v.can_redo(), "branch clears redo");
    v.undo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 1, "heading: {state:?}");
    assert!(body_text(&v).contains("Dear Ada of London."));
    v.redo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 1, "heading: {state:?}");
    assert!(
        body_text(&v).contains("Dear Ada of London.?"),
        "body: {}",
        body_text(&v)
    );
    let text = current_export(&mut v, "branch-record1");
    assert!(text.contains("Dear Ada of London.?"), "export: {text:?}");
    assert!(!text.contains("Grace"), "only record 1: {text:?}");

    // Reloading recipients is session state with no
    // undo step of its own; undoing across it must
    // still not resurrect the old list's values
    // under the new list's heading. The restored
    // record is re-shown from the list that stands.
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    v.set_mail_merge_preview(true).unwrap();
    v.go_to_mail_merge_record(2).unwrap();
    assert!(body_text(&v).contains("Dear Grace"));
    v.load_mail_merge_csv("Name\nHopper\nTuring\n").unwrap();
    assert!(body_text(&v).contains("Dear Hopper"), "new list, record 1");
    v.undo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 1, "heading: {state:?}");
    assert!(
        body_text(&v).contains("Dear Hopper"),
        "body from the standing list: {}",
        body_text(&v)
    );
    let text = current_export(&mut v, "reload-undo");
    assert!(text.contains("Dear Hopper"), "export: {text:?}");
    v.redo().unwrap();
    let state = v.mail_merge_state();
    assert!(state.preview && state.record == 1, "heading: {state:?}");
    assert!(body_text(&v).contains("Dear Hopper"));
}

#[test]
fn refused_merge_field_inserts_keep_autocap_pronoun_continuation() {
    // Batch 74 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected merge-field,
    // address-block, greeting-line, or rule insert
    // into the guard and rolling back cleared it, so
    // a refusal that changed nothing ate the reversal
    // and the Backspace after it left `I` standing.
    // The guard's refusal is now asked for at the
    // standing selection before anything commits:
    // no command runs, no snapshot restores, and the
    // reversal survives all four.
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
    let text = body_text(&v);
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.insert_merge_field("Name").unwrap_err();
    assert!(
        err.contains("mailings.insertField") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_address_block().unwrap_err();
    assert!(
        err.contains("mailings.addressBlock") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_greeting_line().unwrap_err();
    assert!(
        err.contains("mailings.greetingLine") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_merge_rule(MailMergeRule::Next).unwrap_err();
    assert!(
        err.contains("mailings.rules") && err.contains("protected"),
        "{err}"
    );
    assert!(
        !v.mail_merge_state().has_merge_fields,
        "no merge field landed"
    );
    assert_eq!(body_text(&v), text, "refusals edit nothing");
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
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused merge inserts"
    );
}

#[cfg(unix)]
#[test]
fn finish_target_fifo_refuses_at_once_and_stands() {
    // Batch 290: the engine writes the merged
    // document by pathname, so a FIFO standing
    // at the `.docx` target blocked its write
    // open until a reader appeared and hung
    // the UI thread. The bridge refuses a
    // non-regular target by name before the
    // engine runs.
    if !super::tests::fifo_deadline_child(
        "doc_view::mail_merge_tests::finish_target_fifo_refuses_at_once_and_stands",
    ) {
        return;
    }
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let dir = temp_dir("finish-fifo");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.insert_text(".").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    // Batch 291 (Dot #308 P3): stand on the
    // second recipient with a distinct
    // selection, so a refusal that quietly
    // moves the current record, replaces the
    // rows, or moves the caret cannot pass on
    // count/revision alone.
    v.set_mail_merge_preview(true).unwrap();
    v.go_to_mail_merge_record(2).unwrap();
    v.set_paragraph_selection_bytes(0, 4);
    let template_text = body_text(&v);
    let content = v.content_revision();
    let merge_snapshot = (
        v.mail_merge_state(),
        v.session.merge.rows.clone(),
        v.paragraph_selection_bytes(),
        v.save_selection(),
    );
    assert_eq!(merge_snapshot.0.record, 2, "second recipient stands");
    assert!(merge_snapshot.0.preview, "preview stands");
    assert_eq!(
        merge_snapshot.1,
        vec![vec!["Ada".to_string()], vec!["Grace".to_string()]],
        "loaded rows stand"
    );
    assert_eq!(merge_snapshot.2, (0, 4), "distinct selection stands");
    // Dot #309 P3: assert immediately after
    // each refusal leg, not only after the
    // whole sequence — a transient move a
    // later refusal restores must still fail.
    macro_rules! assert_snapshot {
        ($leg:literal) => {
            assert_eq!(
                (
                    v.mail_merge_state(),
                    v.session.merge.rows.clone(),
                    v.paragraph_selection_bytes(),
                    v.save_selection(),
                ),
                merge_snapshot,
                concat!($leg, " keeps record, rows, and selection exact")
            )
        };
    }

    let fifo = dir.join("merged.docx");
    let c_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);

    // A protected document still refuses as
    // protected, not by the target's shape.
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.finish_mail_merge(&fifo, false).unwrap_err();
    assert!(
        err.contains("mailings.finish") && err.contains("protected"),
        "protected refusal wins: {err}"
    );
    v.session.doc.settings.protection = None;
    assert_snapshot!("protected refusal");

    let err = v.finish_mail_merge(&fifo, false).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{} is not a regular file — the merged document cannot be written there",
            fifo.display()
        )
    );
    assert!(
        std::fs::symlink_metadata(&fifo)
            .unwrap()
            .file_type()
            .is_fifo(),
        "the FIFO stands"
    );
    assert_snapshot!("FIFO refusal");

    // A device behind a symlink and a folder
    // refuse the same way; a non-.docx FIFO
    // keeps the extension refusal.
    let device = dir.join("device.docx");
    std::os::unix::fs::symlink("/dev/null", &device).unwrap();
    assert_eq!(
        v.finish_mail_merge(&device, false).unwrap_err(),
        format!(
            "{} is not a regular file — the merged document cannot be written there",
            device.display()
        )
    );
    assert_snapshot!("device refusal");
    let folder = dir.join("folder.docx");
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(
        v.finish_mail_merge(&folder, false).unwrap_err(),
        format!(
            "{} is not a regular file — the merged document cannot be written there",
            folder.display()
        )
    );
    assert_snapshot!("folder refusal");
    let txt_fifo = dir.join("merged.txt");
    let c_txt = std::ffi::CString::new(txt_fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_txt.as_ptr(), 0o600) }, 0);
    assert_eq!(
        v.finish_mail_merge(&txt_fifo, false).unwrap_err(),
        format!(
            "{}: the merged document is written as .docx",
            txt_fifo.display()
        )
    );
    assert_snapshot!("extension refusal");

    // Dot #309 P2: a `.docx` link to a `.txt`
    // referent must refuse — the engine picks
    // the format from the referent name it is
    // handed and would write plain text.
    // Link and referent stand byte-exact.
    let txt_referent = dir.join("referent.txt");
    std::fs::write(&txt_referent, b"seed").unwrap();
    let txt_linked = dir.join("txt-linked.docx");
    std::os::unix::fs::symlink(&txt_referent, &txt_linked).unwrap();
    let txt_link_ino = std::fs::symlink_metadata(&txt_linked).unwrap().ino();
    assert_eq!(
        v.finish_mail_merge(&txt_linked, false).unwrap_err(),
        format!(
            "{} points to {}: the merged document is written as .docx, \
             so the link target must be a .docx file",
            txt_linked.display(),
            std::fs::canonicalize(&txt_referent).unwrap().display()
        )
    );
    assert!(
        std::fs::symlink_metadata(&txt_linked)
            .unwrap()
            .file_type()
            .is_symlink(),
        "txt link stands"
    );
    assert_eq!(
        std::fs::symlink_metadata(&txt_linked).unwrap().ino(),
        txt_link_ino,
        "same txt link inode"
    );
    assert_eq!(std::fs::read_link(&txt_linked).unwrap(), txt_referent);
    assert_eq!(
        std::fs::read(&txt_referent).unwrap(),
        b"seed",
        "txt referent byte-exact"
    );
    assert_snapshot!("non-docx referent refusal");

    assert_eq!(body_text(&v), template_text, "refusals edit nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.path(), None, "template path unchanged");

    // A symlink to a regular file finishes
    // through the link, and a missing target
    // is created, exactly as before.
    let referent = dir.join("referent.docx");
    std::fs::write(&referent, b"old").unwrap();
    let linked = dir.join("linked.docx");
    std::os::unix::fs::symlink(&referent, &linked).unwrap();
    // Batch 291 (Dot #308 P3): pin the link
    // itself, not just readable bytes through
    // its name — replacing the symlink with a
    // regular document must fail.
    let link_before = std::fs::symlink_metadata(&linked).unwrap();
    assert!(link_before.file_type().is_symlink(), "link stands before");
    assert_eq!(std::fs::read_link(&linked).unwrap(), referent);
    assert_eq!(v.finish_mail_merge(&linked, false).unwrap(), 2);
    let link_after = std::fs::symlink_metadata(&linked).unwrap();
    assert!(link_after.file_type().is_symlink(), "link itself survives");
    assert_eq!(link_after.ino(), link_before.ino(), "same link inode");
    assert_eq!(std::fs::read_link(&linked).unwrap(), referent);
    let text = body_text(&DocumentView::open_path(&linked).unwrap());
    assert!(text.contains("Dear Ada."), "{text:?}");
    assert!(text.contains("Dear Grace."), "{text:?}");
    // The referent itself took the merged
    // document; it no longer holds the seed.
    let referent_text = body_text(&DocumentView::open_path(&referent).unwrap());
    assert!(referent_text.contains("Dear Ada."), "{referent_text:?}");
    assert!(referent_text.contains("Dear Grace."), "{referent_text:?}");
    assert_ne!(
        std::fs::read(&referent).unwrap(),
        b"old",
        "referent updated in place"
    );
    let fresh = dir.join("fresh.docx");
    assert_eq!(v.finish_mail_merge(&fresh, false).unwrap(), 2);
    assert!(fresh.is_file(), "missing target created");

    super::tests::fifo_child_done(
        "doc_view::mail_merge_tests::finish_target_fifo_refuses_at_once_and_stands",
    );
}

/// Batch 333: finishing onto a standing
/// private target must keep its mode.
/// The pinned engine writes through
/// `io::save_path` / `safe_save`, which
/// preserves an existing regular
/// target's permissions, keeps staging
/// private, and applies the default
/// mode only to a new target — and on
/// macOS deliberately falls back to
/// creating just the chosen new file
/// when a sibling temp is refused
/// (Dot PR #351 P2: a bridge wrapper
/// requiring a sibling tmp first broke
/// that fallback for no defect). This
/// pins the contract at the bridge API
/// so an engine bump that widened a
/// private merged document fails here.
/// Batch 359: the engine tmp inode
/// took the creator's group, so a
/// grouped target kept 0640 while
/// changing who may read (batch
/// 356/358). Finish now stages
/// privately beside the target and
/// publishes through the bridge
/// atomic write; the standing group
/// stands too, and no staging file
/// is left behind. The macOS
/// chosen-new-file fallback for a
/// refused sibling staging file
/// stands (Dot PR #351 P2).
#[cfg(unix)]
#[test]
fn finish_preserves_standing_target_mode() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let dir = temp_dir("finish-mode");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();

    for (name, mode) in [("private.docx", 0o600), ("group.docx", 0o640)] {
        let target = dir.join(name);
        std::fs::write(&target, b"sentinel").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o7777,
            mode,
            "fixture mode stands before finish"
        );
        assert_eq!(v.finish_mail_merge(&target, false).unwrap(), 2);
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o7777,
            mode,
            "standing mode preserved across finish"
        );
        let text = body_text(&DocumentView::open_path(&target).unwrap());
        assert!(text.contains("Dear Ada"), "merged content: {text:?}");
        assert!(text.contains("Dear Grace"), "merged content: {text:?}");
    }

    // Batch 359: the standing group
    // stands too. Stand the target
    // under a second group when this
    // process has one and name the
    // branch that ran, as batch 358;
    // batch 360 re-runs this test in a
    // child so the marker is required,
    // not captured away, and the
    // helper's differing-group and
    // refusal legs are pinned
    // deterministically in
    // preferences_tests.
    {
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
        let grouped = dir.join("grouped.docx");
        std::fs::write(&grouped, b"sentinel").unwrap();
        std::fs::set_permissions(&grouped, std::fs::Permissions::from_mode(0o640)).unwrap();
        if let Some(gid) = alternate {
            println!("WC_MERGE_GID_BRANCH alternate-group");
            let c_path = std::ffi::CString::new(grouped.as_os_str().as_encoded_bytes()).unwrap();
            let rc = unsafe { libc::chown(c_path.as_ptr(), !0, gid) };
            assert_eq!(rc, 0, "fixture stands under the alternate group");
            assert_eq!(
                std::fs::metadata(&grouped).unwrap().gid(),
                gid,
                "grouped fixture group read back before finish"
            );
        } else {
            println!("WC_MERGE_GID_BRANCH same-group");
        }
        let standing_gid = std::fs::metadata(&grouped).unwrap().gid();
        let standing_uid = std::fs::metadata(&grouped).unwrap().uid();
        assert_eq!(v.finish_mail_merge(&grouped, false).unwrap(), 2);
        assert_eq!(
            std::fs::metadata(&grouped).unwrap().uid(),
            standing_uid,
            "finish keeps the standing owner"
        );
        assert_eq!(
            std::fs::metadata(&grouped).unwrap().gid(),
            standing_gid,
            "finish keeps the standing group owner"
        );
        assert_eq!(
            std::fs::metadata(&grouped).unwrap().permissions().mode() & 0o7777,
            0o640,
            "grouped mode stands across finish"
        );
        let text = body_text(&DocumentView::open_path(&grouped).unwrap());
        assert!(text.contains("Dear Ada"), "merged content: {text:?}");
    }

    // A fresh target is still created.
    let fresh = dir.join("fresh.docx");
    assert_eq!(v.finish_mail_merge(&fresh, false).unwrap(), 2);
    assert!(fresh.is_file(), "missing target created");

    // No staging file is left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".wordcraft-merge-"))
        .collect();
    assert!(leftovers.is_empty(), "staging cleaned up: {leftovers:?}");
}

/// Batch 360 (Dot PR #378 P3): the
/// grouped leg above names its branch,
/// but the harness captures the marker,
/// so a same-group CI run read as a
/// differing-group proof. Re-run it in a
/// child and require the marker, as
/// batch 357 did for preferences.
#[cfg(unix)]
#[test]
fn finish_group_branch_is_named_in_child() {
    super::test_support::gid_branch_named_in_child(
        "doc_view::mail_merge_tests::finish_preserves_standing_target_mode",
        "WC_MERGE_GID_BRANCH",
    );
}

/// Batch 374: mail-merge finish approves
/// the explicit target as it stands when
/// the act starts; a version landing
/// while the engine generates the merged
/// document refuses at publication
/// instead of being overwritten sight
/// unseen. Unix-only: the snapshot
/// binding is Unix-only (Dot PR #391 P3).
#[cfg(unix)]
#[test]
fn finish_refuses_change_landing_during_generation() {
    let dir = temp_dir("finish-window");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    let target = dir.join("merged.docx");
    std::fs::write(&target, b"PK\x03\x04standing").unwrap();
    let landed = target.clone();
    v.save_serialize_hook = Some(Box::new(move || {
        std::fs::write(&landed, b"PK\x03\x04landed-during-generation").unwrap();
    }));
    let err = v.finish_mail_merge(&target, false).unwrap_err();
    assert!(err.contains("changed while saving"), "{err}");
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"PK\x03\x04landed-during-generation",
        "landed bytes stand"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".wordcraft-merge-"))
        .collect();
    assert!(leftovers.is_empty(), "staging cleaned up: {leftovers:?}");
}

/// Batch 374 round 2 (Dot PR #393 P2):
/// the snapshot binds the referent, so a
/// picked link retargeted during
/// generation (current.docx A -> B) must
/// refuse before publication — A and B
/// both stand, no success is reported
/// for output at the unpicked location,
/// and staging is cleaned up.
#[cfg(unix)]
#[test]
fn finish_refuses_link_retargeted_during_generation() {
    let dir = temp_dir("finish-retarget");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    let a = dir.join("a.docx");
    let b = dir.join("b.docx");
    std::fs::write(&a, b"PK\x03\x04standing-a").unwrap();
    std::fs::write(&b, b"PK\x03\x04standing-b").unwrap();
    let current = dir.join("current.docx");
    std::os::unix::fs::symlink(&a, &current).unwrap();
    let link = current.clone();
    let target_b = b.clone();
    v.save_serialize_hook = Some(Box::new(move || {
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&target_b, &link).unwrap();
    }));
    let err = v.finish_mail_merge(&current, false).unwrap_err();
    assert!(err.contains("changed while saving"), "{err}");
    assert_eq!(
        std::fs::read(&a).unwrap(),
        b"PK\x03\x04standing-a",
        "A stands"
    );
    assert_eq!(
        std::fs::read(&b).unwrap(),
        b"PK\x03\x04standing-b",
        "B stands"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".wordcraft-merge-"))
        .collect();
    assert!(leftovers.is_empty(), "staging cleaned up: {leftovers:?}");
}

/// Batch 374 round 3 (Dot PR #393 R2
/// P2): the link check must also run
/// inside the writer, after the tmp is
/// written and synced — a retarget
/// landing in that I/O window refuses
/// before the rename, A and B stand, and
/// tmp + staging are cleaned up. The
/// before-revalidate seam lands the
/// retarget at exactly that point.
#[cfg(unix)]
#[test]
fn finish_refuses_link_retargeted_during_writer() {
    let dir = temp_dir("finish-retarget-writer");
    let mut v = view("Dear ");
    v.nav("caret.end", false).unwrap();
    v.insert_merge_field("Name").unwrap();
    v.set_mail_merge_kind(MailMergeKind::Letters).unwrap();
    v.load_mail_merge_csv("Name\nAda\nGrace\n").unwrap();
    let a = dir.join("a.docx");
    let b = dir.join("b.docx");
    std::fs::write(&a, b"PK\x03\x04standing-a").unwrap();
    std::fs::write(&b, b"PK\x03\x04standing-b").unwrap();
    let current = dir.join("current.docx");
    std::os::unix::fs::symlink(&a, &current).unwrap();
    let link = current.clone();
    let target_b = b.clone();
    v.finish_revalidate_hook = Some(Box::new(move || {
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&target_b, &link).unwrap();
    }));
    let err = v.finish_mail_merge(&current, false).unwrap_err();
    assert!(err.contains("changed while saving"), "{err}");
    assert_eq!(
        std::fs::read(&a).unwrap(),
        b"PK\x03\x04standing-a",
        "A stands"
    );
    assert_eq!(
        std::fs::read(&b).unwrap(),
        b"PK\x03\x04standing-b",
        "B stands"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".wordcraft-merge-") || name.starts_with(".wc-tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "staging and tmp cleaned up: {leftovers:?}"
    );
}

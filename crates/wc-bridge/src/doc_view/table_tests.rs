//! Batch 13 table tests: insert picker sizes, Tab /
//! Shift+Tab cell navigation, add/delete row/column, cell
//! selection, undo, protected guard, and save/reopen —
//! through the bridge API the GPUI shell uses, on real
//! engine documents. Every mutation is an engine command
//! (`insert.table`, `text.tab` / `text.backTab`,
//! `table.insertRow*` / `insertColumn*` / `deleteRow` /
//! `deleteColumn`, `table.select*`), never reimplemented
//! here, so merged cells, undo grouping, the protected
//! guard, and .docx round-trip are the engine's own.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;
use wordcraft_engine::doc::{Block, Document};

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "table".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

/// Grid contents of the first body table, cell by cell —
/// ground truth beside the bridge-state assertions.
fn grid(v: &DocumentView) -> Vec<Vec<String>> {
    for block in &v.session.doc.body {
        if let Block::Table(table) = &**block {
            return table
                .rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|cell| {
                            cell.blocks
                                .iter()
                                .filter_map(|b| match &**b {
                                    Block::Para(p) => Some(p.plain_text()),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .collect()
                })
                .collect();
        }
    }
    Vec::new()
}

/// Insert a table at the caret and type `cells` into it
/// row by row, Tabbing between cells (which also proves
/// Tab selects the next cell: typing replaces, never
/// appends to, a filled cell visited again).
fn filled(rows: usize, cols: usize, cells: &[&str]) -> DocumentView {
    assert_eq!(cells.len(), rows * cols, "fixture fills every cell");
    let mut v = view("alpha beta");
    v.insert_table(rows, cols).unwrap();
    for (i, text) in cells.iter().enumerate() {
        if i > 0 {
            v.tab().unwrap();
        }
        v.insert_text(text).unwrap();
    }
    v
}

#[test]
fn table_insert_state_and_invalid_sizes_refuse() {
    let mut v = view("alpha beta");
    assert_eq!(v.table_state(), None, "no table at a plain caret");

    // Invalid sizes refuse before any command runs.
    let rev = v.revision();
    for (rows, cols) in [
        (0, 2),
        (2, 0),
        (0, 0),
        (MAX_TABLE_ROWS + 1, 2),
        (2, MAX_TABLE_COLS + 1),
    ] {
        assert!(v.insert_table(rows, cols).is_err(), "{rows}x{cols} refused");
    }
    assert_eq!(v.revision(), rev, "refusals bump nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusals record nothing");
    assert_eq!(v.paragraph_text(), "alpha beta");

    // Insert 2 rows x 3 cols at the caret: caret lands in
    // the first cell, the original paragraph survives after
    // the table.
    v.insert_table(2, 3).unwrap();
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 3,
            row: 0,
            col: 0,
            col_span: 1
        })
    );
    assert_eq!(grid(&v), vec![vec!["", "", ""], vec!["", "", ""]]);
    assert!(v.dirty() && v.can_undo());

    // One undo removes the whole table; redo restores it.
    v.undo().unwrap();
    assert_eq!(v.table_state(), None, "undo removes the table");
    assert!(grid(&v).is_empty());
    assert_eq!(v.paragraph_text(), "alpha beta");
    v.redo().unwrap();
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 3,
            row: 0,
            col: 0,
            col_span: 1
        }),
        "redo restores the table and caret cell"
    );
}

#[test]
fn table_insert_replaces_selection() {
    let mut v = view("alpha beta");
    v.set_paragraph_selection_bytes(6, 10);
    assert_eq!(v.selected_text(), "beta");
    v.insert_table(1, 2).unwrap();
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 1,
            cols: 2,
            row: 0,
            col: 0,
            col_span: 1
        })
    );
    // The selected text is gone; "alpha " remains outside.
    v.select_table().unwrap();
    assert!(!v.selected_text().contains("beta"));
    v.undo().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "alpha beta",
        "undo restores selection text"
    );
}

#[test]
fn table_tab_shift_tab_navigation_and_add_row_at_end() {
    let mut v = filled(2, 2, &["a1", "a2", "b1", "b2"]);
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "typed row by row through Tab"
    );
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 2,
            row: 1,
            col: 1,
            col_span: 1
        }),
        "caret in the last filled cell"
    );

    // Shift+Tab walks back cell by cell, wrapping to the
    // previous row's last cell, and stops at the first cell.
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((1, 0)));
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 1)));
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 0)));
    let undoable = v.can_undo();
    v.back_tab().unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "Shift+Tab in the first cell stays"
    );
    assert_eq!(v.can_undo(), undoable, "staying put adds no undo step");
    assert_eq!(grid(&v), vec![vec!["a1", "a2"], vec!["b1", "b2"]]);

    // Tab selects the next cell's content: typing replaces
    // it instead of appending.
    v.tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 1)));
    assert_eq!(v.selected_text(), "a2", "Tab selects cell content");
    v.insert_text("A2").unwrap();
    assert_eq!(grid(&v)[0][1], "A2", "typing replaced the selected cell");

    // Tab in the last cell adds a row and lands in it; one
    // undo removes exactly that row.
    v.tab().unwrap(); // b1
    v.tab().unwrap(); // b2
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((1, 1)));
    v.tab().unwrap();
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 3,
            cols: 2,
            row: 2,
            col: 0,
            col_span: 1
        }),
        "Tab past the last cell adds a row"
    );
    assert_eq!(grid(&v)[2], vec!["", ""]);
    v.undo().unwrap();
    assert_eq!(
        v.table_state().map(|s| s.rows),
        Some(2),
        "undo removes the added row"
    );
    assert_eq!(grid(&v), vec![vec!["a1", "A2"], vec!["b1", "b2"]]);
    v.redo().unwrap();
    assert_eq!(
        v.table_state().map(|s| s.rows),
        Some(3),
        "redo re-adds the row"
    );

    // Navigation preserves undo/redo exactly: undo the
    // added row, Tab around the cells, and redo still
    // re-adds it — navigation neither adds an undo step
    // nor clears the redo stack. Typing in the next cell
    // is its own undo step, not joined to the last cell's.
    v.undo().unwrap();
    assert_eq!(v.table_state().map(|s| s.rows), Some(2));
    assert!(v.can_redo());
    v.back_tab().unwrap();
    v.back_tab().unwrap();
    v.tab().unwrap();
    assert!(v.can_redo(), "cell navigation keeps the redo stack");
    v.redo().unwrap();
    assert_eq!(
        v.table_state().map(|s| s.rows),
        Some(3),
        "redo survives navigation"
    );
    v.undo().unwrap();
    assert_eq!(v.table_state().map(|s| s.rows), Some(2));
}

#[test]
fn table_tab_shift_tab_drops_carried_formatting() {
    // Batch 65 (Dot PR #82 P2): cell
    // navigation runs under a snapshot
    // and restores it, pending carried
    // formatting included — landing the
    // destination by raw assignment
    // resurrected bold Backspace had
    // carried in the cell left, so
    // Tab to the next cell and
    // Shift+Tab back typed bold at the
    // first cell's start again. The
    // destination is a committed user
    // move and lands through the
    // engine's front-end selection
    // move, which drops the carry.
    let mut v = filled(1, 2, &["Alpha", "Beta"]);
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 0)));
    assert_eq!(v.paragraph_selection_bytes(), (0, 0));
    v.toggle_bold().unwrap();
    v.insert_text("B").unwrap();
    v.backspace().unwrap();
    assert!(
        v.session
            .waiting()
            .is_some_and(|props| props.bold == Some(true)),
        "bold waits anchored at the first cell's start"
    );
    let redo = v.can_redo();
    let dirty = v.dirty();
    v.tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 1)));
    assert_eq!(v.selected_text(), "Beta", "Tab selects the next cell");
    assert!(
        v.session.waiting().is_none(),
        "Tab away dropped the carried bold"
    );
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 0)));
    assert_eq!(v.paragraph_selection_bytes(), (0, 0));
    assert!(
        v.session.waiting().is_none(),
        "Shift+Tab back does not resurrect the carried bold"
    );
    assert_eq!(v.can_redo(), redo, "navigation keeps the redo state");
    assert_eq!(v.dirty(), dirty, "navigation keeps the dirty state");
    assert_eq!(grid(&v), vec![vec!["Alpha", "Beta"]]);
    v.insert_text("X").unwrap();
    v.nav("caret.left", true).unwrap();
    assert!(
        !v.format_state().bold,
        "typed at the first cell's start after Tab and Shift+Tab: regular"
    );
    assert_eq!(grid(&v), vec![vec!["XAlpha", "Beta"]]);
}

#[test]
fn table_add_delete_row_column_undo_redo() {
    let mut v = filled(2, 2, &["a1", "a2", "b1", "b2"]);
    // Caret back to a1 (first cell).
    v.back_tab().unwrap();
    v.back_tab().unwrap();
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 0)));

    // Row below / above.
    v.insert_row_below().unwrap();
    assert_eq!(v.table_state().map(|s| s.rows), Some(3));
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["", ""], vec!["b1", "b2"]]
    );
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((1, 0)),
        "caret goes into the inserted row"
    );
    // Back to a1, then insert above it.
    v.back_tab().unwrap();
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 0)));
    v.insert_row_above().unwrap();
    assert_eq!(v.table_state().map(|s| s.rows), Some(4));
    assert_eq!(grid(&v)[0], vec!["", ""], "row above the caret row");
    assert_eq!(grid(&v)[1], vec!["a1", "a2"]);
    // The back_tabs between the inserts were navigation:
    // they added no undo steps, so two undos remove both
    // inserted rows (not the caret moves).
    v.undo().unwrap();
    v.undo().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "both row inserts undone"
    );
    v.redo().unwrap();
    v.redo().unwrap();
    assert_eq!(
        v.table_state().map(|s| s.rows),
        Some(4),
        "redo re-inserts both rows"
    );
    v.undo().unwrap();
    v.undo().unwrap();

    // Column right / left of the caret column.
    v.insert_column_right().unwrap();
    assert_eq!(v.table_state().map(|s| s.cols), Some(3));
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "", "a2"], vec!["b1", "", "b2"]],
        "column right of caret column"
    );
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 1)),
        "caret goes into the inserted column"
    );
    // Back to a1, then insert left of it.
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((0, 0)));
    v.insert_column_left().unwrap();
    assert_eq!(v.table_state().map(|s| s.cols), Some(4));
    assert_eq!(
        grid(&v)[0],
        vec!["", "a1", "", "a2"],
        "column left of caret column"
    );
    v.undo().unwrap();
    v.undo().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "column inserts undone"
    );

    // Delete the caret row, then undo it back.
    v.delete_row().unwrap();
    assert_eq!(grid(&v), vec![vec!["b1", "b2"]], "caret row deleted");
    v.undo().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "undo restores the row"
    );
    v.redo().unwrap();
    assert_eq!(grid(&v), vec![vec!["b1", "b2"]], "redo deletes it again");
    v.undo().unwrap();

    // Delete the caret column, then undo it back.
    v.delete_column().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["a2"], vec!["b2"]],
        "caret column deleted"
    );
    assert_eq!(v.table_state().map(|s| s.cols), Some(1));
    v.undo().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "undo restores the column"
    );

    // Deleting down to nothing removes the table, and undo
    // brings the whole table back.
    v.delete_row().unwrap();
    v.delete_row().unwrap();
    assert_eq!(v.table_state(), None, "last row deleted: table gone");
    assert!(grid(&v).is_empty());
    v.undo().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["b1", "b2"]],
        "undo restores the last row"
    );
}

#[test]
fn table_cell_selection_shades_cells_not_stream() {
    let mut v = filled(
        3,
        3,
        &["a1", "a2", "a3", "b1", "b2", "b3", "c1", "c2", "c3"],
    );
    // Caret to b2 (row 1, col 1).
    for _ in 0..4 {
        v.back_tab().unwrap();
    }
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((1, 1)));

    // Select Column: only the middle column's cells, shaded
    // as three cell rects — the stream between the corners
    // (a3, b1, ...) is not selected or painted.
    let rev = v.revision();
    v.select_column().unwrap();
    assert_eq!(v.revision(), rev, "selection is pure: no revision bump");
    let selected = v.selected_text();
    for cell in ["a2", "b2", "c2"] {
        assert!(
            selected.contains(cell),
            "column selection has {cell}: {selected:?}"
        );
    }
    for cell in ["a1", "a3", "b1", "b3", "c1", "c3"] {
        assert!(
            !selected.contains(cell),
            "column selection excludes {cell}: {selected:?}"
        );
    }
    let rects = v.selection_rects();
    assert_eq!(rects.len(), 3, "one shaded rect per column cell: {rects:?}");
    assert!(
        rects.iter().all(|(_, r)| r.w > 10.0 && r.h > 5.0),
        "cell-sized rects: {rects:?}"
    );
    let xs: Vec<f32> = rects.iter().map(|(_, r)| r.x).collect();
    assert!(
        xs.iter().all(|x| (x - xs[0]).abs() < 1.0),
        "column rects share one x: {xs:?}"
    );

    // Deleting with a column selected deletes that column.
    v.delete_column().unwrap();
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a3"], vec!["b1", "b3"], vec!["c1", "c3"]],
        "selected column deleted"
    );
    v.undo().unwrap();
    assert_eq!(v.table_state().map(|s| (s.rows, s.cols)), Some((3, 3)));

    // Select Row / Cell / Table from b2 again. (Undo left
    // the caret in the table; walk to b2 by state.)
    while v.table_state().map(|s| (s.row, s.col)) != Some((1, 1)) {
        let (row, col) = v.table_state().map(|s| (s.row, s.col)).unwrap();
        if (row, col) < (1, 1) {
            v.tab().unwrap();
        } else {
            v.back_tab().unwrap();
        }
    }
    v.select_row().unwrap();
    let selected = v.selected_text();
    for cell in ["b1", "b2", "b3"] {
        assert!(selected.contains(cell), "row selection has {cell}");
    }
    assert!(
        !selected.contains("a1") && !selected.contains("c3"),
        "row only: {selected:?}"
    );
    assert_eq!(v.selection_rects().len(), 3, "one rect per row cell");

    // Select Row left the focus in b3; step back to b2 and
    // select that cell.
    v.back_tab().unwrap();
    assert_eq!(v.table_state().map(|s| (s.row, s.col)), Some((1, 1)));
    v.select_cell().unwrap();
    assert_eq!(v.selected_text(), "b2", "cell selection is the one cell");
    assert_eq!(v.selection_rects().len(), 1, "one cell rect");

    v.select_table().unwrap();
    let selected = v.selected_text();
    for cell in ["a1", "b2", "c3"] {
        assert!(selected.contains(cell), "table selection has {cell}");
    }
    assert_eq!(v.selection_rects().len(), 9, "one rect per table cell");
}

#[test]
fn table_empty_cell_selection_still_shades() {
    // A selected empty cell is a collapsed stream selection;
    // it must still shade the cell (Word does), or Select
    // Cell on an empty cell looks like nothing happened.
    let mut v = view("alpha");
    v.insert_table(2, 2).unwrap();
    assert!(!v.has_selection());
    v.select_cell().unwrap();
    assert_eq!(v.selected_text(), "");
    let rects = v.selection_rects();
    assert_eq!(rects.len(), 1, "empty cell shades: {rects:?}");
    assert!(
        rects[0].1.w > 10.0 && rects[0].1.h > 5.0,
        "cell-sized: {rects:?}"
    );
}

#[test]
fn table_protected_guard_refuses_and_editable_region_works() {
    // Paragraph 1 inside the editable exception, paragraph 2
    // protected (same fixture shape as batch 10/12).
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable plain</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    // Inserting a table in the protected paragraph refuses
    // with no mutation at all.
    v.nav("caret.paraDown", false).unwrap();
    assert_eq!(v.paragraph_text(), "protected plain");
    // Caret inside the protected text, not at its start:
    // the paragraph start is the editable exception's end
    // boundary, where an insert still counts as editable.
    v.set_paragraph_selection_bytes(5, 5);
    let rev = v.revision();
    assert!(v.insert_table(2, 2).is_err(), "protected insert refused");
    assert_eq!(v.revision(), rev, "refused insert bumps nothing");
    assert!(!v.dirty() && !v.can_undo());
    assert!(grid(&v).is_empty(), "no table leaked into protected text");
    assert_eq!(v.paragraph_text(), "protected plain");

    // Inside the editable exception the same insert works
    // (caret inside the editable text, not at its start
    // boundary, where the insert would land before the
    // exception).
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.paragraph_text(), "editable plain");
    v.set_paragraph_selection_bytes(8, 8);
    v.insert_table(2, 2).unwrap();
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 2,
            row: 0,
            col: 0,
            col_span: 1
        }),
        "table inserted in the editable region"
    );
    v.undo().unwrap();
    assert!(
        grid(&v).is_empty(),
        "undo removes the editable-region table"
    );
}

#[test]
fn table_protected_table_structure_refuses() {
    // A table entirely in protected text (editable
    // exception only around the first paragraph): row /
    // column structure edits refuse, navigation and cell
    // selection still work.
    let cell = |text: &str| format!(r#"<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#);
    let body = format!(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable</w:t></w:r><w:permEnd w:id="1"/></w:p><w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        cell("a1"),
        cell("a2"),
        cell("b1"),
        cell("b2")
    );
    let mut v = fixture_view(
        &body,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "fixture table imported"
    );
    // Move the caret into the first cell.
    v.nav("caret.paraDown", false).unwrap();
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 2,
            row: 0,
            col: 0,
            col_span: 1
        }),
        "caret in protected table cell: {:?}",
        v.paragraph_text()
    );

    let rev = v.revision();
    for (name, result) in [
        ("insert row above", v.insert_row_above()),
        ("insert row below", v.insert_row_below()),
        ("insert column left", v.insert_column_left()),
        ("insert column right", v.insert_column_right()),
        ("delete row", v.delete_row()),
        ("delete column", v.delete_column()),
    ] {
        assert!(result.is_err(), "{name} refused in protected table");
    }
    assert_eq!(
        grid(&v),
        vec![vec!["a1", "a2"], vec!["b1", "b2"]],
        "structure unchanged"
    );
    assert!(!v.dirty() && !v.can_undo(), "refusals record nothing");
    let _ = rev;

    // Navigation and selection are not edits: they work.
    v.tab().unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 1)),
        "Tab navigates"
    );
    assert_eq!(v.selected_text(), "a2");
    v.back_tab().unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "Shift+Tab navigates"
    );
    v.select_column().unwrap();
    assert!(v.selected_text().contains("a1") && v.selected_text().contains("b1"));
    assert_eq!(
        v.selection_rects().len(),
        2,
        "protected column still shades"
    );
}

#[test]
fn table_save_reopen_round_trip() {
    let dir = std::env::temp_dir().join(format!("wc-table-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("table.docx");

    let mut v = filled(2, 3, &["a1", "a2", "a3", "b1", "b2", "b3"]);
    v.insert_row_below().unwrap();
    assert_eq!(v.table_state().map(|s| s.rows), Some(3));
    v.save_to(&target).unwrap();
    assert!(!v.dirty());

    let mut reopened = DocumentView::open_path(&target).unwrap();
    assert_eq!(
        grid(&reopened),
        vec![
            vec!["a1", "a2", "a3"],
            vec!["b1", "b2", "b3"],
            vec!["", "", ""]
        ],
        "table shape and cell text survive save/reopen"
    );
    // Caret into the table and Tab through the reopened
    // cells; undo history does not persist across reopen.
    reopened.nav("caret.docStart", false).unwrap();
    assert_eq!(
        reopened.table_state(),
        Some(TableState {
            rows: 3,
            cols: 3,
            row: 0,
            col: 0,
            col_span: 1
        }),
        "reopened caret in first cell"
    );
    assert!(!reopened.can_undo(), "no undo history after reopen");
    assert_eq!(reopened.paragraph_text(), "a1");
    reopened.tab().unwrap();
    assert_eq!(reopened.selected_text(), "a2", "Tab selects reopened cell");
    // Structure edits work after reopen, with undo.
    reopened.delete_column().unwrap();
    assert_eq!(
        grid(&reopened)[0],
        vec!["a1", "a3"],
        "column deleted after reopen"
    );
    reopened.undo().unwrap();
    assert_eq!(
        grid(&reopened)[0],
        vec!["a1", "a2", "a3"],
        "undo restores it"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn table_merged_cell_reports_grid_column_and_span() {
    // Dot PR #30 P3: row 1 is a merged cell spanning grid
    // columns 1-2 plus a plain cell in grid column 3; row
    // 2 is three plain cells. The plain cell's cell index
    // in its row is 1, but its grid column is 2 (0-based)
    // — table_state must report the grid column, and the
    // merged cell its span, so the panel label never
    // calls the third column "column 2".
    let cell = |text: &str| format!(r#"<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#);
    let wide = r#"<w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc>"#;
    let body = format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{wide}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        cell("c3"),
        cell("a"),
        cell("b"),
        cell("c")
    );
    let mut v = fixture_view(
        &body,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        None,
    );
    assert_eq!(
        grid(&v),
        vec![vec!["wide", "c3"], vec!["a", "b", "c"]],
        "merged fixture imported (fewer cell objects in row 1)"
    );
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 3,
            row: 0,
            col: 0,
            col_span: 2
        }),
        "caret in the merged cell: grid columns 1-2"
    );

    v.tab().unwrap();
    assert_eq!(v.selected_text(), "c3", "Tab lands in the next cell");
    assert_eq!(
        v.table_state(),
        Some(TableState {
            rows: 2,
            cols: 3,
            row: 0,
            col: 2,
            col_span: 1
        }),
        "cell after a gridSpan=2 cell is grid column 3, not cell index 2"
    );

    v.tab().unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col, s.col_span)),
        Some((1, 0, 1)),
        "Tab wraps to row 2 first cell"
    );
    v.back_tab().unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col, s.col_span)),
        Some((0, 2, 1)),
        "Shift+Tab returns to grid column 3"
    );
    v.back_tab().unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col, s.col_span)),
        Some((0, 0, 2)),
        "Shift+Tab returns to the merged cell"
    );
    assert!(!v.dirty() && !v.can_undo(), "navigation recorded nothing");
}

#[test]
fn refused_table_navigation_keeps_autocap_pronoun_continuation() {
    // Batch 75 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected Tab / Shift+Tab
    // into the guard and rolling back cleared it, so
    // a refusal that changed nothing ate the reversal
    // and the Backspace after it left `I` standing in
    // the cell. The guard's refusal is now asked for
    // at the standing selection before anything runs,
    // so no command runs, no snapshot restores, and
    // the reversal survives both.
    let mut v = view("Tail");
    v.insert_table(2, 2).unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "caret in the first cell"
    );
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(grid(&v)[0][0], "I ", "AutoCorrect capitalised the pronoun");
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.tab().unwrap_err();
    assert!(
        err.contains("text.tab") && err.contains("protected"),
        "{err}"
    );
    let err = v.back_tab().unwrap_err();
    assert!(
        err.contains("text.backTab") && err.contains("protected"),
        "{err}"
    );
    assert_eq!(grid(&v)[0][0], "I ", "refusals edit nothing");
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "refusals leave the caret in its cell"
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
        grid(&v)[0][0],
        "i",
        "the lowercase-i reversal survives the refused navigation"
    );
}

#[test]
fn refused_table_structure_acts_keep_autocap_pronoun_continuation() {
    // Batch 84 (the batch-68 class, beside batch 75's
    // Tab / Shift+Tab): the AutoCorrect continuation
    // behind an auto-capitalised `I ` — Backspace
    // restores the lowercase `i` the user typed — is
    // engine-private state no snapshot covers. The
    // Table panel's structure acts (insert a nested
    // table, Row Above/Below, Column Left/Right,
    // Delete Row/Column) ran straight into the
    // protected guard, so a refusal that changed
    // nothing ate the reversal and the Backspace
    // after it left `I` standing in the cell. The
    // guard's refusal is now asked for at the
    // standing selection before any of them runs,
    // and the reversal survives all seven.
    let mut v = view("Tail");
    v.insert_table(2, 2).unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "caret in the first cell"
    );
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(grid(&v)[0][0], "I ", "AutoCorrect capitalised the pronoun");
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.insert_table(2, 2).unwrap_err();
    assert!(
        err.contains("insert.table") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_row_above().unwrap_err();
    assert!(
        err.contains("table.insertRowAbove") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_row_below().unwrap_err();
    assert!(
        err.contains("table.insertRowBelow") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_column_left().unwrap_err();
    assert!(
        err.contains("table.insertColumnLeft") && err.contains("protected"),
        "{err}"
    );
    let err = v.insert_column_right().unwrap_err();
    assert!(
        err.contains("table.insertColumnRight") && err.contains("protected"),
        "{err}"
    );
    let err = v.delete_row().unwrap_err();
    assert!(
        err.contains("table.deleteRow") && err.contains("protected"),
        "{err}"
    );
    let err = v.delete_column().unwrap_err();
    assert!(
        err.contains("table.deleteColumn") && err.contains("protected"),
        "{err}"
    );
    assert_eq!(
        grid(&v),
        vec![
            vec!["I ".to_string(), String::new()],
            vec![String::new(), String::new()]
        ],
        "refusals edit nothing, whole grid exact"
    );
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "refusals leave the caret in its cell"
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
        grid(&v)[0][0],
        "i",
        "the lowercase-i reversal survives the refused structure acts"
    );
}

#[test]
fn refused_table_structure_acts_keep_seeded_redo() {
    // Batch 84 (the batch-82 class): the autocap
    // case above snapshots `can_redo` after fresh
    // typing, so it stands false throughout — a
    // refusal that cleared a populated redo stack
    // would pass it. Here the redo stack is seeded
    // first (a cell edit made and undone, `can_redo`
    // true), the seven refused structure acts run
    // against it in a read-only document, and the
    // consumer is Redo itself: it must still apply
    // exactly the undone edit, whole grid compared
    // against the grid captured right after the
    // original edit (batch 83's full-body lesson),
    // not a substring. Separate from the AutoCorrect
    // case, whose Undo would discard the
    // continuation it pins.
    let mut v = view("Tail");
    v.insert_table(2, 2).unwrap();
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "caret in the first cell"
    );
    let unseeded_grid = grid(&v);
    v.insert_text("Seed ").unwrap();
    assert_eq!(grid(&v)[0][0], "Seed ", "the seeded edit lands");
    let seeded_grid = grid(&v);
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo seeded");
    assert_eq!(
        grid(&v),
        unseeded_grid,
        "undo took the seeded edit back, exactly"
    );
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "caret back in the first cell"
    );
    assert!(v.can_redo(), "standing in the cell keeps the seeded redo");
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.insert_table(2, 2).unwrap_err();
    assert!(
        err.contains("insert.table") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused insert keeps the seeded redo");
    let err = v.insert_row_above().unwrap_err();
    assert!(
        err.contains("table.insertRowAbove") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused row above keeps the seeded redo");
    let err = v.insert_row_below().unwrap_err();
    assert!(
        err.contains("table.insertRowBelow") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused row below keeps the seeded redo");
    let err = v.insert_column_left().unwrap_err();
    assert!(
        err.contains("table.insertColumnLeft") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused column left keeps the seeded redo");
    let err = v.insert_column_right().unwrap_err();
    assert!(
        err.contains("table.insertColumnRight") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused column right keeps the seeded redo");
    let err = v.delete_row().unwrap_err();
    assert!(
        err.contains("table.deleteRow") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused delete row keeps the seeded redo");
    let err = v.delete_column().unwrap_err();
    assert!(
        err.contains("table.deleteColumn") && err.contains("protected"),
        "{err}"
    );
    assert!(v.can_redo(), "refused delete column keeps the seeded redo");
    assert_eq!(grid(&v), unseeded_grid, "refusals edit nothing");
    assert_eq!(
        v.table_state().map(|s| (s.row, s.col)),
        Some((0, 0)),
        "refusals leave the caret in its cell"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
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
    // The consumer: Redo still applies exactly the
    // undone edit, in the cell that stood through
    // the refusals.
    v.redo().unwrap();
    assert_eq!(
        grid(&v),
        seeded_grid,
        "redo reapplies the seeded edit exactly, whole grid, nothing twice"
    );
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
}

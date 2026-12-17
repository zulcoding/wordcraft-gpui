//! Window shell (issue #9) + editing surface (#10): honest toolbar
//! (Open / zoom only — every control works), status bar, virtual
//! viewport painting visible pages ±1, discrete zoom 50–200% + fit
//! width, click/drag hit-testing, keyboard navigation, blinking
//! caret + selection overlay, ordinary typing loop, and plain
//! clipboard. IME composition is deferred to #11: it is disabled
//! at the platform input boundary (see `IME_COMPOSITION_SUPPORTED`),
//! so no marked text can mutate the document.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyView, App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler,
    FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathPromptOptions, Pixels, Point, Render, Role, ScrollEvent, Toggled, UTF16Selection, Window,
    WindowBounds, WindowOptions, div, fill, point, prelude::*, px, rgb, rgba, size,
};
use gpui_platform::application;
use wc_bridge::doc_view::{
    Alignment, AuthoritiesState, BibliographyState, CaptionFormat, CaptionOptions, CitationStyle,
    CommentEntry, CrossRefKind, CrossRefShow, DocFormat, DocumentView, EQUATION_BUILTINS,
    EquationFormat, EquationState, FONT_SIZES, FieldKind, FieldsState, FiguresOptions,
    FiguresState, FindStatus, FontColor, FontFamilies, FontState, HeaderFooterKind,
    IndexEntryOptions, IndexOptions, IndexState, IndexType, LinkDestination, LinkState,
    LinkTargets, ListKind, ListTabLeader, MailMergeKind, MailMergeRecipients, MailMergeRule,
    MailMergeState, MarginPreset, NoteKind, PRINT_PAPERS, PROOFING_LANGUAGES, PageSetupState,
    PagesPerSheet, ParaStyle, PictureState, PrintParity, PrintRange, PrintSettings, PrintState,
    ProofingIssue, ProofingIssueKind, ProofingState, SavedSelection, SourceKind, SourceOptions,
    TableState, TrackedChange, TrackedResolve, UNSUPPORTED_SCAN_BUDGET, autosave_due,
};

/// Insert-table picker size (batch 13): 6 rows × 8 columns
/// of hover/click cells, like Word's grid. Larger tables
/// are reachable by inserting rows/columns afterwards;
/// the bridge itself accepts up to the engine limits.
const TABLE_PICKER_ROWS: usize = 6;
const TABLE_PICKER_COLS: usize = 8;

/// Table panel state label: the caret table's size and
/// cell (1-based, as a person counts), or honestly that
/// the caret is not in a table and the row/column
/// controls are disabled. `col` is the caret cell's
/// starting grid column (Dot PR #30 P3): a merged cell
/// is labelled with its whole grid-column range, and
/// the cell after it by its grid column, never by cell
/// index.
fn table_state_label(state: Option<TableState>) -> String {
    match state {
        Some(t) if t.col_span > 1 => format!(
            "Table {} rows × {} columns — cell row {}, columns {}–{}",
            t.rows,
            t.cols,
            t.row + 1,
            t.col + 1,
            t.col + t.col_span
        ),
        Some(t) => format!(
            "Table {} rows × {} columns — cell row {}, column {}",
            t.rows,
            t.cols,
            t.row + 1,
            t.col + 1
        ),
        None => "Caret is not in a table — row/column controls disabled".into(),
    }
}

/// Picker label for the hovered size, or the instruction
/// when nothing is hovered yet.
fn table_picker_label(hover: Option<(usize, usize)>) -> String {
    match hover {
        Some((rows, cols)) => format!("Insert table: {rows} rows × {cols} columns"),
        None => "Insert table: hover, then click".into(),
    }
}

use crate::painter::{PaintTarget, Painter, SlotRaster};

pub const ZOOM_STEPS: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// Chrome palette (batch 15 a11y): every text/background pair
/// the shell paints is named here and contrast-tested below
/// (WCAG AA, >= 4.5:1 for text). The audit found two failing
/// pairs — disabled text 0x777777 on 0x2d2d2d (3.1:1) and the
/// find placeholder 0x999999 on 0x3c3c3c (3.9:1) — both
/// lightened; disabled still reads dimmer than enabled and
/// also says "(unavailable)" to assistive technology.
mod palette {
    pub const APP_BG: u32 = 0x1e1e1e;
    pub const TOOLBAR_BG: u32 = 0x252526;
    pub const PANEL_BG: u32 = 0x2a2d2e;
    pub const CONTROL_BG: u32 = 0x2d2d2d;
    pub const CONTROL_HOVER_BG: u32 = 0x3d3d3d;
    pub const CONTROL_ACTIVE_BG: u32 = 0x0e639c;
    pub const TEXT: u32 = 0xeeeeee;
    pub const TEXT_DIM: u32 = 0xcccccc;
    pub const TEXT_DISABLED: u32 = 0xa8a8a8;
    pub const TEXT_HEADING: u32 = 0xb5b5b5;
    pub const BANNER_BG: u32 = 0x3a2d00;
    pub const BANNER_TEXT: u32 = 0xffcc66;
    pub const ALERT_BG: u32 = 0x402020;
    pub const ALERT_TEXT: u32 = 0xffbbbb;
    pub const FIELD_BG: u32 = 0x3c3c3c;
    pub const FIELD_TEXT: u32 = 0xffffff;
    pub const PLACEHOLDER: u32 = 0xbdbdbd;
    pub const ALPHA_BADGE: u32 = 0xffaa00;
    /// Keyboard focus ring: bright on every chrome background
    /// (7.6:1 on the toolbar), 2px, layout space reserved by a
    /// transparent border so focus never shifts the toolbar.
    pub const FOCUS_RING: u32 = 0x4fc3f7;
}

/// WCAG relative-luminance contrast ratio for two 0xRRGGBB
/// colors. Used by the palette test; kept in the shell so a
/// future color tweak cannot silently drop below AA.
#[cfg(test)]
fn contrast_ratio(a: u32, b: u32) -> f32 {
    fn luminance(c: u32) -> f32 {
        let channel = |v: u32| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel((c >> 16) & 0xff)
            + 0.7152 * channel((c >> 8) & 0xff)
            + 0.0722 * channel(c & 0xff)
    }
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Accessible name, tooltip, and keyboard shortcut for a
/// toolbar/find/table control, keyed by its visible label
/// (batch 15). Glyph-only labels (B, I, U, A−, −, +, Aa) get
/// real names here — a screen reader must never announce
/// "B button" for Bold — and every control explains itself
/// on hover with its shortcut where one exists. Unknown
/// labels fall back to themselves, never to empty.
fn control_spec(label: &str) -> (String, String, Option<&'static str>) {
    let (name, tip, shortcut): (&str, &str, Option<&'static str>) = match label {
        "Open" => ("Open document", "Open a .docx or .md document", None),
        "Save" => (
            "Save",
            "Save (.docx primary; Markdown asks first)",
            Some("Ctrl+S"),
        ),
        "Save As" => (
            "Save As",
            "Save As .docx, .md, or PDF export",
            Some("Ctrl+Shift+S"),
        ),
        "Export PDF" => (
            "Export PDF",
            "Export a fixed-layout PDF copy (does not save)",
            None,
        ),
        "B" => ("Bold", "Bold", Some("Ctrl+B")),
        "I" => ("Italic", "Italic", Some("Ctrl+I")),
        "U" => ("Underline", "Underline", Some("Ctrl+U")),
        "A−" => (
            "Decrease font size",
            "Decrease font size",
            Some("Ctrl+Shift+,"),
        ),
        "A+" => (
            "Increase font size",
            "Increase font size",
            Some("Ctrl+Shift+."),
        ),
        "Left" => ("Align left", "Align left", Some("Ctrl+L")),
        "Center" => ("Align center", "Align center", Some("Ctrl+E")),
        "Right" => ("Align right", "Align right", Some("Ctrl+R")),
        "Justify" => ("Justify", "Justify", Some("Ctrl+J")),
        "Normal" => (
            "Normal style",
            "Normal paragraph style",
            Some("Ctrl+Shift+N"),
        ),
        "H1" => ("Heading 1", "Heading 1 style", Some("Ctrl+Alt+1")),
        "H2" => ("Heading 2", "Heading 2 style", Some("Ctrl+Alt+2")),
        "H3" => ("Heading 3", "Heading 3 style", Some("Ctrl+Alt+3")),
        "Bullets" => ("Bulleted list", "Bulleted list", Some("Ctrl+Shift+L")),
        "Numbered" => ("Numbered list", "Numbered list", None),
        "Indent" => (
            "Increase indent",
            "Increase indent / list level",
            Some("Ctrl+M"),
        ),
        "Outdent" => (
            "Decrease indent",
            "Decrease indent / list level",
            Some("Ctrl+Shift+M"),
        ),
        "Table" => ("Table panel", "Insert table, edit rows and columns", None),
        "Spellcheck" => (
            "Check spelling as you type",
            "Check spelling as you type (squiggles)",
            None,
        ),
        "Language" => (
            "Proofing language",
            "Proofing language for the selection",
            None,
        ),
        "Suggestions" => (
            "Spelling suggestions",
            "Suggestions, Ignore All, Add to Dictionary for the word at the caret (F7 next issue)",
            Some("Shift+F10"),
        ),
        "Image" => (
            "Insert picture",
            "Insert picture from a file (PNG, JPEG, GIF, WebP, BMP, TIFF)",
            None,
        ),
        "Picture" => (
            "Picture panel",
            "Resize the selected picture and edit its alt text",
            None,
        ),
        "Header" => (
            "Edit header",
            "Edit the header this page shows (created if none)",
            None,
        ),
        "Footer" => (
            "Edit footer",
            "Edit the footer this page shows (created if none)",
            None,
        ),
        "Page setup" => (
            "Page setup panel",
            "Margins, orientation, and columns for the caret section",
            None,
        ),
        "Footnote" => (
            "Insert footnote",
            "Insert footnote at the caret and type it at the page bottom",
            Some("Ctrl+Alt+F"),
        ),
        "Endnote" => (
            "Insert endnote",
            "Insert endnote at the caret and type it at the document end",
            Some("Ctrl+Alt+D"),
        ),
        "Back to body" => (
            "Back to body",
            "Back to the body text after this note's mark (Esc)",
            Some("Esc"),
        ),
        "Comments" => (
            "Comments panel",
            "Comments on the selection: add, reply, resolve, delete",
            Some("Ctrl+Alt+M"),
        ),
        "Track changes" => (
            "Track Changes",
            "Record insertions, deletions, and formatting as tracked changes",
            Some("Ctrl+Shift+E"),
        ),
        "Changes" => (
            "Tracked changes panel",
            "Tracked changes in the body: previous/next, accept, reject",
            None,
        ),
        "Link" => (
            "Link panel",
            "Insert or edit a hyperlink: address, or a place in this document",
            Some("Ctrl+K"),
        ),
        "Bookmark" => (
            "Bookmark panel",
            "Bookmark the selection, jump to a bookmark, delete one",
            Some("Ctrl+Shift+F5"),
        ),
        "TOC" => (
            "Table of contents panel",
            "Insert, update, or remove the table of contents",
            None,
        ),
        "Caption" => (
            "Caption panel",
            "Insert a numbered caption below or above the caret paragraph, table, or object",
            None,
        ),
        "Cross-ref" => (
            "Cross-reference panel",
            "Insert a cross-reference to a heading, bookmark, or caption",
            None,
        ),
        "Figures" => (
            "Table of figures panel",
            "Insert or update a table of figures for a caption label",
            None,
        ),
        "Index" => (
            "Index panel",
            "Mark index entries and insert or update the index",
            Some("Alt+Shift+X"),
        ),
        "Sources" => (
            "Sources panel",
            "Manage bibliography sources, insert citations, insert or update the bibliography",
            None,
        ),
        "Authorities" => (
            "Table of authorities panel",
            "Mark citations and insert or update the table of authorities",
            Some("Alt+Shift+I"),
        ),
        "Equation" => (
            "Equations panel",
            "Insert an equation (linear or LaTeX), replace, display, number, or convert the one at the caret",
            Some("Alt+="),
        ),
        "Merge" => (
            "Mail merge panel",
            "Start mail merge, select recipients, insert merge fields, preview records, finish to a file",
            None,
        ),
        "Fields" => (
            "Fields panel",
            "Insert a field, update fields, show field codes, lock or unlink the selected field",
            Some("Ctrl+F9"),
        ),
        "Print" => (
            "Print panel",
            "Print to PDF: pages, copies, collation, pages per sheet, paper, Print Markup (no printer wired yet)",
            Some("Ctrl+P"),
        ),
        "Close H/F" => (
            "Close header and footer",
            "Close header and footer, back to the body (Esc)",
            Some("Esc"),
        ),
        "Undo" => ("Undo", "Undo", Some("Ctrl+Z")),
        "Redo" => ("Redo", "Redo", Some("Ctrl+Y")),
        "Find" => ("Find and replace", "Find and replace", Some("Ctrl+F")),
        "−" => ("Zoom out", "Zoom out", Some("Ctrl+-")),
        "+" => ("Zoom in", "Zoom in", Some("Ctrl+=")),
        "Fit width" => ("Fit page width", "Fit page width", Some("Ctrl+0")),
        "Prev" => ("Previous match", "Previous match", Some("Shift+Enter")),
        "Next" => ("Next match", "Next match", Some("Enter")),
        "Aa" => ("Match case", "Match case", None),
        "Replace" => ("Replace", "Replace current match", None),
        "All" => ("Replace all", "Replace all matches (one undo step)", None),
        "Replace…" => ("Show replace", "Show replace fields", Some("Ctrl+H")),
        "Close" => ("Close find bar", "Close find bar", Some("Esc")),
        "Row Above" => ("Insert row above", "Insert row above the caret row", None),
        "Row Below" => ("Insert row below", "Insert row below the caret row", None),
        "Column Left" => (
            "Insert column left",
            "Insert column left of the caret column",
            None,
        ),
        "Column Right" => (
            "Insert column right",
            "Insert column right of the caret column",
            None,
        ),
        "Delete Row" => ("Delete row", "Delete the caret row", None),
        "Delete Column" => ("Delete column", "Delete the caret column", None),
        "Select Cell" => ("Select cell", "Select the caret cell", None),
        "Select Row" => ("Select row", "Select the caret row", None),
        "Select Column" => ("Select column", "Select the caret column", None),
        "Select Table" => ("Select table", "Select the whole table", None),
        "Recover" => (
            "Recover autosave copy",
            "Replace the document with the recovery copy",
            None,
        ),
        "Discard recovery" => ("Discard recovery copy", "Discard the recovery copy", None),
        "Cancel lossy write" => ("Cancel lossy write", "Cancel — nothing is written", None),
        other => return (other.to_string(), other.to_string(), None),
    };
    let tooltip = match shortcut {
        Some(shortcut) => format!("{tip} ({shortcut})"),
        None => tip.to_string(),
    };
    (name.to_string(), tooltip, shortcut)
}

/// Hover tooltip view (batch 15): one line, high contrast,
/// same text assistive technology gets as the description.
struct Tooltip(String);

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette::FOCUS_RING))
            .bg(rgb(palette::APP_BG))
            .text_color(rgb(palette::TEXT))
            .child(self.0.clone())
    }
}

fn tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tooltip(text.clone())).into()
}

const PAGE_GAP: f32 = 24.0;

/// Toolbar color palette (batch 12): Auto plus the standard
/// colors, named so the palette chips and the active state
/// never rely on the swatch alone.
const FONT_COLORS: [(&str, FontColor); 16] = [
    ("Auto", FontColor::Auto),
    ("Black", FontColor::Rgb(0x000000)),
    ("Dark gray", FontColor::Rgb(0x595959)),
    ("Gray", FontColor::Rgb(0x808080)),
    ("Light gray", FontColor::Rgb(0xD9D9D9)),
    ("White", FontColor::Rgb(0xFFFFFF)),
    ("Dark red", FontColor::Rgb(0xC00000)),
    ("Red", FontColor::Rgb(0xFF0000)),
    ("Orange", FontColor::Rgb(0xED7D31)),
    ("Gold", FontColor::Rgb(0xFFC000)),
    ("Green", FontColor::Rgb(0x70AD47)),
    ("Dark green", FontColor::Rgb(0x548235)),
    ("Blue", FontColor::Rgb(0x0070C0)),
    ("Dark blue", FontColor::Rgb(0x002060)),
    ("Purple", FontColor::Rgb(0x7030A0)),
    ("Pink", FontColor::Rgb(0xFF66CC)),
];

/// Which font dropdown/palette is open under the toolbar
/// (batch 12). One at a time, like the find bar row. The
/// Latin and East Asian families are separate menus
/// because they target separate script slots: picking in
/// one never silently rewrites the other (Dot PR #29 P2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FontMenu {
    Family,
    EastAsianFamily,
    Size,
    Color,
}

/// Size as the toolbar shows it: `12`, `10.5` — no trailing
/// `.0`, half points kept.
fn font_size_label(size: f32) -> String {
    if size.fract() == 0.0 {
        format!("{}", size as i64)
    } else {
        format!("{size}")
    }
}

/// Latin family button label: the uniform Latin (and
/// complex-script) family, or "Mixed" — never the first
/// run's family for a mixed selection, and never the East
/// Asian family dressed up as the Latin one.
fn font_family_label(state: &FontState) -> String {
    match &state.family {
        Some(family) => format!("Latin: {family}"),
        None => "Latin: Mixed".into(),
    }
}

/// East Asian family button label. A named/theme-resolved
/// face shows plainly; the engine's fallback report (an
/// unresolved East Asian theme slot drawn in the Latin
/// family) is marked `(fallback)` so it is not claimed as
/// a named East Asian choice; the engine's null is mixed
/// *or* unset, and the label says exactly that.
fn east_asian_family_label(state: &FontState) -> String {
    match (&state.east_asian_family, state.east_asian_named) {
        (Some(family), true) => format!("EA: {family}"),
        (Some(family), false) => format!("EA: {family} (fallback)"),
        (None, _) => "EA: Mixed/unset".into(),
    }
}

/// Size button label, mixed-honest like the family label.
fn font_size_button_label(state: &FontState) -> String {
    state
        .size
        .map(font_size_label)
        .unwrap_or_else(|| "Mixed".into())
}

/// Proofing-language button label (batch 17): the
/// selection's uniform language tag, `no proof` when the
/// selection is uniformly do-not-check (that wins over
/// the tag — nothing is proofed, whatever it says), or
/// "Mixed/unset" for the engine's null, which does not
/// distinguish a mixed selection from one carrying no
/// language (proofed as the document default). Never the
/// first run's language for a mixed selection.
fn proofing_language_label(state: &ProofingState) -> String {
    if state.no_proof {
        return "Lang: no proof".into();
    }
    match &state.language {
        Some(lang) => format!("Lang: {lang}"),
        None => "Lang: Mixed/unset".into(),
    }
}

/// Suggestions panel heading (batch 18): the flagged
/// text and kind, or honestly that the caret is not on
/// an issue. Grammar shows the engine message;
/// spelling names its language.
fn suggestions_heading(issue: Option<&ProofingIssue>) -> String {
    match issue {
        None => {
            "No spelling or grammar issue at the caret — click a squiggled word, or press F7".into()
        }
        Some(issue) if issue.kind == ProofingIssueKind::Grammar => {
            format!("Grammar: {:?} — {}", issue.text, issue.message)
        }
        Some(issue) => format!("Spelling: {:?} ({})", issue.text, issue.language),
    }
}

/// Points as the shell reports them: whole points plain
/// (`135`), fractions kept to two decimals with trailing
/// zeros trimmed (`180.5`, `63.25`) — never rounded to a
/// whole point the document does not hold (Dot PR #36
/// P3: a 180.5 pt picture width reported "181 pt").
fn pt_label(value: f32) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    // A tiny negative rounds to "-0", which is not a
    // margin the document holds.
    if text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}

/// Picture panel heading (batch 19): the targeted
/// picture's displayed size and alt text, or honestly
/// that no single picture is targeted and the controls
/// are disabled. A stale panel (document, revision, or
/// selection moved since it opened) says so instead of
/// describing a picture its buttons would refuse.
fn picture_heading(state: Option<&PictureState>, stale: bool) -> String {
    match state {
        None => {
            "No single picture selected — click after a picture, or select it, then reopen".into()
        }
        Some(state) if stale => format!(
            "Picture {} × {} pt — changed since the panel opened; close and reopen",
            pt_label(state.width_pt),
            pt_label(state.height_pt)
        ),
        Some(state) => format!(
            "Picture {} × {} pt · alt: {:?}",
            pt_label(state.width_pt),
            pt_label(state.height_pt),
            state.alt
        ),
    }
}

/// Page setup panel heading (batch 20): the caret
/// section's page, orientation, margins, and columns as
/// snapshot at open / last apply. A stale panel says so
/// instead of describing a section its buttons would
/// refuse; a selection spanning sections says the apply
/// reaches all of them, because the values shown are
/// the caret section's. Exact (negative) margins show
/// signed, as the document holds them.
fn page_setup_heading(state: &PageSetupState, stale: bool) -> String {
    let columns = if state.columns_unequal && state.columns == 2 {
        match state.columns_narrow_left {
            Some(true) => "2 columns (Left)".to_string(),
            Some(false) => "2 columns (Right)".to_string(),
            None => format!("{} unequal columns", state.columns),
        }
    } else if state.columns_unequal {
        format!("{} unequal columns", state.columns)
    } else if state.columns == 1 {
        "1 column".to_string()
    } else {
        format!("{} columns", state.columns)
    };
    let section = match state.section_index {
        Some(index) => format!("section {} of {}", index + 1, state.section_count),
        None => format!("header/footer section of {}", state.section_count),
    };
    let scope = if state.selected_sections > 1 {
        format!(
            " · selection spans {} sections — applies to all",
            state.selected_sections
        )
    } else {
        String::new()
    };
    let stale_note = if stale {
        " — changed since the panel opened; close and reopen"
    } else {
        ""
    };
    format!(
        "Page setup — {} {} × {} pt · margins T{} B{} L{} R{} · {} · {}{}{}",
        if state.landscape {
            "landscape"
        } else {
            "portrait"
        },
        pt_label(state.page_w_pt),
        pt_label(state.page_h_pt),
        pt_label(state.margin_top_pt),
        pt_label(state.margin_bottom_pt),
        pt_label(state.margin_left_pt),
        pt_label(state.margin_right_pt),
        columns,
        section,
        scope,
        stale_note,
    )
}

/// Comments panel heading (batch 21): thread and
/// reply counts as snapshot at open / last apply, or
/// honestly that there are none yet and the field adds
/// the first. A stale panel says so instead of listing
/// threads its buttons would refuse.
fn comments_heading(entries: &[CommentEntry], stale: bool) -> String {
    let threads = entries.iter().filter(|e| e.parent.is_none()).count();
    let replies = entries.len() - threads;
    // Effective thread status, not the root row's own
    // flag alone: a legacy mixed thread counts once,
    // resolved, however its reply rows disagree.
    let resolved = entries
        .iter()
        .filter(|e| e.parent.is_none() && e.thread_resolved)
        .count();
    let stale_note = if stale {
        " — changed since the panel opened; close and reopen"
    } else {
        ""
    };
    if entries.is_empty() {
        format!("Comments — none yet; type below to comment on the selection{stale_note}")
    } else {
        format!(
            "Comments — {threads} thread{}, {replies} repl{}, {resolved} resolved{stale_note}",
            if threads == 1 { "" } else { "s" },
            if replies == 1 { "y" } else { "ies" },
        )
    }
}

/// One comment row's label (batch 21): author, state,
/// and text — a reply is marked as one, a resolved
/// thread says so, and a comment whose anchor nothing
/// shows says that instead of pretending Previous/Next
/// can land on it. Long text is truncated for the row;
/// the full text is what Edit loads into the field.
fn comment_entry_label(entry: &CommentEntry) -> String {
    let author = if entry.author.trim().is_empty() {
        "Unknown author"
    } else {
        entry.author.trim()
    };
    let mut label = String::new();
    if entry.parent.is_some() {
        label.push_str("↳ Reply · ");
    }
    label.push_str(author);
    // Effective status: a legacy mixed thread's
    // unresolved nested reply still reads resolved,
    // matching the guard that refuses its reply/edit.
    if entry.thread_resolved {
        label.push_str(" · resolved");
    }
    if !entry.anchored && entry.parent.is_none() {
        label.push_str(" · anchor not shown");
    }
    label.push_str(": ");
    let text: String = entry.text.chars().take(120).collect();
    label.push_str(&text.replace('\n', " "));
    if entry.text.chars().count() > 120 {
        label.push('…');
    }
    label
}

/// Resolve/Reopen button label for a comment row,
/// judged on the effective thread status: a legacy
/// mixed thread's unresolved nested reply offers
/// Reopen, and one click reopens the whole thread
/// (the bridge toggle judges the same status).
fn comment_toggle_label(entry: &CommentEntry) -> &'static str {
    if entry.thread_resolved {
        "Reopen"
    } else {
        "Resolve"
    }
}

/// Changes panel heading (batch 22): how many tracked
/// changes the body list holds and whether tracking is
/// on, or honestly that there are none in the body —
/// Accept All can still resolve changes in headers or
/// notes the list does not show, so the heading never
/// claims the document has none. A stale panel says so
/// instead of listing changes its buttons would refuse.
fn changes_heading(entries: &[TrackedChange], tracking: bool, stale: bool) -> String {
    let stale_note = if stale {
        " — changed since the panel opened; close and reopen"
    } else {
        ""
    };
    let tracking_note = if tracking {
        "tracking on"
    } else {
        "tracking off"
    };
    if entries.is_empty() {
        format!("Tracked changes — none in the body · {tracking_note}{stale_note}")
    } else {
        format!(
            "Tracked changes — {} in the body · {tracking_note}{stale_note}",
            entries.len()
        )
    }
}

/// One tracked-change row's label (batch 22): kind,
/// author, and the changed text — or the engine's
/// description for a formatting/move change, whose
/// text alone would not say what changed. Long text is
/// truncated for the row.
fn change_entry_label(entry: &TrackedChange) -> String {
    let author = if entry.author.trim().is_empty() {
        "Unknown author"
    } else {
        entry.author.trim()
    };
    let mut label = format!("{} · {author}", entry.kind.label());
    if let Some(description) = &entry.description
        && !description.is_empty()
        && description != entry.kind.label()
    {
        label.push_str(": ");
        label.push_str(description);
    }
    let text: String = entry.text.chars().take(80).collect();
    let text = text.replace('\n', " ");
    if !text.trim().is_empty() {
        label.push_str(": ");
        label.push_str(&text);
        if entry.text.chars().count() > 80 {
            label.push('…');
        }
    }
    label
}

/// Which links-panel mode is open (batch 23, caption
/// and cross-reference batch 24, table of figures and
/// index batch 25, sources and bibliography batch 26,
/// table of authorities batch 27, equations batch
/// 28, mail merge batch 29, print batch 30, fields
/// batch 31): the hyperlink dialog,
/// the bookmark dialog, the table of contents
/// controls, the caption dialog, the cross-reference
/// dialog, the table of figures controls, the index
/// dialog, the source manager, the authorities
/// dialog, the equations dialog, the mail merge
/// dialog, the print dialog, or the fields dialog —
/// one panel, thirteen
/// toolbar buttons, like
/// Word's Insert Link / Bookmark / Caption /
/// Cross-reference / Equation dialogs, References
/// controls, and Mailings controls sharing a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinksMode {
    Link,
    Bookmark,
    Toc,
    Caption,
    Xref,
    Figures,
    Index,
    Sources,
    Authorities,
    Equations,
    MailMerge,
    Print,
    Fields,
}

/// Links panel heading (batch 23): what the snapshot
/// holds for the open mode — the selection's link (or
/// honestly none / mixed), the body bookmark count, or
/// whether a table of contents stands and how many
/// headings it would collect. A stale panel says so
/// instead of describing state its buttons would
/// refuse.
fn links_heading(panel: &LinksPanel, stale: bool) -> String {
    let stale_note = if stale {
        " — changed since the panel opened; close and reopen"
    } else {
        ""
    };
    match panel.mode {
        LinksMode::Link => match &panel.link_state {
            LinkState::One(address) => {
                format!("Link — selection links to {address}{stale_note}")
            }
            LinkState::Mixed => {
                format!("Link — mixed links in the selection{stale_note}")
            }
            LinkState::None => format!(
                "Link — no link at the selection; type an address or pick a place below{stale_note}"
            ),
        },
        LinksMode::Bookmark => {
            let count = panel.targets.bookmarks.len();
            if count == 0 {
                format!("Bookmarks — none in the body yet; name the selection below{stale_note}")
            } else {
                format!("Bookmarks — {count} in the body{stale_note}")
            }
        }
        LinksMode::Toc => {
            let headings = panel.targets.headings.len();
            if panel.has_toc {
                format!(
                    "Table of contents — present; update it, or replace it at levels 1–{} ({headings} headings){stale_note}",
                    panel.levels
                )
            } else {
                format!(
                    "Table of contents — none yet; insert at the caret, levels 1–{} ({headings} headings){stale_note}",
                    panel.levels
                )
            }
        }
        LinksMode::Caption => {
            let labels = if panel.caption_labels.is_empty() {
                "no captions in the body yet".to_string()
            } else {
                format!("labels in use: {}", panel.caption_labels.join(", "))
            };
            format!(
                "Caption — {} the caret paragraph, table, or object; {labels}{stale_note}",
                if panel.caption_above {
                    "above"
                } else {
                    "below"
                }
            )
        }
        LinksMode::Xref => {
            let count = panel.xref_targets.len();
            format!(
                "Cross-reference — {count} {} target{}; pick one to insert it at the caret{stale_note}",
                panel.xref_kind.label(),
                if count == 1 { "" } else { "s" }
            )
        }
        LinksMode::Figures => {
            if panel.figures_state.locked {
                format!(
                    "Table of figures — a generated list is locked; unlock it before inserting or updating{stale_note}"
                )
            } else if panel.figures_state.unreachable {
                format!(
                    "Table of figures — a generated list stands where it can't be updated; move it into the main text in its own paragraph first{stale_note}"
                )
            } else if panel.figures_state.labels.is_empty() {
                format!(
                    "Table of figures — none yet; insert at the caret for a caption label{stale_note}"
                )
            } else {
                format!(
                    "Table of figures — present ({}); update it, or insert another at the caret{stale_note}",
                    panel.figures_state.labels.join(", ")
                )
            }
        }
        LinksMode::Index => {
            let marked = panel.index_state.marked;
            if panel.index_state.locked {
                format!(
                    "Index — {marked} marked entries; a generated list is locked, unlock it before inserting or updating{stale_note}"
                )
            } else if panel.index_state.unreachable {
                format!(
                    "Index — {marked} marked entries; a generated list stands where it can't be updated, move it into the main text in its own paragraph first{stale_note}"
                )
            } else if panel.index_state.present {
                format!(
                    "Index — present, {marked} marked entries; update it, or re-set its settings{stale_note}"
                )
            } else {
                format!(
                    "Index — none yet, {marked} marked entries; mark entries, then insert at the caret{stale_note}"
                )
            }
        }
        LinksMode::Sources => {
            let state = &panel.bib_state;
            let cited = state.sources.iter().filter(|s| s.citations > 0).count();
            let bibliography = match state.present {
                0 => "no bibliography yet".to_string(),
                1 => "bibliography present".to_string(),
                n => format!("{n} bibliographies present"),
            };
            let blocker = if state.locked {
                "; a generated list is locked, unlock it before updating"
            } else if state.unreachable {
                "; a generated list stands where it can't be updated, move it into the main text in its own paragraph first"
            } else if state.locked_citations > 0 {
                "; a citation is locked, unlock it before refreshing"
            } else {
                ""
            };
            if state.sources.is_empty() {
                format!(
                    "Sources — none yet, {} style, {bibliography}; type an author and title below to add one{blocker}{stale_note}",
                    state.style.name()
                )
            } else {
                format!(
                    "Sources — {} source{}, {cited} cited, {} style, {bibliography}{blocker}{stale_note}",
                    state.sources.len(),
                    if state.sources.len() == 1 { "" } else { "s" },
                    state.style.name()
                )
            }
        }
        LinksMode::Authorities => {
            let state = &panel.auth_state;
            let table = match state.present {
                0 => "no table yet".to_string(),
                1 => "table present".to_string(),
                n => format!("{n} tables present"),
            };
            // Marking is not a rebuild and still works
            // beside a blocked list; only insert/update
            // wait for the unlock/move.
            let blocker = if state.locked {
                "; a generated list is locked, unlock it before inserting or updating the table"
            } else if state.unreachable {
                "; a generated list stands where it can't be updated, move it into the main text in its own paragraph before inserting or updating the table"
            } else {
                ""
            };
            if state.marked == 0 {
                format!(
                    "Authorities — no marked citations yet, {table}; select a citation and mark it below{blocker}{stale_note}"
                )
            } else {
                format!(
                    "Authorities — {} marked citation{} ({} distinct), {table}{blocker}{stale_note}",
                    state.marked,
                    if state.marked == 1 { "" } else { "s" },
                    state.entries.len()
                )
            }
        }
        LinksMode::Equations => {
            let state = &panel.eq_state;
            let count = match (state.total, state.display) {
                (0, _) => "no equations in the body yet".to_string(),
                (1, 0) => "1 equation in the body (inline)".to_string(),
                (1, _) => "1 equation in the body (display)".to_string(),
                (n, 0) => format!("{n} equations in the body (all inline)"),
                (n, d) if d == n => format!("{n} equations in the body (all display)"),
                (n, d) => format!("{n} equations in the body ({d} display)"),
            };
            match &state.at_caret {
                Some(at) => format!(
                    "Equations — {count}; at the caret: {}{} ({}{}{}){stale_note}",
                    at.linear.chars().take(80).collect::<String>(),
                    if at.linear.chars().count() > 80 {
                        "…"
                    } else {
                        ""
                    },
                    if at.display { "display" } else { "inline" },
                    if at.linear_form { ", linear form" } else { "" },
                    if at.numbered { ", numbered" } else { "" },
                ),
                None => format!(
                    "Equations — {count}; type one below and insert it at the caret{stale_note}"
                ),
            }
        }
        LinksMode::MailMerge => {
            let state = &panel.merge_state;
            let kind = match state.kind {
                Some(kind) => kind.label().to_string(),
                None => "not started".to_string(),
            };
            let list = if state.fields.is_empty() {
                "no recipients selected".to_string()
            } else if state.records == state.source_records {
                format!(
                    "{} record{}",
                    state.records,
                    if state.records == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "{} of {} records merge",
                    state.records, state.source_records
                )
            };
            let preview = if state.preview {
                format!(", previewing record {} of {}", state.record, state.records)
            } else {
                String::new()
            };
            let fields = if state.doc_fields.is_empty() {
                "no merge fields in the document yet".to_string()
            } else {
                let shown: Vec<String> = state
                    .doc_fields
                    .iter()
                    .take(8)
                    .map(|field| format!("«{field}»"))
                    .collect();
                let more = state.doc_fields.len().saturating_sub(shown.len());
                format!(
                    "fields {}",
                    if more > 0 {
                        format!("{} +{more} more", shown.join(", "))
                    } else {
                        shown.join(", ")
                    }
                )
            };
            let unknown = if state.unknown_fields.is_empty() {
                String::new()
            } else {
                format!(
                    "; not in the recipient list: {}",
                    state
                        .unknown_fields
                        .iter()
                        .take(8)
                        .map(|field| format!("«{field}»"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            format!("Mail merge — {kind}, {list}{preview}; {fields}{unknown}{stale_note}")
        }
        LinksMode::Print => {
            let state = &panel.print_state;
            let selection = if state.has_selection {
                if state.selection_first_page == state.selection_last_page {
                    format!("selection on page {}", state.selection_first_page)
                } else {
                    format!(
                        "selection on pages {}–{}",
                        state.selection_first_page, state.selection_last_page
                    )
                }
            } else {
                "no selection".to_string()
            };
            let markup = if state.print_markup {
                "; Print Markup on"
            } else {
                ""
            };
            let dirty = if state.dirty {
                "; unsaved changes print as they stand and stay unsaved"
            } else {
                ""
            };
            format!(
                "Print to PDF — {} page{} in this layout, caret on page {}, {selection}{markup}{dirty}{stale_note}",
                state.pages,
                if state.pages == 1 { "" } else { "s" },
                state.caret_page,
            )
        }
        LinksMode::Fields => {
            let state = &panel.fields_state;
            let count = match (state.body_fields, state.body_locked) {
                (0, _) => "no fields in the body yet".to_string(),
                (1, 0) => "1 field in the body".to_string(),
                (1, _) => "1 field in the body (locked)".to_string(),
                (n, 0) => format!("{n} fields in the body"),
                (n, l) => format!("{n} fields in the body ({l} locked)"),
            };
            let selected = match state.selected.len() {
                0 => "none at the selection".to_string(),
                1 => {
                    let field = &state.selected[0];
                    let instr: String = field.instr.chars().take(60).collect();
                    format!(
                        "at the selection: {{ {instr}{} }}{}{}",
                        if field.instr.chars().count() > 60 {
                            "…"
                        } else {
                            ""
                        },
                        if field.range { " (range field)" } else { "" },
                        if field.locked { ", locked" } else { "" },
                    )
                }
                n => format!("{n} fields in the selection"),
            };
            let codes = if state.field_codes {
                "; field codes shown"
            } else {
                ""
            };
            format!("Fields — {count}; {selected}{codes}{stale_note}")
        }
    }
}

/// One heading target row's label (batch 23): level and
/// text, truncated for the row.
fn heading_target_label(level: u8, text: &str) -> String {
    let text: String = text.chars().take(80).collect();
    let text = text.replace('\n', " ");
    format!("H{level} {text}")
}

/// Where "Add to Dictionary" persists (batch 18):
/// `WC_CUSTOM_DICTIONARY` when set (tests, screenshot
/// isolation), else `$XDG_CONFIG_HOME/wordcraft-gpui/
/// custom-dictionary.txt`, else
/// `~/.config/wordcraft-gpui/custom-dictionary.txt`.
/// `None` when no home/config folder is known — added
/// words then live in memory only and the status bar
/// says so.
fn custom_dictionary_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("WC_CUSTOM_DICTIONARY").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })?;
    Some(config.join("wordcraft-gpui").join("custom-dictionary.txt"))
}

/// Pages intersecting [scroll_y, scroll_y+viewport_h], expanded ±1.
pub fn visible_pages(
    offsets: &[f32],
    heights: &[f32],
    scroll_y: f32,
    viewport_h: f32,
) -> Vec<usize> {
    let mut pages: Vec<usize> = offsets
        .iter()
        .zip(heights)
        .enumerate()
        .filter(|(_, (off, h))| **off + **h >= scroll_y && **off <= scroll_y + viewport_h)
        .map(|(i, _)| i)
        .collect();
    if let (Some(&first), Some(&last)) = (pages.first(), pages.last()) {
        if first > 0 {
            pages.insert(0, first - 1);
        }
        if last + 1 < offsets.len() {
            pages.push(last + 1);
        }
    }
    pages
}

pub fn fit_width_zoom(viewport_w: f32, page_w: f32) -> f32 {
    ((viewport_w - 48.0) / page_w).clamp(0.5, 2.0)
}

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Byte offset for a UTF-16 offset, clamped to a char boundary.
pub fn byte_for_utf16(s: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in s.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += ch.len_utf16();
    }
    s.len()
}

pub fn utf16_for_byte(s: &str, byte: usize) -> usize {
    utf16_len(&s[..byte.min(s.len())])
}

/// IME composition is deferred to #11 (ChatGPT High decision,
/// PR #19). GPUI callbacks carry no composition provenance token,
/// and on Wayland a one-byte IME commit arrives as a synthetic
/// `KeyDown` identical to a physical press, so no app-level
/// heuristic (timing window, text match, held commit) can tell a
/// stale commit from fresh typing. Composition is therefore
/// disabled at the input boundary instead of guessed at:
///
/// * `accepts_text_input` returns this flag, which makes GPUI
///   disable platform IME (Wayland `text_input.disable`), so the
///   platform never starts a composition or synthesizes commits.
/// * Mark/unmark/commit callbacks are total no-ops as defense in
///   depth: marked text is never stored, painted, or inserted,
///   even if a platform delivers one anyway.
/// * Ordinary typing is the supported path: physical `key_char`
///   from `on_key_down`, inserted exactly once in arrival order.
///
/// Full source evidence (Wayland synthetic one-byte commit
/// KeyDown, X11 never consulting `accepts_text_input`, stale
/// commit delivery, dropped `delete_surrounding_text`) and the
/// upstream GPUI patch spec that would unblock this:
/// `docs/IME-PROVENANCE.md`. Do not flip this flag without the
/// provenance guarantees listed there.
const IME_COMPOSITION_SUPPORTED: bool = false;

/// Supported ordinary-input path: insert `text` at the caret /
/// selection, or over an explicit UTF-16 replacement range in
/// the caret paragraph. Empty text over a range/selection
/// deletes it. Unicode text inserts verbatim.
fn insert_plain_text(
    doc: &mut DocumentView,
    range: Option<Range<usize>>,
    text: &str,
) -> Result<bool, String> {
    if let Some(range) = range {
        let para = doc.paragraph_text();
        let start = byte_for_utf16(&para, range.start);
        let end = byte_for_utf16(&para, range.end).max(start);
        doc.set_paragraph_selection_bytes(start, end);
    }
    if text.is_empty() {
        if doc.has_selection() {
            doc.backspace()?;
            return Ok(true);
        }
        return Ok(false);
    }
    doc.insert_text(text)?;
    Ok(true)
}

/// Text a physical key press contributes on the supported path,
/// or `None` for command/navigation/modifier keys. Shift is
/// already reflected in `key_char`; AltGr character input
/// (`prefer_character_input`) counts as ordinary typing, plain
/// Alt/Ctrl/platform chords do not.
fn ordinary_key_text(
    key: &str,
    key_char: Option<&str>,
    control: bool,
    platform: bool,
    alt: bool,
    prefer_character_input: bool,
) -> Option<String> {
    if control || platform || (alt && !prefer_character_input) {
        return None;
    }
    if matches!(
        key,
        "backspace"
            | "delete"
            | "enter"
            | "tab"
            | "escape"
            | "left"
            | "right"
            | "up"
            | "down"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
    ) {
        return None;
    }
    let text = key_char?;
    if text.is_empty() || text.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(text.to_string())
}

/// Deferred composition callbacks (#11): total no-ops. Marked
/// text never enters the document, whatever the range or text,
/// and no composition state exists to go stale across document
/// switches, focus loss, or caret moves.
fn deferred_mark_text(
    _doc: &mut DocumentView,
    _range: Option<Range<usize>>,
    _text: &str,
    _selected: Option<Range<usize>>,
) -> bool {
    false
}

fn deferred_unmark_text(_doc: &mut DocumentView) -> bool {
    false
}

fn deferred_composition_commit(
    _doc: &mut DocumentView,
    _range: Option<Range<usize>>,
    _text: &str,
) -> bool {
    false
}

/// Toolbar Undo/Redo click (Dot PR #20 P2): a disabled button is
/// non-interactive — no command, no revision bump, no repaint.
/// Returns whether the action ran. The bridge guards again, so
/// keyboard shortcuts share the same no-op semantics.
fn undo_redo_click(doc: &mut DocumentView, redo: bool) -> bool {
    if !(if redo { doc.can_redo() } else { doc.can_undo() }) {
        return false;
    }
    let _ = if redo { doc.redo() } else { doc.undo() };
    true
}

/// Boolean env flag for the screenshot harness: only a
/// recognized on-value enables it — `1`/`true`/`yes`/`on`
/// (trimmed, case-insensitive). Everything else is off:
/// absent, empty, explicit off values (`0`/`false`/`no`/
/// `off`), and unrecognized values alike (Dot PR #26 P2/P3:
/// mere presence, then any non-off string, used to turn
/// scripted edits on).
fn env_flag(value: Option<&std::ffi::OsStr>) -> bool {
    let Some(value) = value else {
        return false;
    };
    matches!(
        value.to_string_lossy().trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn env_flag_named(name: &str) -> bool {
    env_flag(std::env::var_os(name).as_deref())
}

/// Scripted screenshot state (typed text, centered
/// paragraph, word selection). Fixture-only harness (P2):
/// it can only ever operate on the built-in sample fixture,
/// never on a document the user supplied — see
/// `demo_fixture`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DemoFixture {
    edit: bool,
    batch9: bool,
    batch10: bool,
    batch11: bool,
    batch12: bool,
    batch13: bool,
    batch14: bool,
    batch15: bool,
    batch17: bool,
    batch18: bool,
    batch19: bool,
    batch20: bool,
    batch21: bool,
    batch22: bool,
    batch23: bool,
    batch24: bool,
    batch25: bool,
    batch26: bool,
    batch27: bool,
    batch28: bool,
    batch29: bool,
    batch30: bool,
    batch31: bool,
}

/// Decide whether the scripted-edit harness may run. All of:
/// screenshot mode (`WC_SHOT`) explicitly on, a demo flag
/// explicitly on, and NO supplied document (the sample
/// fixture is the only thing it may edit). A supplied path —
/// even one that fails to open and falls back to the sample —
/// disables the harness entirely.
#[allow(clippy::too_many_arguments)]
fn demo_fixture(
    supplied_document: bool,
    shot: bool,
    demo_edit: bool,
    demo_batch9: bool,
    demo_batch10: bool,
    demo_batch11: bool,
    demo_batch12: bool,
    demo_batch13: bool,
    demo_batch14: bool,
    demo_batch15: bool,
    demo_batch17: bool,
    demo_batch18: bool,
    demo_batch19: bool,
    demo_batch20: bool,
    demo_batch21: bool,
    demo_batch22: bool,
    demo_batch23: bool,
    demo_batch24: bool,
    demo_batch25: bool,
    demo_batch26: bool,
    demo_batch27: bool,
    demo_batch28: bool,
    demo_batch29: bool,
    demo_batch30: bool,
    demo_batch31: bool,
) -> Option<DemoFixture> {
    if supplied_document
        || !shot
        || !(demo_edit
            || demo_batch9
            || demo_batch10
            || demo_batch11
            || demo_batch12
            || demo_batch13
            || demo_batch14
            || demo_batch15
            || demo_batch17
            || demo_batch18
            || demo_batch19
            || demo_batch20
            || demo_batch21
            || demo_batch22
            || demo_batch23
            || demo_batch24
            || demo_batch25
            || demo_batch26
            || demo_batch27
            || demo_batch28
            || demo_batch29
            || demo_batch30
            || demo_batch31)
    {
        return None;
    }
    Some(DemoFixture {
        edit: demo_edit,
        batch9: demo_batch9,
        batch10: demo_batch10,
        batch11: demo_batch11,
        batch12: demo_batch12,
        batch13: demo_batch13,
        batch14: demo_batch14,
        batch15: demo_batch15,
        batch17: demo_batch17,
        batch18: demo_batch18,
        batch19: demo_batch19,
        batch20: demo_batch20,
        batch21: demo_batch21,
        batch22: demo_batch22,
        batch23: demo_batch23,
        batch24: demo_batch24,
        batch25: demo_batch25,
        batch26: demo_batch26,
        batch27: demo_batch27,
        batch28: demo_batch28,
        batch29: demo_batch29,
        batch30: demo_batch30,
        batch31: demo_batch31,
    })
}

/// A real picture file for the batch 18 screenshot
/// fixture: a 120×80 gradient BMP written to the temp
/// folder (fixture-only, like every demo flag). BMP is
/// generated byte-wise so no binary fixture is committed.
fn fixture_image_path() -> Option<PathBuf> {
    let (w, h) = (120usize, 80usize);
    let row = (w * 3 + 3) & !3;
    let mut bmp = Vec::with_capacity(54 + row * h);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((54 + row * h) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&(w as i32).to_le_bytes());
    bmp.extend_from_slice(&(h as i32).to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&[0; 24]);
    for y in 0..h {
        for x in 0..w {
            // BGR gradient, teal to orange.
            bmp.push((255 - x * 255 / w) as u8);
            bmp.push((y * 255 / h) as u8);
            bmp.push((x * 255 / w) as u8);
        }
        bmp.resize(bmp.len() + (row - w * 3), 0);
    }
    let path = std::env::temp_dir().join("wc-batch18-fixture.bmp");
    std::fs::write(&path, bmp).ok()?;
    Some(path)
}

/// Apply the scripted screenshot state to the fixture
/// document. Called once from `Shell::new`, only with a
/// `DemoFixture` produced by `demo_fixture` — there is no
/// path from a supplied document to here.
fn apply_demo_fixture(doc: &mut DocumentView, fixture: DemoFixture) {
    if fixture.edit {
        // Scripted evidence: type + select (screenshot).
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_text("Typed in GPUI: ");
        let _ = doc.nav("caret.home", false);
        let _ = doc.nav("caret.end", true);
    }
    if fixture.batch9 {
        // Scripted evidence (screenshot): center a body
        // paragraph (toolbar Center active), then a
        // double-click word selection inside it.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.set_alignment(Alignment::Center);
        if let Some((page, r)) = doc.caret_rect() {
            doc.click(page, r.x + 40.0, r.y + r.h / 2.0, 2, false);
        }
        // The scripted click arms a drag gesture; the harness
        // is not holding the mouse, so disarm it.
        doc.cancel_drag();
    }
    if fixture.batch10 {
        // Scripted evidence (screenshot): Title paragraph
        // becomes Heading 1, the intro becomes a bullet item,
        // and the body paragraph after the existing H1 becomes
        // an indented (level 1) numbered item — caret left
        // there so the toolbar shows Numbered active.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.set_para_style(ParaStyle::Heading1);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.toggle_list(ListKind::Bullet);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.toggle_list(ListKind::Numbered);
        let _ = doc.indent();
    }
    if fixture.batch13 {
        // Scripted evidence (screenshot): a 3×4 table
        // inserted at the intro paragraph and filled cell
        // by cell through Tab, with the Qty column selected
        // whole — the table panel opens over it in
        // `Shell::new` with the 3×4 picker size hovered.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.insert_table(3, 4);
        for (i, text) in [
            "Item", "Qty", "Price", "Total", "Paper", "12", "3", "36", "Ink", "4", "9", "36",
        ]
        .iter()
        .enumerate()
        {
            if i > 0 {
                let _ = doc.tab();
            }
            let _ = doc.insert_text(text);
        }
        // Back to the Qty header cell and select its column.
        for _ in 0..10 {
            let _ = doc.back_tab();
        }
        let _ = doc.select_column();
    }
    if fixture.batch17 {
        // Scripted evidence (screenshot): a misspelled
        // sentence at the top, selected, proofed as en-US
        // — red wave squiggles under "Teh"/"quik", the
        // Spellcheck toggle active, and the language panel
        // open over it in `Shell::new` with en-US checked.
        let _ = doc.nav("caret.docStart", false);
        let sentence = "Teh quik brown fox jumps over the lazy dog. ";
        let _ = doc.insert_text(sentence);
        // Byte selection inside the paragraph (not
        // select_paragraph, whose focus lands at the next
        // paragraph's start and would report its language).
        doc.set_paragraph_selection_bytes(0, sentence.len());
        let _ = doc.set_proofing_language("en-US");
        let _ = doc.set_spellcheck(true);
    }
    if fixture.batch18 {
        // Scripted evidence (screenshot): a misspelled
        // sentence proofed as en-US with a picture
        // inserted after it, caret inside "quik" — red
        // squiggles, the Suggestions panel open over it
        // in `Shell::new`, and the inserted image below.
        let _ = doc.nav("caret.docStart", false);
        let sentence = "Teh quik brown fox jumps over the lazy dog. ";
        let _ = doc.insert_text(sentence);
        doc.set_paragraph_selection_bytes(0, sentence.len());
        let _ = doc.set_proofing_language("en-US");
        let _ = doc.set_spellcheck(true);
        doc.set_paragraph_selection_bytes(sentence.len(), sentence.len());
        if let Some(image) = fixture_image_path() {
            let _ = doc.insert_image(&image);
        }
        // Caret inside "quik" (bytes 4..8).
        doc.set_paragraph_selection_bytes(5, 5);
    }
    if fixture.batch19 {
        // Scripted evidence (screenshot): a header typed
        // through header editing and closed back to the
        // body, then a picture inserted, resized to
        // 150%, and given alt text — caret after it, the
        // picture panel open over it in `Shell::new`.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.edit_header_footer(HeaderFooterKind::Header);
        let _ = doc.insert_text(" \u{00b7} Wordcraft GPUI batch 19");
        let _ = doc.close_header_footer();
        let _ = doc.nav("caret.docStart", false);
        let sentence = "Picture resize and alt text, header above. ";
        let _ = doc.insert_text(sentence);
        if let Some(image) = fixture_image_path() {
            let _ = doc.insert_image(&image);
        }
        let _ = doc.resize_picture_percent(150.0);
        let _ = doc.set_picture_alt("Teal to orange gradient");
    }
    if fixture.batch20 {
        // Scripted evidence (screenshot): narrow margins,
        // landscape, and two columns on the sample — the
        // page setup panel opens over it in `Shell::new`
        // with Narrow / Landscape / Two checked.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.set_margin_preset(MarginPreset::Narrow);
        let _ = doc.set_orientation(true);
        let _ = doc.set_columns(2);
    }
    if fixture.batch21 {
        // Scripted evidence (screenshot): a sentence with
        // a footnote typed at the page bottom and a
        // comment thread on it — the comments panel opens
        // over it in `Shell::new`.
        let _ = doc.nav("caret.docStart", false);
        let sentence = "Footnotes and comments, engine-backed. ";
        let _ = doc.insert_text(sentence);
        doc.set_paragraph_selection_bytes(0, 9);
        if let Ok(id) = doc.add_comment("Footnote sits at the page bottom.") {
            let _ = doc.reply_comment(id, "And comments live in this panel.");
        }
        doc.set_paragraph_selection_bytes(sentence.len() - 1, sentence.len() - 1);
        let _ = doc.insert_note(NoteKind::Footnote);
        let _ = doc.insert_text("Batch 21 note, typed in the footnote.");
        let _ = doc.return_to_body();
    }
    if fixture.batch22 {
        // Scripted evidence (screenshot): a sentence,
        // then tracking on — an inserted phrase, a
        // deleted word, and tracked bold — with the
        // changes panel open over it in `Shell::new`.
        let _ = doc.nav("caret.docStart", false);
        let sentence = "Track changes, engine-backed and honest. ";
        let _ = doc.insert_text(sentence);
        let _ = doc.set_track_changes(true);
        doc.set_paragraph_selection_bytes(15, 15);
        let _ = doc.insert_text("reviewed ");
        // "engine-backed" now sits after the insertion.
        let start = sentence.find("engine-backed").unwrap_or(0) + "reviewed ".len();
        doc.set_paragraph_selection_bytes(start, start + "engine-backed".len());
        let _ = doc.delete_forward();
        doc.set_paragraph_selection_bytes(0, 5);
        let _ = doc.toggle_bold();
        let _ = doc.nav("caret.docStart", false);
    }
    if fixture.batch23 {
        // Scripted evidence (screenshot): a bookmark and
        // a hyperlink in the intro, a table of contents
        // inserted at the top from the sample headings,
        // then the linked word selected again — the link
        // panel opens over it in `Shell::new` showing
        // its address and the place targets.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        doc.set_paragraph_selection_bytes(0, 5);
        let _ = doc.add_bookmark("IntroMark");
        // "Thursday" after the bookmark's two 3-byte
        // marks and "Every ".
        doc.set_paragraph_selection_bytes(12, 20);
        let _ = doc.insert_link(&LinkDestination::Url("https://example.com".into()), None);
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_toc(3);
        let _ = doc.goto_bookmark("IntroMark");
        doc.set_paragraph_selection_bytes(12, 20);
    }
    if fixture.batch24 {
        // Scripted evidence (screenshot): a Figure
        // caption below the intro and a second below
        // the next paragraph, then a label-and-number
        // cross-reference to the first at the intro's
        // end — the cross-reference panel opens over it
        // in `Shell::new` listing both captions.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.insert_caption(&CaptionOptions {
            label: "Figure".to_string(),
            text: "The shared studio".to_string(),
            ..CaptionOptions::default()
        });
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.insert_caption(&CaptionOptions {
            label: "Figure".to_string(),
            text: "Thursday, every week".to_string(),
            ..CaptionOptions::default()
        });
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.end", false);
        let _ = doc.insert_text(" See ");
        let _ = doc.insert_cross_reference(
            &CrossRefKind::Caption("Figure".to_string()),
            "Figure 1: The shared studio",
            CrossRefShow::Number,
        );
        let _ = doc.insert_text(".");
    }
    if fixture.batch25 {
        // Scripted evidence (screenshot): two Figure
        // captions below the intro paragraphs, a table
        // of figures for them at the top, and index
        // entries marked on two words — the index panel
        // opens over it in `Shell::new` with the marked
        // count and the entry field prefilled.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.insert_caption(&CaptionOptions {
            label: "Figure".to_string(),
            text: "The shared studio".to_string(),
            ..CaptionOptions::default()
        });
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.insert_caption(&CaptionOptions {
            label: "Figure".to_string(),
            text: "Thursday, every week".to_string(),
            ..CaptionOptions::default()
        });
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_figures(&FiguresOptions::default());
        let _ = doc.nav("caret.docEnd", false);
        let _ = doc.mark_index_entry(&IndexEntryOptions {
            entry: "Studio".to_string(),
            ..IndexEntryOptions::default()
        });
        let _ = doc.mark_index_entry(&IndexEntryOptions {
            entry: "Thursday".to_string(),
            subentry: "weekly".to_string(),
            ..IndexEntryOptions::default()
        });
        let _ = doc.nav("caret.docStart", false);
    }
    if fixture.batch26 {
        // Scripted evidence (screenshot): two sources
        // added, both cited in the intro, and a
        // bibliography inserted at the end — the sources
        // panel opens over it in `Shell::new` listing
        // both as cited.
        let _ = doc.save_source(&SourceOptions {
            kind: "book".to_string(),
            author: "Rivera, Alex".to_string(),
            title: "Shared Spaces".to_string(),
            year: "2021".to_string(),
            publisher: "Harbor Books".to_string(),
            ..SourceOptions::default()
        });
        let _ = doc.save_source(&SourceOptions {
            kind: "article".to_string(),
            author: "Chen, Mei".to_string(),
            title: "Night Markets".to_string(),
            year: "2023".to_string(),
            journal: "Studio Quarterly".to_string(),
            ..SourceOptions::default()
        });
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.end", false);
        let _ = doc.insert_text(" ");
        let _ = doc.insert_citation("Riv21", "23");
        let _ = doc.insert_text(" ");
        let _ = doc.insert_citation("Che23", "");
        let _ = doc.nav("caret.docEnd", false);
        let _ = doc.insert_bibliography("");
        let _ = doc.nav("caret.docStart", false);
    }
    if fixture.batch27 {
        // Scripted evidence (screenshot): two legal
        // citations marked in a sentence at the top and
        // a table of authorities inserted at the end —
        // the authorities panel opens over it in
        // `Shell::new` with the marked count, both
        // entries, and the first citation prefilled.
        let _ = doc.nav("caret.docStart", false);
        let sentence = "Smith v. Jones, 123 U.S. 456, and Doe v. Roe, 78 F.3d 90, agree. ";
        let _ = doc.insert_text(sentence);
        doc.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
        let _ = doc.mark_authority_citation("Smith v. Jones, 123 U.S. 456");
        let doe = sentence.find("Doe v. Roe").unwrap_or(0);
        doc.set_paragraph_selection_bytes(doe, doe + "Doe v. Roe".len());
        let _ = doc.mark_authority_citation("Doe v. Roe, 78 F.3d 90");
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_authorities();
        // Heading + two entries now stand above the
        // sentence paragraph.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        doc.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
    }
    if fixture.batch28 {
        // Scripted evidence (screenshot): a sentence
        // with an inline equation, then a numbered
        // display equation below it — the equations
        // panel opens over it in `Shell::new` with the
        // count, the equation at the caret, and its
        // linear text prefilled.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_text("Equations, engine-backed and honest. Energy ");
        let _ = doc.insert_equation("E=mc^2", EquationFormat::Linear, Some(false));
        let _ = doc.insert_text(", and the roots of a quadratic:");
        let _ = doc.new_paragraph();
        let _ = doc.insert_builtin_equation("quadratic", Some(true));
        let _ = doc.set_equation_numbered(true);
    }
    if fixture.batch29 {
        // Scripted evidence (screenshot): a letter
        // template with greeting, name, and city merge
        // fields, letters started, a two-record list
        // loaded, and Preview Results showing record 1
        // — the mail merge panel opens over it in
        // `Shell::new` with the kind, records, and
        // preview state. The list is the fixture's own
        // CSV text; no file is read.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_greeting_line();
        let _ = doc.insert_text(" Welcome to ");
        let _ = doc.insert_merge_field("City");
        let _ = doc.insert_text(", ");
        let _ = doc.insert_merge_field("FirstName");
        let _ = doc.insert_text(". Your letter is ready.");
        let _ = doc.set_mail_merge_kind(MailMergeKind::Letters);
        let _ = doc.load_mail_merge_csv(
            "FirstName,LastName,City\nAda,Lovelace,London\nGrace,Hopper,Paris\n",
        );
        let _ = doc.set_mail_merge_preview(true);
    }
    if fixture.batch30 {
        // Scripted evidence (screenshot): three pages
        // and a comment on the first, Print Markup on
        // — the print panel opens over it in
        // `Shell::new` with a custom range typed and
        // two collated copies chosen. Nothing prints;
        // the panel is the evidence.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_text("Print panel fixture. ");
        doc.set_paragraph_selection_bytes(0, 5);
        let _ = doc.add_comment("Markup prints this.");
        let _ = doc.nav("caret.docEnd", false);
        let _ = doc.insert_page_break();
        let _ = doc.insert_text("Second fixture page.");
        let _ = doc.insert_page_break();
        let _ = doc.insert_text("Third fixture page.");
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.set_print_markup(true);
    }
    if fixture.batch31 {
        // Scripted evidence (screenshot): a line with
        // author and page fields, the author field
        // selected — the fields panel opens over it in
        // `Shell::new` with the count, the selected
        // field, and its code prefilled.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.insert_text("Fields panel fixture. Written by ");
        let _ = doc.insert_field(FieldKind::Author);
        let _ = doc.insert_text(", page ");
        let _ = doc.insert_field(FieldKind::Page);
        let _ = doc.insert_text(" of ");
        let _ = doc.insert_field(FieldKind::NumPages);
        let _ = doc.insert_text(".");
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.go_to_field(true);
    }
    if fixture.batch12 {
        // Scripted evidence (screenshot): the intro paragraph
        // selected in Georgia 16 dark red with SimSun as its
        // East Asian family — toolbar Latin / EA / size /
        // color bar show the uniform per-slot state, and the
        // East Asian dropdown opens over it in `Shell::new`
        // with SimSun checked under its own document list.
        let _ = doc.nav("caret.docStart", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.nav("caret.paraDown", false);
        let _ = doc.select_paragraph();
        let _ = doc.set_font_family("Georgia");
        let _ = doc.set_east_asian_font_family("SimSun");
        let _ = doc.set_font_size(16.0);
        let _ = doc.set_font_color(FontColor::Rgb(0xC00000));
    }
}

/// One single-line text field in the find bar (batch 11):
/// text, byte cursor, and an optional selection anchor.
/// Deliberately minimal — no IME (deferred, #11), no field
/// undo; ordinary key_char typing only, like the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TextField {
    text: String,
    cursor: usize,
    anchor: Option<usize>,
}

impl TextField {
    fn new(text: String) -> Self {
        let cursor = text.len();
        Self {
            text,
            cursor,
            anchor: None,
        }
    }

    fn selected_range(&self) -> Option<std::ops::Range<usize>> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else {
            Some(anchor.min(self.cursor)..anchor.max(self.cursor))
        }
    }

    fn selected_text(&self) -> String {
        self.selected_range()
            .map(|r| self.text[r].to_string())
            .unwrap_or_default()
    }

    fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    /// Insert text, replacing any selection. Newlines are
    /// stripped: the bar is single-line, so a pasted
    /// paragraph cannot smuggle a multi-line query in.
    fn insert(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        if let Some(range) = self.selected_range() {
            self.text.replace_range(range.clone(), &clean);
            self.cursor = range.start + clean.len();
        } else {
            self.text.insert_str(self.cursor, &clean);
            self.cursor += clean.len();
        }
        self.anchor = None;
    }

    fn backspace(&mut self) {
        if let Some(range) = self.selected_range() {
            self.cursor = range.start;
            self.text.replace_range(range, "");
        } else if self.cursor > 0 {
            let prev = self.text[..self.cursor]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
        }
        self.anchor = None;
    }

    fn delete(&mut self) {
        if let Some(range) = self.selected_range() {
            self.cursor = range.start;
            self.text.replace_range(range, "");
        } else if self.cursor < self.text.len() {
            let next = self.text[self.cursor..]
                .char_indices()
                .nth(1)
                .map(|(i, _)| self.cursor + i)
                .unwrap_or(self.text.len());
            self.text.replace_range(self.cursor..next, "");
        }
        self.anchor = None;
    }

    fn move_cursor(&mut self, to: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = to.min(self.text.len());
        while !self.text.is_char_boundary(self.cursor) {
            self.cursor -= 1;
        }
    }

    fn move_left(&mut self, extend: bool) {
        if !extend && let Some(range) = self.selected_range() {
            self.move_cursor(range.start, false);
            return;
        }
        let prev = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.move_cursor(prev, extend);
    }

    fn move_right(&mut self, extend: bool) {
        if !extend && let Some(range) = self.selected_range() {
            self.move_cursor(range.end, false);
            return;
        }
        let next = self.text[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(i, _)| self.cursor + i)
            .unwrap_or(self.text.len());
        self.move_cursor(next, extend);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FindField {
    Query,
    Replace,
}

/// Find bar state (batch 11). `saved` is the selection from
/// before the bar opened, restored on Esc when the document
/// has not been edited since (bridge enforces the revision).
struct FindBar {
    replace_mode: bool,
    query: TextField,
    replacement: TextField,
    field: FindField,
    match_case: bool,
    status: FindStatus,
    saved: SavedSelection,
    message: Option<String>,
}

impl FindBar {
    fn active_field(&mut self) -> &mut TextField {
        match self.field {
            FindField::Query => &mut self.query,
            FindField::Replace => &mut self.replacement,
        }
    }
}

/// Match-count label: empty query shows nothing, no matches
/// says so, a current match reads "n of m", and matches
/// with the selection elsewhere read as a plain count.
/// Highlights/navigation cover the body, but Replace All
/// covers every shown story (headers/footers/notes/text
/// boxes): whenever the all-story total exceeds the body
/// count, the label states that total before the click —
/// including "No results in body" when only a header
/// matches — so Replace All never edits silently outside
/// the highlighted scope (Dot PR #28 P2).
fn find_count_label(query: &str, status: FindStatus) -> String {
    if query.is_empty() {
        return String::new();
    }
    let outside = status.total.saturating_sub(status.count);
    let base = if status.count == 0 {
        "No results".into()
    } else if let Some(current) = status.current {
        format!("{} of {}", current + 1, status.count)
    } else if status.count == 1 {
        "1 result".into()
    } else {
        format!("{} results", status.count)
    };
    if outside > 0 {
        format!(
            "{base} in body · Replace All scope: {} total (+{outside} outside body)",
            status.total
        )
    } else {
        base
    }
}

/// Which destructive action a discard confirmation authorizes.
/// Dot PR #21 round 2 P1: confirmation used to match only
/// (document, revision), so arming via one Open click let a
/// following Close discard without its own warning, and a
/// Close attempt let Recover replace the edits. The action is
/// part of the key: each action needs its own second attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DiscardAction {
    Open,
    Close,
    /// Recover is bound to the exact candidate path (Dot PR #21
    /// round 3 P2): arming Recover for candidate 1 must never
    /// authorize the first click on candidate 2.
    Recover(PathBuf),
}

/// Discard confirmation bound to one action on one document at
/// one *content* revision: arming it for document A (or an
/// older content revision of B, or a different action) never
/// authorizes discarding B's newer edits. A paint-only
/// spellcheck toggle moves only the paint generation, so it
/// neither disarms an armed confirmation nor needs a fresh
/// one — the content being discarded is unchanged (Dot PR
/// #34 P3).
type DiscardConfirm = Rc<RefCell<Option<(DiscardAction, u64, u64)>>>;

fn discard_armed(doc: &DocumentView, confirm: &DiscardConfirm, action: &DiscardAction) -> bool {
    confirm.borrow().as_ref() == Some(&(action.clone(), doc.id(), doc.content_revision()))
}

/// Guard shared by Open/Close/Recover: clean documents always
/// pass; a dirty document passes only when this exact action
/// was already armed at this exact (document, content
/// revision) — otherwise arm it and refuse, so the user
/// confirms with a second attempt at the same action.
fn discard_allowed(doc: &DocumentView, confirm: &DiscardConfirm, action: DiscardAction) -> bool {
    if doc.dirty() && !discard_armed(doc, confirm, &action) {
        *confirm.borrow_mut() = Some((action, doc.id(), doc.content_revision()));
        return false;
    }
    true
}

/// Close guard reads the ACTIVE document slot, which is updated
/// on every Open/Recover — never a document captured when the
/// callback was installed.
fn close_allowed(
    active: &Rc<RefCell<Rc<RefCell<DocumentView>>>>,
    confirm: &DiscardConfirm,
) -> bool {
    let doc = active.borrow().clone();
    let doc = doc.borrow();
    discard_allowed(&doc, confirm, DiscardAction::Close)
}

/// Save / Save As without holding a `RefMut` across the result
/// match (Dot PR #21 P1: the old match borrowed the same
/// RefCell in the Ok arm and panicked after the file was
/// already written). Result is bound first; recovery cleanup
/// borrows only after the mutable borrow is dropped.
fn save_active(doc: &Rc<RefCell<DocumentView>>, target: Option<&Path>) -> Result<PathBuf, String> {
    let result = {
        let mut d = doc.borrow_mut();
        match target {
            Some(path) => d.save_to(path).map(|()| path.to_path_buf()),
            None => d.save(),
        }
    };
    if result.is_ok() {
        doc.borrow_mut().clear_recovery();
    }
    result
}

/// A lossy write waiting for explicit confirmation (batch
/// 14): Save As to Markdown, Ctrl+S on a Markdown working
/// document, or an Export PDF target picked in a dialog.
/// Nothing is written — and no recovery copy is cleared —
/// until the user clicks the confirmation row's button.
/// Bound to the exact document and *content* revision the
/// warning was shown for — an edit (or a different document)
/// after arming makes the confirmation stale, so the warning
/// is re-shown for the new state instead of silently covering
/// it. Consent is per content revision: confirming one
/// Markdown save never covers the next edit's Ctrl+S (Dot PR
/// #31 P1 — a reopened .md edited with underline/color used
/// to lose them silently on Ctrl+S, recovery included). A
/// paint-only spellcheck toggle changes no content, so it
/// neither stales an armed warning nor voids recorded
/// consent (Dot PR #34 P3).
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingLossy {
    path: PathBuf,
    format: DocFormat,
    doc_id: u64,
    content_revision: u64,
}

impl PendingLossy {
    fn arm(doc: &DocumentView, path: PathBuf, format: DocFormat) -> Self {
        Self {
            path,
            format,
            doc_id: doc.id(),
            content_revision: doc.content_revision(),
        }
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.doc_id == doc.id() && self.content_revision == doc.content_revision()
    }

    fn confirm_label(&self) -> &'static str {
        match self.format {
            DocFormat::Markdown => "Save Markdown anyway",
            DocFormat::Pdf => "Export PDF anyway",
            DocFormat::Docx => "Save anyway",
        }
    }

    fn warning(&self) -> String {
        format!(
            "{} {}",
            self.format.lossy_warning().unwrap_or_default(),
            match self.format {
                DocFormat::Markdown => format!("Save {}?", self.path.display()),
                DocFormat::Pdf => format!("Export {}?", self.path.display()),
                DocFormat::Docx => String::new(),
            }
        )
    }
}

/// Session recovery path beside the main recovery copy:
/// `doc.wc-recovery.wc-session-recovery.docx`, then
/// `…wc-session2-recovery.docx`, and so on.
fn session_recovery_path_n(offered: &Path, n: u32) -> PathBuf {
    if n <= 1 {
        offered.with_extension("wc-session-recovery.docx")
    } else {
        offered.with_extension(format!("wc-session{n}-recovery.docx"))
    }
}

/// Every undecided recovery candidate beside a document
/// (Dot PR #21 round 2 P2): after a second crash both the
/// original recovery copy AND the previous session's autosave
/// exist. Both are offered — the session copy used to be
/// silently overwritten by the next autosave because only the
/// main copy was ever displayed.
/// Session recovery slots beside a document. Candidate
/// discovery and fresh-slot allocation share this exact range
/// (Dot PR #21 round 3 P2: discovery stopped at 16 while
/// allocation wrote up to 65, so session17+ copies were never
/// offered and slot 65 was silently overwritten).
const MAX_SESSION_RECOVERY: u32 = 64;

fn recovery_candidates(doc_recovery: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if doc_recovery.exists() {
        out.push(doc_recovery.to_path_buf());
    }
    for n in 1..=MAX_SESSION_RECOVERY {
        let candidate = session_recovery_path_n(doc_recovery, n);
        // A slot whose reservation lock is held is another
        // live instance's active autosave, not an undecided
        // crash candidate: offering it let Discard delete
        // that instance's only copy (Dot PR #21 round 7 P1).
        if candidate.exists() && !session_slot_locked(&candidate) {
            out.push(candidate);
        }
    }
    out
}

/// Whether a session slot's reservation lock is currently
/// held (by this or another instance). Probing takes and
/// immediately releases the lock when free; the marker file
/// stays, as with reservation itself.
fn session_slot_locked(session: &Path) -> bool {
    let Ok(lock) = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(session_reserve_path(session))
    else {
        return false;
    };
    lock.try_lock().is_err()
}

/// Whether `path` is a session slot actively held by an
/// instance other than the one owning `own_session`.
/// Validated again at Discard/Recover time, not only when
/// candidates are discovered.
fn candidate_active_elsewhere(path: &Path, own_session: Option<&Path>) -> bool {
    own_session != Some(path)
        && path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains(".wc-session"))
        && session_slot_locked(path)
}

/// First session path that does not exist yet: while offers
/// pend, autosave writes here so it can never overwrite an
/// undecided candidate. After another crash this file exists
/// and joins the candidate list instead.
/// `None` when every slot holds an undecided candidate:
/// autosave must refuse to write rather than overwrite one.
#[cfg(test)]
fn fresh_session_path(doc_recovery: &Path) -> Option<PathBuf> {
    (1..=MAX_SESSION_RECOVERY)
        .map(|n| session_recovery_path_n(doc_recovery, n))
        .find(|p| !p.exists())
}

/// Reservation lock beside a session slot. Two instances
/// opening the same document both saw the same first empty
/// slot and picked it before either timer wrote (Dot PR #21
/// round 5 P2). The reservation is an OS file lock held for
/// the state's lifetime, not the marker file's existence
/// (round 6 P2): the kernel releases it when the process
/// ends, so reopening never finds slots exhausted by leaked
/// markers, and releasing the lock never deletes recovery
/// data. The marker file itself is never removed — deleting
/// it after unlocking would let two instances lock different
/// inodes for the same slot. It is not a `.docx`, so
/// candidate discovery never offers it.
fn session_reserve_path(session: &Path) -> PathBuf {
    session.with_extension("reserve")
}

fn reserve_fresh_session(doc_recovery: &Path) -> Option<(PathBuf, std::fs::File)> {
    (1..=MAX_SESSION_RECOVERY)
        .map(|n| session_recovery_path_n(doc_recovery, n))
        .find_map(|p| {
            if p.exists() {
                return None;
            }
            let lock = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(session_reserve_path(&p))
                .ok()?;
            lock.try_lock().ok()?;
            // Re-check under the lock: another instance may
            // have written the slot file since the exists()
            // probe above.
            if p.exists() {
                return None;
            }
            Some((p, lock))
        })
}

/// Where autosave writes: always this session's reserved
/// slot, never the shared main recovery path. Two instances
/// with no offers pending used to both target the main path
/// before either wrote, so one instance's Save deleted the
/// other's autosave as its own (Dot PR #21 round 6 P2). No
/// free slot: refuse, never fall back onto a shared or
/// offered copy.
fn autosave_target(session: Option<&Path>) -> Option<PathBuf> {
    session.map(|s| s.to_path_buf())
}

/// One undecided recovery candidate and the document it
/// belongs to. Origin is per candidate (Dot PR #21 round 4
/// P1): offers for A and offers discovered beside a Save As
/// target B coexist, and Recover for each saves back to its
/// own original, never the other document's path.
/// Identity of the exact file version that was offered.
/// Two instances can both be offered the same main recovery
/// copy; if one Discards it and promotes its autosave onto
/// that path, the other's stale Discard must not delete the
/// newly promoted copy (Dot PR #21 round 8 P1). Inode +
/// length + timestamps change across the rename promotion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    #[cfg(unix)]
    ctime: (i64, i64),
    modified: Option<std::time::SystemTime>,
}

fn file_identity(path: &Path) -> Option<FileIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Some(FileIdentity {
        #[cfg(unix)]
        dev: meta.dev(),
        #[cfg(unix)]
        ino: meta.ino(),
        len: meta.len(),
        #[cfg(unix)]
        ctime: (meta.ctime(), meta.ctime_nsec()),
        modified: meta.modified().ok(),
    })
}

/// Non-blocking OS lock serializing a recovery operation
/// (Discard delete/promotion, Recover) on one candidate
/// path, held on the sibling `.reserve` marker. Released
/// by dropping the handle; never deletes data.
/// The lock is mandatory (Dot PR #21 round 9 P2): when it
/// cannot be taken (e.g. the .reserve marker is a directory)
/// Discard/Recover must stop before any mutation instead of
/// proceeding unlocked against another instance.
/// It must also never block (round 11 P2): a blocking lock
/// on a marker this same session already holds as its slot
/// reservation deadlocks the UI thread against itself
/// (flock is per open-file-description), and waiting on
/// another instance freezes the UI just the same. Contended
/// means refuse with an error and let the user retry.
fn lock_recovery_operation(path: &Path) -> Result<std::fs::File, String> {
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(session_reserve_path(path))
        .map_err(|e| {
            format!(
                "cannot lock recovery copy {} for a safe operation: {e}",
                path.display()
            )
        })?;
    lock.try_lock().map_err(|e| {
        format!(
            "cannot lock recovery copy {} for a safe operation: {e}",
            path.display()
        )
    })?;
    Ok(lock)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecoveryOffer {
    path: PathBuf,
    original: Option<PathBuf>,
    identity: Option<FileIdentity>,
}

/// Recovery offers + this session's autosave slot.
///
/// Candidates are (re)discovered whenever the document path
/// may have changed — after Save/Save As and before every
/// timer autosave — not only at Open (Dot PR #21 round 4 P1:
/// open A with no offers, Save As onto B which has an
/// undecided B recovery copy, edit, and the timer autosave
/// used to overwrite B's recovery because the offer list was
/// still empty, then Save deleted it as this session's own).
#[derive(Default)]
struct RecoveryState {
    offers: Vec<RecoveryOffer>,
    /// This session's reserved autosave slot.
    session: Option<PathBuf>,
    /// OS lock proving the slot reservation; dropping it
    /// (release, Open replacement, process end) frees the
    /// slot without touching recovery data.
    session_lock: Option<std::fs::File>,
    /// Recovery base (`<doc>.wc-recovery.docx`) the session
    /// slot was allocated beside; a path change reallocates.
    session_base: Option<PathBuf>,
    /// This session actually wrote the session slot file.
    /// Cleanup deletes it only then: a slot merely reserved
    /// (or written by another instance) is not ours to remove.
    session_written: bool,
}

impl RecoveryState {
    fn new(doc: &mut DocumentView) -> Self {
        let mut state = Self::default();
        state.refresh(doc);
        state
    }

    fn offer_paths(&self) -> Vec<PathBuf> {
        self.offers.iter().map(|o| o.path.clone()).collect()
    }

    /// Discover undecided candidates beside the document's
    /// current path and protect them. This session's own
    /// autosave (main or session slot) is never offered.
    fn refresh(&mut self, doc: &mut DocumentView) {
        // An offer that turns out to be a live instance's
        // locked slot is not ours to decide (round 7 P1).
        // An offer whose file is gone is revoked outright
        // (round 10 P1): retaining it with identity None let
        // a stale Discard/Recover later delete or open a
        // different instance's new autosave at the same path.
        // If a file reappears there, discovery below offers
        // it fresh, under its own identity, for a new call.
        let own = self.session.clone();
        self.offers
            .retain(|o| o.path.exists() && !candidate_active_elsewhere(&o.path, own.as_deref()));
        let recovery = doc.recovery_path();
        let original = doc.path().map(|p| p.to_path_buf());
        for candidate in recovery_candidates(&recovery) {
            if self.offers.iter().any(|o| o.path == candidate)
                || self.session.as_deref() == Some(candidate.as_path())
                || doc.is_own_recovery(&candidate)
            {
                continue;
            }
            // Identity is captured once, at offer time, and
            // never refreshed for an existing offer: a file
            // replaced since (another instance's promotion)
            // must mismatch at Discard/Recover, not silently
            // become the version the user thought they saw.
            let identity = file_identity(&candidate);
            self.offers.push(RecoveryOffer {
                path: candidate,
                original: original.clone(),
                identity,
            });
        }
        self.ensure_session(doc);
        let paths = self.offer_paths();
        doc.protect_recovery(&paths);
    }

    /// Autosave always needs a reserved session slot beside
    /// the current document — also with no offers pending,
    /// so two instances never share the main recovery path
    /// (round 6 P2). Reallocates when the slot is missing
    /// (round 4 P2: slots full at Open, Discard freed one,
    /// but autosave stayed paused because nothing retried
    /// allocation), when it collides with an offer, or when
    /// the document path changed.
    fn ensure_session(&mut self, doc: &mut DocumentView) {
        let recovery = doc.recovery_path();
        let valid = self.session.as_ref().is_some_and(|s| {
            self.session_base.as_deref() == Some(recovery.as_path())
                && !self.offers.iter().any(|o| &o.path == s)
        });
        if !valid {
            self.release_session(Some(doc));
            match reserve_fresh_session(&recovery) {
                Some((path, lock)) => {
                    self.session = Some(path);
                    self.session_lock = Some(lock);
                }
                None => {
                    self.session = None;
                    self.session_lock = None;
                }
            }
            self.session_base = Some(recovery);
        }
    }

    /// Give up the session slot: release its reservation
    /// lock, and delete the slot file only if this session
    /// wrote it (and it is not an undecided offer). Ownership
    /// of the slot path is dropped before the lock goes, so
    /// save cleanup can never delete the next instance's
    /// autosave in this slot (round 7 P1).
    fn release_session(&mut self, doc: Option<&mut DocumentView>) {
        if let Some(session) = self.session.take() {
            if let Some(doc) = doc {
                doc.unmark_own_recovery(&session);
            }
            if self.session_written && !self.offers.iter().any(|o| o.path == session) {
                let _ = std::fs::remove_file(&session);
            }
        }
        // Dropping the handle releases the OS lock; the
        // marker file stays (see session_reserve_path).
        self.session_lock = None;
        self.session_written = false;
        self.session_base = None;
    }

    /// Record a successful autosave write so cleanup knows
    /// the slot file is this session's own.
    fn note_autosave_written(&mut self, target: &Path) {
        if self.session.as_deref() == Some(target) {
            self.session_written = true;
        }
    }

    /// Explicit save supersedes this session's autosave only.
    /// Undecided offers stay; candidates beside the (possibly
    /// new) saved path are discovered and protected before
    /// the next autosave can touch them.
    fn after_save(&mut self, doc: &mut DocumentView) {
        self.release_session(Some(doc));
        self.refresh(doc);
    }

    /// Timer autosave target: refresh first so a candidate
    /// beside a changed path is protected before any write
    /// or promotion can reach it.
    fn autosave_target(&mut self, doc: &mut DocumentView) -> Option<PathBuf> {
        self.refresh(doc);
        autosave_target(self.session.as_deref())
    }

    /// Discard one candidate: only that file is deleted.
    /// When the last offer is decided, this session's autosave
    /// is promoted to the main recovery copy — refresh first
    /// so promotion can never overwrite a candidate beside a
    /// changed path that was not yet offered. While offers
    /// remain, a freed slot is reallocated for autosave.
    fn discard(&mut self, doc: &mut DocumentView, recovery: &Path) -> Result<(), String> {
        // The version the user actually saw, captured BEFORE
        // refresh: refresh revokes offers whose file vanished
        // and discovers a reappeared file as a fresh offer,
        // so validating against the post-refresh offer would
        // let this same stale click delete that new copy
        // (round 10 P1). No pre-refresh offer, an unknown
        // (None) offered identity, or a missing/changed file
        // all refuse below; the fresh offer then needs a
        // fresh decision.
        let pre_offered = self
            .offers
            .iter()
            .find(|o| o.path == recovery)
            .map(|o| o.identity);
        self.refresh(doc);
        // The candidate may have become this session's own
        // autosave slot during refresh (round 11 P2): all 64
        // slots full, another instance deletes slot1, and
        // this stale Discard's refresh reserves the freed
        // slot1 for this session. Taking the operation lock
        // on that same marker then deadlocked the UI against
        // its own reservation lock. The offered copy is
        // gone and the slot is ours now: revoke the offer
        // and refuse before any second lock.
        if self.session.as_deref() == Some(recovery) {
            self.offers.retain(|o| o.path != recovery);
            let paths = self.offer_paths();
            doc.protect_recovery(&paths);
            return Err(format!(
                "{} is now this session's autosave slot — not discarded",
                recovery.display()
            ));
        }
        // Re-validate identity at decision time (round 7
        // P1): a locked slot belongs to a live instance;
        // Discard must not delete its active autosave.
        if candidate_active_elsewhere(recovery, self.session.as_deref()) {
            self.offers.retain(|o| o.path != recovery);
            let paths = self.offer_paths();
            doc.protect_recovery(&paths);
            return Err(format!(
                "{} is another instance's active autosave — not discarded",
                recovery.display()
            ));
        }
        // Serialize against other instances' Discard/promotion
        // on this candidate and on the main copy (round 8 P1):
        // A and B can both hold an offer for the same main
        // file; A discards it and promotes its autosave onto
        // the path, then B's stale Discard deleted A's newly
        // promoted copy. Hold both locks across the identity
        // check, the delete, and any promotion rename.
        let candidate_lock = lock_recovery_operation(recovery)?;
        let main = doc.recovery_path();
        let main_lock = if main != recovery {
            Some(lock_recovery_operation(&main)?)
        } else {
            None
        };
        // The file on disk must still be the exact version
        // that was offered: BOTH identities must be present
        // and equal (round 10 P1 — an unknown offered
        // identity used to skip this check entirely, so a
        // stale Discard deleted a new instance's autosave
        // that had reused the slot). A mismatch, a vanished
        // file, or no/unknown offered version is a different
        // copy: keep whatever is on disk, re-offer it under
        // its current identity (or revoke the offer when the
        // file is gone), and make the user decide again.
        let current = file_identity(recovery);
        let exact = matches!(
            (pre_offered, current),
            (Some(Some(offered)), Some(now)) if offered == now
        );
        if !exact {
            match current {
                None => self.offers.retain(|o| o.path != recovery),
                Some(now) => {
                    if let Some(offer) = self.offers.iter_mut().find(|o| o.path == recovery) {
                        offer.identity = Some(now);
                    } else {
                        self.offers.push(RecoveryOffer {
                            path: recovery.to_path_buf(),
                            original: doc.path().map(|p| p.to_path_buf()),
                            identity: Some(now),
                        });
                    }
                }
            }
            let paths = self.offer_paths();
            doc.protect_recovery(&paths);
            return Err(format!(
                "{} changed since it was offered — review the new copy before discarding",
                recovery.display()
            ));
        }
        self.offers.retain(|o| o.path != recovery);
        let _ = std::fs::remove_file(recovery);
        if self.offers.is_empty() {
            // Promote only a slot this session wrote; a merely
            // reserved slot may hold another instance's file.
            let promote = self.session_written && self.session.as_ref().is_some_and(|s| s.exists());
            if promote {
                let session = self.session.clone().unwrap();
                let main = doc.recovery_path();
                match std::fs::rename(&session, &main) {
                    Ok(()) => {
                        // Ownership moves slot -> main BEFORE
                        // the lock is released below (round 7
                        // P1): the slot path staying "ours"
                        // let a later Save delete the next
                        // instance's autosave in that slot.
                        doc.transfer_own_recovery(&session, &main);
                        self.session_written = false;
                    }
                    Err(e) => {
                        // Round 6 P1: a failed promotion used
                        // to fall through to release_session,
                        // which deleted the only autosave copy.
                        // Keep file, reservation, and written
                        // flag; surface the error instead.
                        let paths = self.offer_paths();
                        doc.protect_recovery(&paths);
                        return Err(format!(
                            "recovery promotion failed, autosave kept at {}: {e}",
                            session.display()
                        ));
                    }
                }
            }
            // Operation locks end before slot release/realloc:
            // ensure_session reserving the just-freed slot
            // would fail try_lock against our own candidate
            // lock held above.
            drop(candidate_lock);
            drop(main_lock);
            self.release_session(Some(doc));
        } else {
            drop(candidate_lock);
            drop(main_lock);
            self.ensure_session(doc);
        }
        let paths = self.offer_paths();
        doc.protect_recovery(&paths);
        Ok(())
    }
}

impl Drop for RecoveryState {
    /// Open replaces the state wholesale and process exit
    /// drops it: release only the reservation lock, never
    /// recovery data (round 6 P2). A written session file
    /// left behind becomes a candidate at next open; an
    /// unwritten slot is immediately reservable again, so
    /// reopening with many pending offers cannot exhaust
    /// slots on leaked reservations.
    fn drop(&mut self) {
        self.session_lock = None;
    }
}

/// Autosave freshly recovered content to this session's
/// slot and settle the candidate. The result is bound to a
/// variable before matching (Dot PR #21 round 8 P2): matching
/// on `doc.borrow_mut().autosave…` kept the RefMut alive for
/// the whole match, so the Err arm borrowing again panicked
/// exactly when the write failed. On success ownership moves
/// candidate -> slot before the candidate file is deleted
/// (round 8 P1): the candidate path staying "ours" let a
/// later Save delete another instance's autosave written
/// into that freed slot. On failure the candidate stays
/// offered and stops being ours to clean up.
fn finish_recover_autosave(
    doc: &Rc<RefCell<DocumentView>>,
    state: &mut RecoveryState,
    recovery: &Path,
    target: &Path,
) -> Result<(), String> {
    let result = doc.borrow_mut().autosave_recovery_to(target);
    match result {
        Ok(_) => {
            state.note_autosave_written(target);
            state.offers.retain(|o| o.path != recovery);
            doc.borrow_mut().transfer_own_recovery(recovery, target);
            if recovery != target {
                let _ = std::fs::remove_file(recovery);
            }
            Ok(())
        }
        Err(e) => {
            let mut d = doc.borrow_mut();
            d.unmark_own_recovery(recovery);
            state.release_session(Some(&mut d));
            Err(format!(
                "recovered, but autosave failed ({e}); candidate kept at {}",
                recovery.display()
            ))
        }
    }
}

/// UTF-16 character index at a page point, in the caret
/// paragraph's coordinates. Points in another paragraph return
/// `None`: their offset is meaningless in this model. Read-only:
/// selection, caret, and page hint never move.
fn character_index_at(doc: &DocumentView, page: usize, x: f32, y: f32) -> Option<usize> {
    let (key, para, off) = doc.hit_probe(page, x, y)?;
    if key != doc.paragraph_key() {
        return None;
    }
    Some(utf16_for_byte(&para, off.min(para.len())))
}

/// Suggestions panel cache key + value (batch 18):
/// (document id, content revision, caret paragraph,
/// selection bytes, selected text, issue at the caret).
/// Selected text is in the key because a selection
/// spanning paragraphs reports collapsed bytes.
type SuggestionsCache = (
    u64,
    u64,
    String,
    (usize, usize),
    String,
    Option<ProofingIssue>,
);

/// Where a picture picked in the file dialog may land
/// (Dot PR #35 P3): the exact document, content
/// revision, and selection captured when the picker
/// opened. The dialog callback is asynchronous — the
/// user may edit, move the caret, or open another
/// document while it is up (the native picker is not
/// modal on every platform) — so a callback whose pin
/// no longer matches refuses instead of inserting into
/// whatever document/selection happens to be current.
/// `SavedSelection` carries the content revision, so
/// pinning it pins revision and selection together; a
/// paint-only change (spellcheck toggle) moves neither
/// and does not stale the pin.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ImagePickerPin {
    doc_id: u64,
    selection: SavedSelection,
}

impl ImagePickerPin {
    fn capture(doc: &DocumentView) -> Self {
        Self {
            doc_id: doc.id(),
            selection: doc.save_selection(),
        }
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.doc_id == doc.id() && self.selection == doc.save_selection()
    }
}

/// Which picture-panel field holds keyboard focus
/// (batch 19): Tab switches, Enter applies the active
/// one, Esc closes — the find bar's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PictureField {
    Width,
    Alt,
}

/// Picture panel state (batch 19): the targeted
/// picture as of open / last successful apply, pinned
/// to the exact document, content revision, and
/// selection like the image picker (Dot PR #35 P3).
/// The width / alt fields are snapshots of that
/// picture; if the document, revision, or selection
/// moves while the panel is open, applies refuse
/// instead of resizing or re-describing whatever
/// picture happens to be targeted then.
struct PicturePanel {
    pin: ImagePickerPin,
    state: Option<PictureState>,
    width: TextField,
    alt: TextField,
    field: PictureField,
}

impl PicturePanel {
    fn capture(doc: &DocumentView) -> Self {
        let state = doc.picture_state();
        let (width, alt) = match &state {
            Some(state) => (format!("{}", state.width_pt), state.alt.clone()),
            None => (String::new(), String::new()),
        };
        Self {
            pin: ImagePickerPin::capture(doc),
            state,
            width: TextField::new(width),
            alt: TextField::new(alt),
            field: PictureField::Alt,
        }
    }

    /// Re-pin and re-snapshot after a successful apply,
    /// so the next click acts on the picture as it now
    /// is, never on the pre-apply revision. Field text
    /// the user typed but has not applied yet survives
    /// the refresh (`preserve_*`): clicking 50% must
    /// not erase a half-typed alt description.
    fn refresh(&mut self, doc: &DocumentView, preserve_width: bool, preserve_alt: bool) {
        let field = self.field;
        let width = preserve_width.then(|| self.width.clone());
        let alt = preserve_alt.then(|| self.alt.clone());
        *self = Self::capture(doc);
        self.field = field;
        if let Some(width) = width {
            self.width = width;
        }
        if let Some(alt) = alt {
            self.alt = alt;
        }
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.pin.is_current(doc)
    }

    fn active_field(&mut self) -> &mut TextField {
        match self.field {
            PictureField::Width => &mut self.width,
            PictureField::Alt => &mut self.alt,
        }
    }
}

/// Which page-setup-panel field holds keyboard focus
/// (batch 20): Tab cycles, Enter applies the field's
/// group (exact margins, or column space), Esc closes —
/// the picture panel's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageSetupField {
    Top,
    Bottom,
    Left,
    Right,
    Space,
}

impl PageSetupField {
    const ALL: [PageSetupField; 5] = [
        PageSetupField::Top,
        PageSetupField::Bottom,
        PageSetupField::Left,
        PageSetupField::Right,
        PageSetupField::Space,
    ];

    fn step(self, forward: bool) -> Self {
        let index = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        let next = if forward {
            (index + 1) % Self::ALL.len()
        } else {
            (index + Self::ALL.len() - 1) % Self::ALL.len()
        };
        Self::ALL[next]
    }
}

/// Page setup panel state (batch 20): the caret
/// section's setup as of open / last successful apply,
/// pinned to the exact document, content revision, and
/// selection like the picture panel. The margin / space
/// fields are snapshots of that section; if the
/// document, revision, or selection moves while the
/// panel is open, applies refuse instead of restyling
/// whatever section happens to be targeted then.
struct PageSetupPanel {
    pin: ImagePickerPin,
    state: PageSetupState,
    top: TextField,
    bottom: TextField,
    left: TextField,
    right: TextField,
    space: TextField,
    field: PageSetupField,
}

impl PageSetupPanel {
    fn capture(doc: &mut DocumentView) -> Self {
        let state = doc.page_setup_state();
        Self {
            pin: ImagePickerPin::capture(doc),
            top: TextField::new(format!("{}", state.margin_top_pt)),
            bottom: TextField::new(format!("{}", state.margin_bottom_pt)),
            left: TextField::new(format!("{}", state.margin_left_pt)),
            right: TextField::new(format!("{}", state.margin_right_pt)),
            space: TextField::new(format!("{}", state.column_space_pt)),
            state,
            field: PageSetupField::Top,
        }
    }

    /// Re-pin and re-snapshot after a successful apply,
    /// so the next click acts on the section as it now
    /// is. Field text the user typed but has not applied
    /// yet survives the refresh (`preserve_*`): clicking
    /// Landscape must not erase half-typed margins.
    fn refresh(&mut self, doc: &mut DocumentView, preserve_margins: bool, preserve_space: bool) {
        let field = self.field;
        let margins = preserve_margins.then(|| {
            (
                self.top.clone(),
                self.bottom.clone(),
                self.left.clone(),
                self.right.clone(),
            )
        });
        let space = preserve_space.then(|| self.space.clone());
        *self = Self::capture(doc);
        self.field = field;
        if let Some((top, bottom, left, right)) = margins {
            self.top = top;
            self.bottom = bottom;
            self.left = left;
            self.right = right;
        }
        if let Some(space) = space {
            self.space = space;
        }
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.pin.is_current(doc)
    }

    fn active_field(&mut self) -> &mut TextField {
        match self.field {
            PageSetupField::Top => &mut self.top,
            PageSetupField::Bottom => &mut self.bottom,
            PageSetupField::Left => &mut self.left,
            PageSetupField::Right => &mut self.right,
            PageSetupField::Space => &mut self.space,
        }
    }
}

/// What the comments-panel field will do on Enter /
/// its apply button (batch 21): add a comment on the
/// pinned selection, reply to a thread, or replace a
/// comment's text. The target id is judged against the
/// panel pin, so it can never act on a different
/// comment that reused the id after an undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommentFieldMode {
    Add,
    Reply(u32),
    Edit(u32),
}

impl CommentFieldMode {
    fn apply_label(self) -> &'static str {
        match self {
            CommentFieldMode::Add => "Add comment",
            CommentFieldMode::Reply(_) => "Reply",
            CommentFieldMode::Edit(_) => "Save edit",
        }
    }
}

/// Comments panel state (batch 21): the comment list
/// as of open / last successful apply, pinned to the
/// exact document, content revision, and selection like
/// the picture panel — the selection is the anchor a
/// new comment lands on, so a moved caret must refuse
/// instead of commenting on whatever is selected then.
/// The field text survives refreshes that do not apply
/// it (resolve/delete/navigation), like the picture
/// panel's unapplied alt text.
struct CommentsPanel {
    pin: ImagePickerPin,
    entries: Vec<CommentEntry>,
    field: TextField,
    mode: CommentFieldMode,
}

impl CommentsPanel {
    fn capture(doc: &mut DocumentView) -> Self {
        Self {
            pin: ImagePickerPin::capture(doc),
            entries: doc.comments(),
            field: TextField::new(String::new()),
            mode: CommentFieldMode::Add,
        }
    }

    /// Re-pin and re-list after a successful apply or an
    /// anchor navigation, so the next click acts on the
    /// comments as they now are. Unapplied field text
    /// and its mode survive unless the mode's target is
    /// gone (deleted thread), which resets to Add with
    /// the text kept — never silently retargeted.
    fn refresh(&mut self, doc: &mut DocumentView, preserve_field: bool) {
        let field = preserve_field.then(|| self.field.clone());
        let mode = self.mode;
        *self = Self::capture(doc);
        if let Some(field) = field {
            self.field = field;
            self.mode = match mode {
                CommentFieldMode::Reply(id) | CommentFieldMode::Edit(id)
                    if !self.entries.iter().any(|e| e.id == id) =>
                {
                    CommentFieldMode::Add
                }
                mode => mode,
            };
        }
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.pin.is_current(doc)
    }
}

/// Changes panel state (batch 22): the tracked-change
/// list as of open / last successful apply, pinned to
/// the exact document, content revision, and selection
/// like the comments panel — Accept acts on the
/// selection, so a moved caret must refuse instead of
/// resolving whatever change is under it then.
struct ChangesPanel {
    pin: ImagePickerPin,
    entries: Vec<TrackedChange>,
    tracking: bool,
    /// Which entry Next/Previous or a move-only
    /// Accept/Reject targeted, when its collapsed anchor
    /// (a style revision at the document start) cannot
    /// be told from another revision by the selection
    /// alone (Dot PR #39 P2). Part of the pin: the same
    /// selection targeting a different revision is a
    /// different panel state, and the row is marked.
    target: Option<usize>,
}

impl ChangesPanel {
    fn capture(doc: &mut DocumentView) -> Self {
        Self {
            pin: ImagePickerPin::capture(doc),
            entries: doc.tracked_changes(),
            tracking: doc.track_changes_enabled(),
            target: doc.tracked_change_target(),
        }
    }

    /// Re-pin and re-list after a successful apply or a
    /// change navigation, so the next click acts on the
    /// changes as they now are.
    fn refresh(&mut self, doc: &mut DocumentView) {
        *self = Self::capture(doc);
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.pin.is_current(doc) && self.target == doc.tracked_change_target()
    }
}

/// Which links-panel field holds keyboard focus
/// (batch 23): Tab cycles the mode's fields, Enter
/// applies, Esc closes — the picture panel's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinksField {
    Text,
    Address,
    Name,
    // Sources mode (batch 26): the source form, the
    // citation pages, and the bibliography title.
    SrcAuthor,
    SrcTitle,
    SrcYear,
    SrcPublisher,
    SrcJournal,
    SrcUrl,
    CitePages,
    BibTitle,
}

/// Links panel state (batch 23): the mode, the place
/// targets, the selection's link, and whether a table
/// of contents stands, as of open / last successful
/// apply, pinned to the exact document, content
/// revision, and selection like the comments panel —
/// Apply acts on the selection, so a moved caret must
/// refuse instead of linking whatever is selected
/// then. The text field prefills a one-line selection
/// (Word's Text to display), the address field the
/// selection's current link; a multi-paragraph
/// selection prefills neither text claim.
struct LinksPanel {
    pin: ImagePickerPin,
    mode: LinksMode,
    field: LinksField,
    text: TextField,
    address: TextField,
    name: TextField,
    levels: u8,
    targets: LinkTargets,
    link_state: LinkState,
    has_toc: bool,
    /// Caption mode (batch 24): the chosen label
    /// (Figure/Table/Equation, a label already in use,
    /// or the custom-label field's text when
    /// `caption_custom_label`), position, exclude-label,
    /// number format, chapter level (0 = none, else
    /// heading level 1–3) and separator, plus the
    /// labels the body's captions already use. The
    /// caption text rides in `text`, the custom label
    /// in `name`.
    caption_label: String,
    caption_custom_label: bool,
    caption_above: bool,
    caption_exclude_label: bool,
    caption_format: CaptionFormat,
    caption_chapter: u8,
    caption_separator: String,
    caption_labels: Vec<String>,
    /// Cross-reference mode (batch 24): the chosen
    /// target kind and what it shows, and that kind's
    /// targets as of open / last apply / kind switch.
    xref_kind: CrossRefKind,
    xref_show: CrossRefShow,
    xref_targets: Vec<String>,
    /// Table-of-figures mode (batch 25): the chosen
    /// label (Figure/Table/Equation, a label already in
    /// use, or the custom-label field's text when
    /// `figures_custom_label`), include-label, page
    /// numbers, right-align, and tab leader, plus the
    /// tables that stand. The custom label rides in
    /// `name`.
    figures_label: String,
    figures_custom_label: bool,
    figures_include_label: bool,
    figures_page_numbers: bool,
    figures_right_align: bool,
    figures_leader: ListTabLeader,
    figures_state: FiguresState,
    /// Index mode (batch 25): the index that stands and
    /// its marked count, the insert/settings choices,
    /// and the mark-entry choices. The entry rides in
    /// `text` (prefilled from a one-line selection, as
    /// Word's Mark Entry dialog), the subentry in
    /// `address`, the cross-reference in `name`.
    index_state: IndexState,
    index_kind: IndexType,
    index_columns: u8,
    index_right_align: bool,
    index_leader: ListTabLeader,
    index_headings: bool,
    index_bookmark: Option<String>,
    index_bold: bool,
    index_italic: bool,
    index_all: bool,
    /// Sources mode (batch 26): the bibliography and
    /// sources that stand, the source being edited
    /// (`None` for a new one) and its chosen type
    /// (`None` keeps an imported type the panel does
    /// not offer), and the form fields. Fields the form
    /// does not show ride in the snapshot entry and
    /// survive an edit exactly.
    bib_state: BibliographyState,
    src_editing: Option<String>,
    src_kind: Option<SourceKind>,
    src_author: TextField,
    src_title: TextField,
    src_year: TextField,
    src_publisher: TextField,
    src_journal: TextField,
    src_url: TextField,
    cite_pages: TextField,
    bib_title: TextField,
    /// Authorities mode (batch 27): the table that
    /// stands and its marked citations. The citation
    /// entry rides in `text`, prefilled from a one-line
    /// selection, as Word's Mark Citation dialog.
    auth_state: AuthoritiesState,
    /// Equations mode (batch 28): the equations that
    /// stand and the one at the caret, the field's
    /// input format, and the insert display choice
    /// (`None` is Auto — display on an empty line,
    /// inline in text, the engine's rule). The
    /// equation rides in `text`: prefilled from a
    /// one-line selection (Word converts it), or with
    /// the at-caret equation's linear text so Replace
    /// starts from what stands.
    eq_state: EquationState,
    eq_format: EquationFormat,
    eq_display: Option<bool>,
    /// Mail merge mode (batch 29): the merge that
    /// stands, and a workbook awaiting its sheet
    /// choice — the file picked and the sheets it
    /// named, loaded nothing yet. The field name /
    /// find text rides in `text`, starting empty: a
    /// selection is not a field name, and prefill
    /// would claim it is.
    merge_state: MailMergeState,
    merge_pending: Option<PathBuf>,
    merge_sheets: Vec<String>,
    /// Print mode (batch 30): the document as the
    /// panel snapshot it, and the job settings the
    /// panel holds. The custom page range rides in
    /// `text`, starting empty — a selection is not a
    /// page range, and prefill would claim it is;
    /// `print_settings.pages` is filled from the
    /// field when the job runs, so the field is the
    /// one source. Settings start from the session:
    /// Print Markup as the preference stands.
    print_state: PrintState,
    print_settings: PrintSettings,
    /// Fields mode (batch 31): the fields that stand
    /// and the ones the selection holds. The code
    /// rides in `text`: prefilled with the selected
    /// field's instruction so Set code starts from
    /// what stands, empty when none is selected —
    /// a selection's text is not a field code, and
    /// prefill would claim it is.
    fields_state: FieldsState,
}

impl LinksPanel {
    fn capture(doc: &mut DocumentView, mode: LinksMode) -> Self {
        let targets = doc.link_targets();
        let link_state = doc.link_state();
        let has_toc = doc.has_toc();
        let selected = doc.selected_text();
        let text = if !selected.is_empty()
            && selected.len() <= 4096
            && !selected.contains(['\n', '\r', '\u{fffc}'])
        {
            selected
        } else {
            String::new()
        };
        let address = match &link_state {
            LinkState::One(address) => address.clone(),
            _ => String::new(),
        };
        let field = match mode {
            LinksMode::Link if text.is_empty() => LinksField::Text,
            LinksMode::Link => LinksField::Address,
            LinksMode::Bookmark => LinksField::Name,
            LinksMode::Toc => LinksField::Text,
            // Caption text starts empty — the selection
            // is not caption text, and prefill would
            // claim it is.
            LinksMode::Caption => LinksField::Text,
            LinksMode::Xref => LinksField::Text,
            LinksMode::Figures => LinksField::Name,
            LinksMode::Index => LinksField::Text,
            LinksMode::Sources => LinksField::SrcAuthor,
            LinksMode::Authorities => LinksField::Text,
            LinksMode::Equations => LinksField::Text,
            LinksMode::MailMerge => LinksField::Text,
            LinksMode::Print => LinksField::Text,
            LinksMode::Fields => LinksField::Text,
        };
        let text = if matches!(
            mode,
            LinksMode::Caption
                | LinksMode::Figures
                | LinksMode::Sources
                | LinksMode::MailMerge
                | LinksMode::Print
                | LinksMode::Fields
        ) {
            String::new()
        } else {
            text
        };
        let eq_state = doc.equation_state();
        let text = if mode == LinksMode::Equations
            && let Some(at) = &eq_state.at_caret
            && at.linear.len() <= 4096
            && !at.linear.chars().any(|c| c.is_control())
        {
            at.linear.clone()
        } else {
            text
        };
        let fields_state = doc.fields_state();
        let text = if mode == LinksMode::Fields
            && let Some(field) = fields_state.selected.first()
            && field.instr.len() <= 4096
            && !field.instr.chars().any(|c| c.is_control())
        {
            field.instr.clone()
        } else {
            text
        };
        let print_state = doc.print_state();
        let caption_labels = doc.caption_labels();
        let xref_kind = CrossRefKind::Heading;
        let xref_targets = doc.cross_ref_targets(&xref_kind);
        Self {
            pin: ImagePickerPin::capture(doc),
            mode,
            field,
            text: TextField::new(text),
            address: TextField::new(address),
            name: TextField::new(String::new()),
            levels: 3,
            targets,
            link_state,
            has_toc,
            caption_label: "Figure".to_string(),
            caption_custom_label: false,
            caption_above: false,
            caption_exclude_label: false,
            caption_format: CaptionFormat::Arabic,
            caption_chapter: 0,
            caption_separator: "-".to_string(),
            caption_labels,
            xref_kind,
            xref_show: CrossRefShow::Text,
            xref_targets,
            figures_label: "Figure".to_string(),
            figures_custom_label: false,
            figures_include_label: true,
            figures_page_numbers: true,
            figures_right_align: true,
            figures_leader: ListTabLeader::Dot,
            figures_state: doc.figures_state(),
            index_state: doc.index_state(),
            index_kind: IndexType::Indented,
            index_columns: 1,
            index_right_align: true,
            index_leader: ListTabLeader::Dot,
            index_headings: true,
            index_bookmark: None,
            index_bold: false,
            index_italic: false,
            index_all: false,
            bib_state: doc.bibliography_state(),
            auth_state: doc.authorities_state(),
            eq_state,
            eq_format: EquationFormat::Linear,
            eq_display: None,
            merge_state: doc.mail_merge_state(),
            merge_pending: None,
            merge_sheets: Vec::new(),
            print_state,
            print_settings: PrintSettings {
                markup: print_state.print_markup,
                ..PrintSettings::default()
            },
            fields_state,
            src_editing: None,
            src_kind: Some(SourceKind::Book),
            src_author: TextField::new(String::new()),
            src_title: TextField::new(String::new()),
            src_year: TextField::new(String::new()),
            src_publisher: TextField::new(String::new()),
            src_journal: TextField::new(String::new()),
            src_url: TextField::new(String::new()),
            cite_pages: TextField::new(String::new()),
            bib_title: TextField::new(String::new()),
        }
    }

    /// Re-pin and re-snapshot after a successful apply,
    /// so the next click acts on the document as it now
    /// is. Mode, chosen TOC levels, and the caption /
    /// cross-reference choices survive (the target list
    /// is re-read for the surviving kind, never the
    /// capture default's); typed field text survives
    /// only where the apply did not consume it
    /// (`preserve_*`), like the picture panel's
    /// unapplied alt text.
    fn refresh(
        &mut self,
        doc: &mut DocumentView,
        preserve_text: bool,
        preserve_address: bool,
        preserve_name: bool,
    ) {
        let mode = self.mode;
        let levels = self.levels;
        let field = self.field;
        let text = preserve_text.then(|| self.text.clone());
        let address = preserve_address.then(|| self.address.clone());
        let name = preserve_name.then(|| self.name.clone());
        let caption_label = self.caption_label.clone();
        let caption_custom_label = self.caption_custom_label;
        let caption_above = self.caption_above;
        let caption_exclude_label = self.caption_exclude_label;
        let caption_format = self.caption_format;
        let caption_chapter = self.caption_chapter;
        let caption_separator = self.caption_separator.clone();
        let xref_kind = self.xref_kind.clone();
        let xref_show = self.xref_show;
        let figures_label = self.figures_label.clone();
        let figures_custom_label = self.figures_custom_label;
        let figures_include_label = self.figures_include_label;
        let figures_page_numbers = self.figures_page_numbers;
        let figures_right_align = self.figures_right_align;
        let figures_leader = self.figures_leader;
        let index_kind = self.index_kind;
        let index_columns = self.index_columns;
        let index_right_align = self.index_right_align;
        let index_leader = self.index_leader;
        let index_headings = self.index_headings;
        let index_bookmark = self.index_bookmark.clone();
        let index_bold = self.index_bold;
        let index_italic = self.index_italic;
        let index_all = self.index_all;
        let src_editing = self.src_editing.clone();
        let src_kind = self.src_kind;
        let src_author = self.src_author.clone();
        let src_title = self.src_title.clone();
        let src_year = self.src_year.clone();
        let src_publisher = self.src_publisher.clone();
        let src_journal = self.src_journal.clone();
        let src_url = self.src_url.clone();
        let cite_pages = self.cite_pages.clone();
        let bib_title = self.bib_title.clone();
        let eq_format = self.eq_format;
        let eq_display = self.eq_display;
        let merge_pending = self.merge_pending.clone();
        let merge_sheets = self.merge_sheets.clone();
        let print_settings = self.print_settings.clone();
        *self = Self::capture(doc, mode);
        self.levels = levels;
        self.field = field;
        self.caption_label = caption_label;
        self.caption_custom_label = caption_custom_label;
        self.caption_above = caption_above;
        self.caption_exclude_label = caption_exclude_label;
        self.caption_format = caption_format;
        self.caption_chapter = caption_chapter;
        self.caption_separator = caption_separator;
        self.xref_kind = xref_kind;
        self.xref_show = xref_show;
        self.xref_targets = doc.cross_ref_targets(&self.xref_kind);
        self.figures_label = figures_label;
        self.figures_custom_label = figures_custom_label;
        self.figures_include_label = figures_include_label;
        self.figures_page_numbers = figures_page_numbers;
        self.figures_right_align = figures_right_align;
        self.figures_leader = figures_leader;
        self.index_kind = index_kind;
        self.index_columns = index_columns;
        self.index_right_align = index_right_align;
        self.index_leader = index_leader;
        self.index_headings = index_headings;
        // A bookmark choice the apply deleted (or that
        // never stood) does not survive as a claim.
        self.index_bookmark = index_bookmark.filter(|name| self.targets.bookmarks.contains(name));
        self.index_bold = index_bold;
        self.index_italic = index_italic;
        self.index_all = index_all;
        // The source form survives an apply that did not
        // consume it; the handlers that consume it clear
        // it themselves after a success.
        self.src_editing = src_editing;
        self.src_kind = src_kind;
        self.src_author = src_author;
        self.src_title = src_title;
        self.src_year = src_year;
        self.src_publisher = src_publisher;
        self.src_journal = src_journal;
        self.src_url = src_url;
        self.cite_pages = cite_pages;
        self.bib_title = bib_title;
        self.eq_format = eq_format;
        self.eq_display = eq_display;
        self.merge_pending = merge_pending;
        self.merge_sheets = merge_sheets;
        // Job settings survive an apply (a markup
        // toggle, a print) like the other modes'
        // choices; the state snapshot re-reads.
        self.print_settings = print_settings;
        if let Some(text) = text {
            self.text = text;
        }
        if let Some(address) = address {
            self.address = address;
        }
        if let Some(name) = name {
            self.name = name;
        }
    }

    fn is_current(&self, doc: &DocumentView) -> bool {
        self.pin.is_current(doc)
    }

    fn active_field(&mut self) -> &mut TextField {
        match self.field {
            LinksField::Text => &mut self.text,
            LinksField::Address => &mut self.address,
            LinksField::Name => &mut self.name,
            LinksField::SrcAuthor => &mut self.src_author,
            LinksField::SrcTitle => &mut self.src_title,
            LinksField::SrcYear => &mut self.src_year,
            LinksField::SrcPublisher => &mut self.src_publisher,
            LinksField::SrcJournal => &mut self.src_journal,
            LinksField::SrcUrl => &mut self.src_url,
            LinksField::CitePages => &mut self.cite_pages,
            LinksField::BibTitle => &mut self.bib_title,
        }
    }

    /// Clear the source form back to a new source
    /// (batch 26), after a save or a removal of the
    /// source it was editing.
    fn clear_source_form(&mut self) {
        self.src_editing = None;
        self.src_kind = Some(SourceKind::Book);
        for field in [
            &mut self.src_author,
            &mut self.src_title,
            &mut self.src_year,
            &mut self.src_publisher,
            &mut self.src_journal,
            &mut self.src_url,
        ] {
            *field = TextField::new(String::new());
        }
        self.field = LinksField::SrcAuthor;
    }
}

struct Shell {
    doc: Rc<RefCell<DocumentView>>,
    focus: FocusHandle,
    /// Find bar (batch 11): `None` when closed. The bar has
    /// its own focus handle so typing goes to the query /
    /// replacement fields, never into the document; Esc
    /// returns focus to `focus`.
    find_bar: Option<FindBar>,
    find_focus: FocusHandle,
    /// Last query / replacement / match-case, kept across
    /// opens like Word's dialog.
    last_find: (String, String, bool),
    /// Open font dropdown/palette (batch 12), if any, and
    /// the family list as of its last open (document fonts
    /// change as formatting is applied, so it is refreshed
    /// on every family-menu open, never cached across edits).
    font_menu: Option<FontMenu>,
    font_families: FontFamilies,
    /// Table panel (batch 13): insert picker + row/column
    /// controls, open under the toolbar like a font menu
    /// (one panel at a time). `table_hover` is the picker
    /// size under the pointer, (rows, columns).
    table_menu: bool,
    table_hover: Option<(usize, usize)>,
    /// Proofing-language panel (batch 17): built-in
    /// language choices + do-not-check for the selection,
    /// open under the toolbar like a font menu (one panel
    /// at a time).
    proofing_menu: bool,
    /// Suggestions panel (batch 18): suggestions /
    /// Ignore All / Add to Dictionary for the issue at
    /// the caret, open under the toolbar like a font
    /// menu (one panel at a time). The issue is cached
    /// per (document, content revision, caret paragraph,
    /// selection) so caret-blink repaints do not re-run
    /// the engine's suggestion search; any edit or caret
    /// move re-queries, and the bridge re-verifies the
    /// flagged word before acting on a click.
    suggestions_menu: bool,
    suggestions_cache: Option<SuggestionsCache>,
    /// Picture panel (batch 19): resize + alt text for
    /// the one targeted picture, open under the toolbar
    /// like a font menu (one panel at a time). `None`
    /// when closed; its fields have their own focus
    /// handle so typing never leaks into the document.
    picture_panel: Option<PicturePanel>,
    picture_focus: FocusHandle,
    /// Page setup panel (batch 20): margins /
    /// orientation / columns for the caret section,
    /// open under the toolbar like a font menu (one
    /// panel at a time). `None` when closed; its fields
    /// have their own focus handle so typing never
    /// leaks into the document.
    page_setup_panel: Option<PageSetupPanel>,
    page_setup_focus: FocusHandle,
    /// Comments panel (batch 21): comment threads with
    /// add / reply / edit / resolve / delete and
    /// Previous/Next anchor navigation, open under the
    /// toolbar like a font menu (one panel at a time).
    /// `None` when closed; its field has its own focus
    /// handle so typing never leaks into the document.
    comments_panel: Option<CommentsPanel>,
    comments_focus: FocusHandle,
    /// Changes panel (batch 22): tracked changes in the
    /// body with Previous/Next navigation and
    /// Accept/Reject (this one / all), open under the
    /// toolbar like a font menu (one panel at a time).
    /// `None` when closed; its focus handle keeps typing
    /// out of the document while it is open.
    changes_panel: Option<ChangesPanel>,
    changes_focus: FocusHandle,
    /// Links panel (batch 23): hyperlink / bookmark /
    /// table-of-contents / caption / cross-reference /
    /// table-of-figures / index modes, open under the toolbar
    /// like a font menu (one panel at a time). `None`
    /// when closed; its fields have their own focus
    /// handle so typing never leaks into the document.
    links_panel: Option<LinksPanel>,
    links_focus: FocusHandle,
    /// Custom dictionary file for Add to Dictionary
    /// (batch 18), wired into every document this shell
    /// shows. `None` in tests and when no config folder
    /// is known: added words then live in memory only.
    dictionary_path: Option<PathBuf>,
    /// Lossy Markdown save / PDF export awaiting the
    /// confirmation row's explicit click (batch 14).
    pending_lossy: Option<PendingLossy>,
    /// The one Markdown content revision the user explicitly
    /// consented to write lossily: (document id, content
    /// revision, path), recorded only after that confirmed
    /// write succeeds. Ctrl+S on a Markdown document whose
    /// current content revision is not exactly this one arms the
    /// confirmation row instead of writing — consent never
    /// carries to a later edit (Dot PR #31 P1).
    markdown_confirmed: Option<(u64, u64, PathBuf)>,
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    selecting: bool,
    caret_on: Rc<Cell<bool>>,
    zoom: f32,
    fit: bool,
    scroll_y: f32,
    viewport: Rc<Cell<(f32, f32)>>,
    painter: Rc<RefCell<Painter>>,
    status: String,
    painted_once: bool,
    confirm_discard: DiscardConfirm,
    /// Mirror of `doc` for the close callback, updated on every
    /// document replacement so the guard reads the active doc.
    active_doc: Rc<RefCell<Rc<RefCell<DocumentView>>>>,
    /// Undecided recovery candidates, each displayed with its
    /// own Recover/Discard and its own origin document; none
    /// is overwritten or deleted before the user decides.
    recovery: RecoveryState,
    /// Focus-loss / window-deactivation listeners that cancel
    /// an in-flight drag gesture; kept alive with the shell.
    _gesture_subscriptions: Vec<gpui::Subscription>,
    /// Content revision last seen by the autosave timer: a
    /// paint-only spellcheck toggle is not an edit, so it
    /// must not reset the idle clock or trigger a recovery
    /// rewrite (Dot PR #34 P3).
    last_content_revision: u64,
    last_edit_at: std::time::Instant,
    last_autosave_at: std::time::Instant,
    /// Batch 15 idle tracking for deferred work (unsupported
    /// scan, word recount): content revision last seen by
    /// render and when it last changed. Deferred work runs
    /// only after the content has been quiet briefly, never
    /// mid-burst; a paint-only toggle does not restart it.
    render_content_revision: u64,
    last_change_at: std::time::Instant,
    /// Batch 15 screenshot fixture: focus the first toolbar
    /// control on first paint so the focus ring is evidence,
    /// not a claim. Fixture-only, like every demo flag.
    fixture_focus_toolbar: bool,
}

impl Shell {
    /// Test constructor: no dictionary file wired, so
    /// tests never read or write the user's config.
    #[cfg(test)]
    fn new(doc: DocumentView, fixture: Option<DemoFixture>, cx: &mut Context<Self>) -> Self {
        Self::new_with_dictionary(doc, fixture, None, cx)
    }

    fn new_with_dictionary(
        mut doc: DocumentView,
        fixture: Option<DemoFixture>,
        dictionary_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Wire the custom dictionary before anything
        // paints: words the user added in earlier sessions
        // must not squiggle. A wiring failure is kept for
        // the status bar and retried on Add — never
        // silently downgraded to session-only.
        // Only an existing dictionary is wired (and
        // loaded) at startup: launching the app must not
        // create config files. The first Add wires —
        // creating — the file (see add_to_dictionary_click).
        let dictionary_error = dictionary_path
            .as_ref()
            .filter(|path| path.exists())
            .and_then(|path| {
                doc.wire_custom_dictionary(path)
                    .err()
                    .map(|e| format!("Custom dictionary unavailable: {e}"))
            });
        // Crash recovery offers (#15): leftover recovery files
        // (possibly two after a second crash) are offered,
        // never silently applied, overwritten, or deleted.
        let recovery = RecoveryState::new(&mut doc);
        // Fixture-only screenshot harness (Dot PR #26 P2):
        // `fixture` is `Some` only when no document was
        // supplied and WC_SHOT + a demo flag are explicitly
        // on, so scripted edits can never touch a user file.
        if let Some(fixture) = fixture {
            apply_demo_fixture(&mut doc, fixture);
        }
        // Batch 11 screenshot fixture: find bar open in
        // replace mode over the sample, query "studio"
        // highlighted with the current match selected. The
        // document itself is not edited.
        let find_bar = if fixture.is_some_and(|f| f.batch11) {
            let saved = doc.save_selection();
            let status = doc.find("studio", false).unwrap_or_default();
            Some(FindBar {
                replace_mode: true,
                query: TextField::new("studio".into()),
                replacement: TextField::new("atelier".into()),
                field: FindField::Query,
                match_case: false,
                status,
                saved,
                message: None,
            })
        } else {
            None
        };
        // Batch 12 screenshot fixture: East Asian family
        // dropdown open over the scripted Georgia/SimSun
        // selection, its document fonts first.
        let (font_menu, font_families) = if fixture.is_some_and(|f| f.batch12) {
            (Some(FontMenu::EastAsianFamily), doc.font_families())
        } else {
            (None, FontFamilies::default())
        };
        // Batch 13 screenshot fixture: table panel open
        // over the scripted 3×4 table, picker hovering 3×4.
        let (table_menu, table_hover) = if fixture.is_some_and(|f| f.batch13) {
            (true, Some((3, 4)))
        } else {
            (false, None)
        };
        // Batch 17 screenshot fixture: language panel open
        // over the scripted misspelled selection.
        let proofing_menu = fixture.is_some_and(|f| f.batch17);
        // Batch 18 screenshot fixture: suggestions panel
        // open over the scripted misspelling + picture.
        let suggestions_menu = fixture.is_some_and(|f| f.batch18);
        // Batch 19 screenshot fixture: picture panel open
        // over the scripted resized picture + header.
        let picture_panel = if fixture.is_some_and(|f| f.batch19) {
            Some(PicturePanel::capture(&doc))
        } else {
            None
        };
        // Batch 20 screenshot fixture: page setup panel
        // open over the scripted narrow / landscape /
        // two-column sample.
        let page_setup_panel = if fixture.is_some_and(|f| f.batch20) {
            Some(PageSetupPanel::capture(&mut doc))
        } else {
            None
        };
        // Batch 21 screenshot fixture: comments panel
        // open over the scripted footnote + comment thread.
        let comments_panel = if fixture.is_some_and(|f| f.batch21) {
            Some(CommentsPanel::capture(&mut doc))
        } else {
            None
        };
        // Batch 22 screenshot fixture: changes panel
        // open over the scripted tracked sentence.
        let changes_panel = if fixture.is_some_and(|f| f.batch22) {
            Some(ChangesPanel::capture(&mut doc))
        } else {
            None
        };
        // Batch 23 screenshot fixture: link panel open
        // over the scripted bookmark + hyperlink + TOC.
        // Batch 24: cross-reference panel open over the
        // scripted captions, Figure kind + label-and-
        // number chosen so both caption targets list.
        let links_panel = if fixture.is_some_and(|f| f.batch23) {
            Some(LinksPanel::capture(&mut doc, LinksMode::Link))
        } else if fixture.is_some_and(|f| f.batch24) {
            let mut panel = LinksPanel::capture(&mut doc, LinksMode::Xref);
            panel.xref_kind = CrossRefKind::Caption("Figure".to_string());
            panel.xref_show = CrossRefShow::Number;
            panel.xref_targets = doc.cross_ref_targets(&panel.xref_kind);
            Some(panel)
        } else if fixture.is_some_and(|f| f.batch25) {
            Some(LinksPanel::capture(&mut doc, LinksMode::Index))
        } else if fixture.is_some_and(|f| f.batch26) {
            Some(LinksPanel::capture(&mut doc, LinksMode::Sources))
        } else if fixture.is_some_and(|f| f.batch27) {
            Some(LinksPanel::capture(&mut doc, LinksMode::Authorities))
        } else if fixture.is_some_and(|f| f.batch28) {
            Some(LinksPanel::capture(&mut doc, LinksMode::Equations))
        } else if fixture.is_some_and(|f| f.batch29) {
            Some(LinksPanel::capture(&mut doc, LinksMode::MailMerge))
        } else if fixture.is_some_and(|f| f.batch30) {
            let mut panel = LinksPanel::capture(&mut doc, LinksMode::Print);
            panel.print_settings.range = PrintRange::Custom;
            panel.print_settings.copies = 2;
            panel.text = TextField::new("1-2".to_string());
            Some(panel)
        } else if fixture.is_some_and(|f| f.batch31) {
            Some(LinksPanel::capture(&mut doc, LinksMode::Fields))
        } else {
            None
        };
        // Batch 14 screenshot fixture: the lossy Markdown
        // confirmation row armed over the sample (nothing
        // written — the row is the evidence), Export PDF in
        // the toolbar beside Save As.
        let pending_lossy = if fixture.is_some_and(|f| f.batch14) {
            Some(PendingLossy::arm(
                &doc,
                PathBuf::from("sample.md"),
                DocFormat::Markdown,
            ))
        } else {
            None
        };
        let last_content_revision = doc.content_revision();
        let doc = Rc::new(RefCell::new(doc));
        Self {
            active_doc: Rc::new(RefCell::new(doc.clone())),
            recovery,
            _gesture_subscriptions: Vec::new(),
            last_content_revision,
            last_edit_at: std::time::Instant::now(),
            last_autosave_at: std::time::Instant::now(),
            render_content_revision: last_content_revision,
            last_change_at: std::time::Instant::now(),
            fixture_focus_toolbar: fixture.is_some_and(|f| f.batch15),
            doc,
            focus: cx.focus_handle(),
            find_bar,
            find_focus: cx.focus_handle(),
            last_find: (String::new(), String::new(), false),
            font_menu,
            font_families,
            table_menu,
            table_hover,
            proofing_menu,
            suggestions_menu,
            suggestions_cache: None,
            picture_panel,
            picture_focus: cx.focus_handle(),
            page_setup_panel,
            page_setup_focus: cx.focus_handle(),
            comments_panel,
            comments_focus: cx.focus_handle(),
            changes_panel,
            changes_focus: cx.focus_handle(),
            links_panel,
            links_focus: cx.focus_handle(),
            dictionary_path,
            pending_lossy,
            markdown_confirmed: None,
            canvas_bounds: Rc::new(Cell::new(None)),
            selecting: false,
            caret_on: Rc::new(Cell::new(true)),
            zoom: if fixture.is_some_and(|f| f.batch15) {
                1.25
            } else if fixture.is_some_and(|f| {
                f.batch24 || f.batch25 || f.batch26 || f.batch27 || f.batch28 || f.batch29
            }) {
                // Batch 24/25 screenshot: 60% so both
                // scripted captions are in frame under
                // the panel.
                0.6
            } else if fixture.is_some_and(|f| f.batch21 || f.batch22 || f.batch23) {
                // Batch 21 screenshot: 75% so the footnote
                // text at the page bottom is in frame
                // under the comments panel.
                0.75
            } else {
                1.0
            },
            fit: false,
            scroll_y: 0.0,
            viewport: Rc::new(Cell::new((900.0, 700.0))),
            painter: Rc::new(RefCell::new(Painter::new())),
            status: if let Some(error) = dictionary_error {
                error
            } else if fixture.is_some_and(|f| f.batch15) {
                "Accessibility: F6 toolbar focus · Tab moves · Enter activates · Esc back to document · Ctrl+= zoom".into()
            } else {
                "Alpha — editing shell".into()
            },
            painted_once: false,
            confirm_discard: Rc::new(RefCell::new(None)),
        }
    }

    fn effective_zoom(&self) -> f32 {
        if self.fit {
            fit_width_zoom(self.viewport.get().0, self.doc.borrow().page_size(0).0)
        } else {
            self.zoom
        }
    }

    fn page_offsets(&self, zoom: f32) -> (Vec<f32>, Vec<f32>, f32) {
        let mut offsets = Vec::new();
        let mut heights = Vec::new();
        let mut y = PAGE_GAP;
        let doc = self.doc.borrow();
        for p in 0..doc.page_count() {
            let h = doc.page_size(p).1 * zoom;
            offsets.push(y);
            heights.push(h);
            y += h + PAGE_GAP;
        }
        (offsets, heights, y)
    }

    /// Window point -> (page, page-point x, y) using current layout.
    fn page_point(&self, pos: Point<Pixels>) -> Option<(usize, f32, f32)> {
        let bounds = self.canvas_bounds.get()?;
        let zoom = self.effective_zoom();
        let (offsets, heights, _) = self.page_offsets(zoom);
        let local_y = f32::from(pos.y - bounds.origin.y) + self.scroll_y;
        let page = offsets.iter().zip(&heights).position(|(off, h)| {
            local_y >= *off - PAGE_GAP / 2.0 && local_y <= off + h + PAGE_GAP / 2.0
        })?;
        let (pw, _) = self.doc.borrow().page_size(page);
        let page_x =
            bounds.origin.x + px(((f32::from(bounds.size.width) - pw * zoom) / 2.0).max(16.0));
        Some((
            page,
            f32::from(pos.x - page_x) / zoom,
            (local_y - offsets[page]) / zoom,
        ))
    }

    // --- Font dropdowns/palette (batch 12) ---

    /// Open/close a font menu from its toolbar button.
    /// Opening the family menu refreshes the list first:
    /// document fonts follow the current formatting, so a
    /// list cached across an edit would lie. Focus returns
    /// to the document so Esc and typing keep working.
    fn toggle_font_menu(&mut self, menu: FontMenu, window: &mut Window, cx: &mut Context<Self>) {
        self.table_menu = false;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        if self.font_menu == Some(menu) {
            self.font_menu = None;
        } else {
            if matches!(menu, FontMenu::Family | FontMenu::EastAsianFamily) {
                self.font_families = self.doc.borrow_mut().font_families();
            }
            self.font_menu = Some(menu);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Bookkeep one font action: success closes the menu
    /// (stepper passes `close_menu: false`), refusal — a
    /// protected document — keeps it open and puts the
    /// engine's reason in the status bar instead of
    /// silently doing nothing.
    fn apply_font(&mut self, result: Result<(), String>, close_menu: bool) {
        match result {
            Ok(()) => {
                if close_menu {
                    self.font_menu = None;
                }
            }
            Err(e) => self.status = e,
        }
    }

    // --- Table panel (batch 13) ---

    /// Open/close the table panel from its toolbar button.
    /// One panel at a time: opening it closes a font menu.
    fn toggle_table_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table_menu = !self.table_menu;
        if self.table_menu {
            self.font_menu = None;
            self.proofing_menu = false;
            self.suggestions_menu = false;
            self.picture_panel = None;
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
            self.table_hover = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Bookkeep one table action: inserting closes the
    /// panel (the picker did its job); row/column and
    /// selection actions keep it open for the next one. A
    /// refusal — a protected document — keeps it open and
    /// puts the engine's reason in the status bar. On
    /// success the caret/selection focus is scrolled into
    /// the viewport (Dot PR #30 P2): in a multi-page
    /// document the table may sit pages away from the
    /// current scroll position, and an insert / row /
    /// column / select action must not leave its result
    /// off-screen. Scrolling is shell-only state — it
    /// adds no undo step and never dirties the document.
    fn apply_table(&mut self, result: Result<(), String>, close_menu: bool) {
        match result {
            Ok(()) => {
                if close_menu {
                    self.table_menu = false;
                    self.table_hover = None;
                }
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
    }

    // --- Proofing panel (batch 17) ---

    /// Open/close the proofing-language panel from its
    /// toolbar button. One panel at a time: opening it
    /// closes a font menu and the table panel.
    fn toggle_proofing_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.proofing_menu = !self.proofing_menu;
        if self.proofing_menu {
            self.font_menu = None;
            self.table_menu = false;
            self.table_hover = None;
            self.suggestions_menu = false;
            self.picture_panel = None;
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Bookkeep one proofing action: success closes the
    /// panel (the pick did its job); a refusal — a
    /// protected document — keeps it open and puts the
    /// engine's reason in the status bar.
    fn apply_proofing(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.proofing_menu = false,
            Err(e) => self.status = e,
        }
    }

    // --- Suggestions panel (batch 18) ---

    /// Open/close the suggestions panel from its toolbar
    /// button (or Shift+F10). One panel at a time.
    fn toggle_suggestions_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suggestions_menu = !self.suggestions_menu;
        if self.suggestions_menu {
            self.font_menu = None;
            self.table_menu = false;
            self.table_hover = None;
            self.proofing_menu = false;
            self.suggestions_cache = None;
            self.picture_panel = None;
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The issue at the caret for the open panel, cached
    /// per (document, content revision, caret paragraph,
    /// selection): caret-blink repaints reuse it, any
    /// edit or caret move re-queries the engine.
    fn suggestions_issue(&mut self) -> Option<ProofingIssue> {
        let key = {
            let doc = self.doc.borrow();
            (
                doc.id(),
                doc.content_revision(),
                doc.paragraph_key(),
                doc.paragraph_selection_bytes(),
                doc.selected_text(),
            )
        };
        if let Some((id, revision, para, selection, selected, issue)) = &self.suggestions_cache
            && (*id, *revision, para, *selection, selected) == (key.0, key.1, &key.2, key.3, &key.4)
        {
            return issue.clone();
        }
        let issue = match self.doc.borrow_mut().proofing_issue() {
            Ok(issue) => issue,
            Err(e) => {
                self.status = e;
                None
            }
        };
        self.suggestions_cache = Some((key.0, key.1, key.2, key.3, key.4, issue.clone()));
        issue
    }

    /// Bookkeep one suggestions action: success closes
    /// the panel and says what happened; a refusal (stale
    /// word, protected document, dictionary failure)
    /// keeps it open with the reason in the status bar.
    fn apply_suggestions(&mut self, result: Result<String, String>) {
        match result {
            Ok(status) => {
                self.suggestions_menu = false;
                self.picture_panel = None;
                self.page_setup_panel = None;
                self.comments_panel = None;
                self.changes_panel = None;
                self.links_panel = None;
                self.suggestions_cache = None;
                self.status = status;
            }
            Err(e) => self.status = e,
        }
    }

    fn apply_suggestion_click(&mut self, expected: &str, suggestion: &str) {
        let result = self
            .doc
            .borrow_mut()
            .apply_suggestion(expected, suggestion)
            .map(|()| format!("Replaced {expected:?} with {suggestion:?}"));
        self.apply_suggestions(result);
    }

    fn ignore_all_click(&mut self, expected: &str) {
        let result = self
            .doc
            .borrow_mut()
            .ignore_all(expected)
            .map(|word| format!("Ignoring {word:?} for this session"));
        self.apply_suggestions(result);
    }

    fn add_to_dictionary_click(&mut self, expected: &str) {
        // Retry wiring first when a dictionary path is
        // configured: adding while unwired would keep the
        // word in memory while the panel claims it was
        // added to the dictionary.
        if let Some(path) = self.dictionary_path.clone()
            && self.doc.borrow().custom_dictionary_path() != Some(path.as_path())
            && let Err(e) = self.doc.borrow_mut().wire_custom_dictionary(&path)
        {
            self.status = format!("Custom dictionary unavailable: {e}");
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .add_to_dictionary(expected)
            .map(|(word, persisted)| {
                if persisted {
                    format!("Added {word:?} to the dictionary")
                } else {
                    format!("Added {word:?} for this session only (no dictionary file)")
                }
            });
        self.apply_suggestions(result);
    }

    /// F7 (Word): select the next spelling/grammar issue
    /// and open the suggestions panel over it; when the
    /// check completes, say so and keep the panel closed.
    fn next_issue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.doc.borrow_mut().next_proofing_issue();
        match result {
            Ok(Some(issue)) => {
                self.font_menu = None;
                self.table_menu = false;
                self.table_hover = None;
                self.proofing_menu = false;
                self.suggestions_menu = true;
                self.suggestions_cache = None;
                self.picture_panel = None;
                self.page_setup_panel = None;
                self.comments_panel = None;
                self.changes_panel = None;
                self.links_panel = None;
                self.scroll_to_caret();
                self.status = suggestions_heading(Some(&issue));
            }
            Ok(None) => {
                self.suggestions_menu = false;
                self.picture_panel = None;
                self.page_setup_panel = None;
                self.comments_panel = None;
                self.changes_panel = None;
                self.links_panel = None;
                self.status = "Spelling and grammar check complete".into();
            }
            Err(e) => self.status = e,
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Insert a picture file at the caret (batch 18),
    /// the dialog callback's landing spot: success
    /// scrolls it into view and names it; a refusal
    /// (not an image, protected document) is the status.
    /// A stale pin — document, content revision, or
    /// selection moved while the picker was open —
    /// refuses before anything runs, changing nothing
    /// (Dot PR #35 P3).
    fn insert_image_path(&mut self, path: &Path, pin: &ImagePickerPin) {
        if !pin.is_current(&self.doc.borrow()) {
            self.status = "Picture not inserted: the document or selection changed \
                           while the picker was open — try again"
                .into();
            return;
        }
        let result = self.doc.borrow_mut().insert_image(path);
        match result {
            Ok(()) => {
                self.scroll_to_caret();
                self.status = format!(
                    "Inserted picture {}",
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string())
                );
            }
            Err(e) => self.status = e,
        }
    }

    fn insert_image_dialog(&mut self, cx: &mut Context<Self>) {
        // Pin the landing spot before the picker opens;
        // the callback inserts only if it is still exact.
        let pin = ImagePickerPin::capture(&self.doc.borrow());
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            // GPUI's prompt has no extension filter; the
            // label states the formats and the engine
            // probes the file's magic bytes.
            prompt: Some("Insert picture (PNG, JPEG, GIF, WebP, BMP, TIFF)".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |shell, cx| {
                    shell.insert_image_path(&path, &pin);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // --- Picture panel (batch 19) ---

    /// Open/close the picture panel from its toolbar
    /// button. Opening snapshots the targeted picture
    /// and pins it (see `PicturePanel`), closes every
    /// other panel, and focuses the alt field so typing
    /// edits the description, never the document.
    fn toggle_picture_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picture_panel.is_some() {
            self.picture_panel = None;
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
            window.focus(&self.focus, cx);
        } else {
            self.font_menu = None;
            self.table_menu = false;
            self.table_hover = None;
            self.proofing_menu = false;
            self.suggestions_menu = false;
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
            self.picture_panel = Some(PicturePanel::capture(&self.doc.borrow()));
            window.focus(&self.picture_focus, cx);
        }
        cx.notify();
    }

    fn close_picture_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Whether the open panel still describes the exact
    /// document / revision / selection it snapshot. A
    /// stale apply refuses with the reason in the status
    /// bar and changes nothing.
    fn picture_pin_current(&mut self) -> bool {
        let current = self
            .picture_panel
            .as_ref()
            .is_some_and(|panel| panel.is_current(&self.doc.borrow()));
        if !current && self.picture_panel.is_some() {
            self.status =
                "Picture changed since the panel opened — close and reopen the Picture panel"
                    .into();
        }
        current
    }

    /// Bookkeep one picture apply: success re-pins the
    /// panel to the new revision/size/alt and says what
    /// happened; a refusal (protected document, invalid
    /// width) keeps the panel open with the reason.
    fn apply_picture(
        &mut self,
        result: Result<String, String>,
        preserve_width: bool,
        preserve_alt: bool,
    ) {
        match result {
            Ok(status) => {
                self.status = status;
                if let Some(panel) = &mut self.picture_panel {
                    panel.refresh(&self.doc.borrow(), preserve_width, preserve_alt);
                }
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
    }

    fn picture_scale_click(&mut self, percent: f32) {
        if !self.picture_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .resize_picture_percent(percent)
            .map(|()| format!("Picture resized to {percent:.0}%"));
        self.apply_picture(result, false, true);
    }

    fn picture_original_click(&mut self) {
        if !self.picture_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .reset_picture_size()
            .map(|()| "Picture restored to its original size".to_string());
        self.apply_picture(result, false, true);
    }

    fn picture_width_apply(&mut self) {
        if !self.picture_pin_current() {
            return;
        }
        let text = self
            .picture_panel
            .as_ref()
            .map(|panel| panel.width.text.trim().to_string())
            .unwrap_or_default();
        let Ok(width) = text.parse::<f32>() else {
            self.status = "Picture width must be a number of points, 1–4000".into();
            return;
        };
        let result = self
            .doc
            .borrow_mut()
            .resize_picture_width(width)
            .map(|()| format!("Picture width set to {} pt", pt_label(width)));
        self.apply_picture(result, false, true);
    }

    fn picture_alt_apply(&mut self) {
        if !self.picture_pin_current() {
            return;
        }
        let text = self
            .picture_panel
            .as_ref()
            .map(|panel| panel.alt.text.clone())
            .unwrap_or_default();
        let result = self
            .doc
            .borrow_mut()
            .set_picture_alt(&text)
            .map(|()| "Picture alt text updated".to_string());
        self.apply_picture(result, true, false);
    }

    // --- Page setup panel (batch 20) ---

    /// Open/close the page setup panel from its toolbar
    /// button. Opening snapshots the caret section and
    /// pins it (see `PageSetupPanel`), closes every
    /// other panel, and focuses the top-margin field so
    /// typing edits margins, never the document.
    fn toggle_page_setup_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_setup_panel.is_some() {
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
            window.focus(&self.focus, cx);
        } else {
            self.font_menu = None;
            self.table_menu = false;
            self.table_hover = None;
            self.proofing_menu = false;
            self.suggestions_menu = false;
            self.picture_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
            self.page_setup_panel = Some(PageSetupPanel::capture(&mut self.doc.borrow_mut()));
            window.focus(&self.page_setup_focus, cx);
        }
        cx.notify();
    }

    fn close_page_setup_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Whether the open panel still describes the exact
    /// document / revision / selection it snapshot. A
    /// stale apply refuses with the reason in the status
    /// bar and changes nothing.
    fn page_setup_pin_current(&mut self) -> bool {
        let current = self
            .page_setup_panel
            .as_ref()
            .is_some_and(|panel| panel.is_current(&self.doc.borrow()));
        if !current && self.page_setup_panel.is_some() {
            self.status =
                "Page setup changed since the panel opened — close and reopen the Page setup panel"
                    .into();
        }
        current
    }

    /// Bookkeep one page setup apply: success re-pins
    /// the panel to the new revision/state and says what
    /// happened; a refusal (protected document, margins
    /// leaving no room) keeps the panel open with the
    /// reason.
    fn apply_page_setup(
        &mut self,
        result: Result<String, String>,
        preserve_margins: bool,
        preserve_space: bool,
    ) {
        match result {
            Ok(status) => {
                self.status = status;
                if let Some(panel) = &mut self.page_setup_panel {
                    panel.refresh(&mut self.doc.borrow_mut(), preserve_margins, preserve_space);
                }
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
    }

    fn margin_preset_click(&mut self, preset: MarginPreset) {
        if !self.page_setup_pin_current() {
            return;
        }
        let [top, bottom, left, right] = preset.margins_pt();
        let result = self.doc.borrow_mut().set_margin_preset(preset).map(|()| {
            format!(
                "Margins: {} (T{} B{} L{} R{} pt{})",
                preset.label(),
                pt_label(top),
                pt_label(bottom),
                pt_label(left),
                pt_label(right),
                if preset == MarginPreset::Mirrored {
                    ", mirror margins on"
                } else {
                    ""
                },
            )
        });
        self.apply_page_setup(result, false, true);
    }

    fn margins_apply(&mut self) {
        if !self.page_setup_pin_current() {
            return;
        }
        let texts = self.page_setup_panel.as_ref().map(|panel| {
            [
                ("Top", panel.top.text.trim().to_string()),
                ("Bottom", panel.bottom.text.trim().to_string()),
                ("Left", panel.left.text.trim().to_string()),
                ("Right", panel.right.text.trim().to_string()),
            ]
        });
        let Some(texts) = texts else { return };
        let mut margins = [0.0_f32; 4];
        for (index, (name, text)) in texts.iter().enumerate() {
            match text.parse::<f32>() {
                Ok(value) => margins[index] = value,
                Err(_) => {
                    self.status = format!("{name} margin must be a number of points, 0 or more");
                    return;
                }
            }
        }
        let result = self
            .doc
            .borrow_mut()
            .set_margins(margins[0], margins[1], margins[2], margins[3])
            .map(|()| {
                format!(
                    "Margins set to T{} B{} L{} R{} pt",
                    pt_label(margins[0]),
                    pt_label(margins[1]),
                    pt_label(margins[2]),
                    pt_label(margins[3]),
                )
            });
        self.apply_page_setup(result, false, true);
    }

    fn orientation_click(&mut self, landscape: bool) {
        if !self.page_setup_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().set_orientation(landscape).map(|()| {
            if landscape {
                "Orientation: landscape".to_string()
            } else {
                "Orientation: portrait".to_string()
            }
        });
        self.apply_page_setup(result, true, true);
    }

    fn columns_click(&mut self, count: u32) {
        if !self.page_setup_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().set_columns(count).map(|()| {
            if count == 1 {
                "Columns: one".to_string()
            } else {
                format!("Columns: {count} equal")
            }
        });
        self.apply_page_setup(result, true, false);
    }

    fn columns_unequal_click(&mut self, narrow_left: bool) {
        if !self.page_setup_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .set_columns_unequal(narrow_left)
            .map(|()| {
                if narrow_left {
                    "Columns: two, narrow left".to_string()
                } else {
                    "Columns: two, narrow right".to_string()
                }
            });
        self.apply_page_setup(result, true, false);
    }

    fn column_separator_click(&mut self) {
        if !self.page_setup_pin_current() {
            return;
        }
        let Some(separator) = self
            .page_setup_panel
            .as_ref()
            .map(|panel| !panel.state.column_separator)
        else {
            return;
        };
        let result = self
            .doc
            .borrow_mut()
            .set_column_separator(separator)
            .map(|()| {
                if separator {
                    "Column separator line on".to_string()
                } else {
                    "Column separator line off".to_string()
                }
            });
        self.apply_page_setup(result, true, true);
    }

    fn column_space_apply(&mut self) {
        if !self.page_setup_pin_current() {
            return;
        }
        let text = self
            .page_setup_panel
            .as_ref()
            .map(|panel| panel.space.text.trim().to_string())
            .unwrap_or_default();
        let Ok(space) = text.parse::<f32>() else {
            self.status = "Column space must be a number of points, 0–300".into();
            return;
        };
        let result = self
            .doc
            .borrow_mut()
            .set_column_space(space)
            .map(|()| format!("Column space set to {} pt", pt_label(space)));
        self.apply_page_setup(result, true, false);
    }

    /// Keys while a page-setup-panel field holds focus.
    /// Everything is consumed here (the caller stops
    /// propagation) so typing can never leak into the
    /// document; Enter applies the active field's group,
    /// Tab / Shift+Tab cycle fields, Esc closes back to
    /// the page.
    fn page_setup_panel_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        if cmd_mod {
            match ks.key.as_str() {
                "s" if extend => self.save_as_dialog(cx),
                "s" => self.save(cx),
                "z" | "y" => {
                    let redo = ks.key == "y" || extend;
                    let _ = if redo {
                        self.doc.borrow_mut().redo()
                    } else {
                        self.doc.borrow_mut().undo()
                    };
                    self.scroll_to_caret();
                }
                "a" => {
                    if let Some(panel) = &mut self.page_setup_panel {
                        panel.active_field().select_all();
                    }
                }
                "c" | "x" => {
                    let text = self
                        .page_setup_panel
                        .as_mut()
                        .map(|panel| panel.active_field().selected_text())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    if ks.key == "x"
                        && let Some(panel) = &mut self.page_setup_panel
                    {
                        panel.active_field().backspace();
                    }
                }
                "v" => {
                    if let Some(text) = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()))
                        && let Some(panel) = &mut self.page_setup_panel
                    {
                        panel.active_field().insert(&text);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        match ks.key.as_str() {
            "escape" => {
                self.close_page_setup_panel(window, cx);
                return;
            }
            "enter" => {
                match self.page_setup_panel.as_ref().map(|panel| panel.field) {
                    Some(PageSetupField::Space) => self.column_space_apply(),
                    Some(_) => self.margins_apply(),
                    None => {}
                }
                cx.notify();
                return;
            }
            "tab" => {
                if let Some(panel) = &mut self.page_setup_panel {
                    panel.field = panel.field.step(!extend);
                    panel.active_field().select_all();
                }
                cx.notify();
                return;
            }
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                if let Some(panel) = &mut self.page_setup_panel {
                    let field = panel.active_field();
                    match ks.key.as_str() {
                        "backspace" => field.backspace(),
                        "delete" => field.delete(),
                        "left" => field.move_left(extend),
                        "right" => field.move_right(extend),
                        "home" => field.move_cursor(0, extend),
                        "end" => {
                            let len = field.text.len();
                            field.move_cursor(len, extend);
                        }
                        _ => unreachable!(),
                    }
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = ordinary_key_text(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.platform,
            ks.modifiers.alt,
            ev.prefer_character_input,
        ) && let Some(panel) = &mut self.page_setup_panel
        {
            panel.active_field().insert(&text);
            cx.notify();
        }
    }

    /// Keys while a picture-panel field holds focus.
    /// Everything is consumed here (the caller stops
    /// propagation) so typing can never leak into the
    /// document; Enter applies the active field, Tab
    /// switches fields, Esc closes back to the page.
    fn picture_panel_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        if cmd_mod {
            match ks.key.as_str() {
                "s" if extend => self.save_as_dialog(cx),
                "s" => self.save(cx),
                "z" | "y" => {
                    let redo = ks.key == "y" || extend;
                    let _ = if redo {
                        self.doc.borrow_mut().redo()
                    } else {
                        self.doc.borrow_mut().undo()
                    };
                    self.scroll_to_caret();
                }
                "a" => {
                    if let Some(panel) = &mut self.picture_panel {
                        panel.active_field().select_all();
                    }
                }
                "c" | "x" => {
                    let text = self
                        .picture_panel
                        .as_mut()
                        .map(|panel| panel.active_field().selected_text())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    if ks.key == "x"
                        && let Some(panel) = &mut self.picture_panel
                    {
                        panel.active_field().backspace();
                    }
                }
                "v" => {
                    if let Some(text) = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()))
                        && let Some(panel) = &mut self.picture_panel
                    {
                        panel.active_field().insert(&text);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        match ks.key.as_str() {
            "escape" => {
                self.close_picture_panel(window, cx);
                return;
            }
            "enter" => {
                match self.picture_panel.as_ref().map(|panel| panel.field) {
                    Some(PictureField::Width) => self.picture_width_apply(),
                    Some(PictureField::Alt) => self.picture_alt_apply(),
                    None => {}
                }
                cx.notify();
                return;
            }
            "tab" => {
                if let Some(panel) = &mut self.picture_panel {
                    panel.field = match panel.field {
                        PictureField::Width => PictureField::Alt,
                        PictureField::Alt => PictureField::Width,
                    };
                    panel.active_field().select_all();
                }
                cx.notify();
                return;
            }
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                if let Some(panel) = &mut self.picture_panel {
                    let field = panel.active_field();
                    match ks.key.as_str() {
                        "backspace" => field.backspace(),
                        "delete" => field.delete(),
                        "left" => field.move_left(extend),
                        "right" => field.move_right(extend),
                        "home" => field.move_cursor(0, extend),
                        "end" => {
                            let len = field.text.len();
                            field.move_cursor(len, extend);
                        }
                        _ => unreachable!(),
                    }
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = ordinary_key_text(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.platform,
            ks.modifiers.alt,
            ev.prefer_character_input,
        ) && let Some(panel) = &mut self.picture_panel
        {
            panel.active_field().insert(&text);
            cx.notify();
        }
    }

    // --- Header/footer editing (batch 19) ---

    /// Toolbar Header/Footer: move the caret into the
    /// story this page shows (created empty when none),
    /// close panels, and say how to get back. Typing
    /// then edits the story like body text; clicks
    /// reposition inside it (bridge hit story).
    fn edit_header_footer_click(
        &mut self,
        kind: HeaderFooterKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.font_menu = None;
        self.table_menu = false;
        self.table_hover = None;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        let result = self.doc.borrow_mut().edit_header_footer(kind);
        match result {
            Ok(()) => {
                self.status = format!(
                    "Editing {} — type to edit, Close H/F or Esc returns to the body",
                    kind.label()
                );
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Toolbar Close H/F / Esc: back to the body
    /// selection the user left; a still-empty created
    /// header/footer is removed by the engine.
    fn close_header_footer_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.doc.borrow_mut().close_header_footer();
        match result {
            Ok(()) => {
                self.status = "Header and footer closed".into();
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // --- Notes and comments (batch 21) ---

    /// Toolbar Footnote/Endnote (Ctrl+Alt+F/D): insert
    /// the mark at the caret and land in the note to
    /// type it, like Word. A refusal (caret outside the
    /// body, protected document) keeps the caret where
    /// it is and says why.
    fn insert_note_click(&mut self, kind: NoteKind, window: &mut Window, cx: &mut Context<Self>) {
        self.font_menu = None;
        self.table_menu = false;
        self.table_hover = None;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        let result = self.doc.borrow_mut().insert_note(kind);
        match result {
            Ok(()) => {
                self.status = format!(
                    "{} inserted — type the note, Back to body or Esc returns",
                    match kind {
                        NoteKind::Footnote => "Footnote",
                        NoteKind::Endnote => "Endnote",
                    }
                );
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Toolbar Back to body / Esc in a note: caret back
    /// just after the note's mark in the body.
    fn return_to_body_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let returned = self.doc.borrow_mut().return_to_body();
        if returned {
            self.status = "Back in the body".into();
            self.scroll_to_caret();
        }
        self.caret_on.set(true);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Open/close the comments panel from its toolbar
    /// button (Ctrl+Alt+M opens it in Add mode).
    /// Opening snapshots the comment list and pins the
    /// selection a new comment would anchor on (see
    /// `CommentsPanel`), closes every other panel, and
    /// focuses the field so typing writes the comment,
    /// never the document.
    fn toggle_comments_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comments_panel.is_some() {
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = None;
            window.focus(&self.focus, cx);
        } else {
            self.open_comments_panel(window, cx);
            return;
        }
        cx.notify();
    }

    fn open_comments_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_menu = None;
        self.table_menu = false;
        self.table_hover = None;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        if self.comments_panel.is_none() {
            self.comments_panel = Some(CommentsPanel::capture(&mut self.doc.borrow_mut()));
        }
        window.focus(&self.comments_focus, cx);
        cx.notify();
    }

    fn close_comments_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Whether the open panel still describes the exact
    /// document / revision / selection it snapshot. A
    /// stale apply refuses with the reason in the
    /// status bar and changes nothing.
    fn comments_pin_current(&mut self) -> bool {
        let current = self
            .comments_panel
            .as_ref()
            .is_some_and(|panel| panel.is_current(&self.doc.borrow()));
        if !current && self.comments_panel.is_some() {
            self.status =
                "Comments changed since the panel opened — close and reopen the Comments panel"
                    .into();
        }
        current
    }

    /// Bookkeep one comments apply: success re-pins the
    /// panel to the new revision/list and says what
    /// happened; a refusal keeps the panel open with
    /// the reason and the field text intact.
    fn apply_comments(&mut self, result: Result<String, String>, preserve_field: bool) {
        match result {
            Ok(status) => {
                self.status = status;
                if let Some(panel) = &mut self.comments_panel {
                    panel.refresh(&mut self.doc.borrow_mut(), preserve_field);
                }
            }
            Err(e) => self.status = e,
        }
    }

    /// Enter / apply button: add, reply, or save the
    /// edit, per the field mode. Success clears the
    /// field back to Add; the list re-pins.
    fn comment_field_apply(&mut self) {
        if !self.comments_pin_current() {
            return;
        }
        let Some((mode, text)) = self
            .comments_panel
            .as_ref()
            .map(|panel| (panel.mode, panel.field.text.clone()))
        else {
            return;
        };
        let result = {
            let mut doc = self.doc.borrow_mut();
            match mode {
                CommentFieldMode::Add => {
                    doc.add_comment(&text).map(|_| "Comment added".to_string())
                }
                CommentFieldMode::Reply(id) => doc
                    .reply_comment(id, &text)
                    .map(|_| "Reply added".to_string()),
                CommentFieldMode::Edit(id) => doc
                    .edit_comment(id, &text)
                    .map(|()| "Comment updated".to_string()),
            }
        };
        self.apply_comments(result, false);
    }

    /// Reply/Edit row buttons: arm the field for that
    /// comment — Edit loads its current text, selected,
    /// so typing replaces it. A resolved row refuses
    /// both until the thread is reopened (the bridge
    /// policy, Dot PR #38 P2): the field and its mode
    /// are left exactly as they were, so typed text is
    /// never cleared by clicking Reply on a resolved
    /// thread — reopen, then reply.
    fn comment_mode_click(&mut self, mode: CommentFieldMode) {
        if !self.comments_pin_current() {
            return;
        }
        // Judged on the effective thread status, like
        // the bridge: a resolved ancestor (a legacy
        // mixed file's resolved root over an unresolved
        // reply) refuses too, before any typing is spent.
        let branch_resolved = match mode {
            CommentFieldMode::Reply(id) | CommentFieldMode::Edit(id) => {
                self.comments_panel.as_ref().is_some_and(|panel| {
                    panel
                        .entries
                        .iter()
                        .find(|entry| entry.id == id)
                        .is_some_and(|entry| entry.thread_resolved)
                })
            }
            CommentFieldMode::Add => false,
        };
        if branch_resolved {
            self.status = match mode {
                CommentFieldMode::Reply(_) => {
                    "Comment thread is resolved — reopen it before replying".into()
                }
                _ => "Comment thread is resolved — reopen it before editing".into(),
            };
            return;
        }
        if let Some(panel) = &mut self.comments_panel {
            panel.mode = mode;
            panel.field = match mode {
                CommentFieldMode::Edit(id) => {
                    let text = panel
                        .entries
                        .iter()
                        .find(|e| e.id == id)
                        .map(|e| e.text.clone())
                        .unwrap_or_default();
                    let mut field = TextField::new(text);
                    field.select_all();
                    field
                }
                _ => TextField::new(String::new()),
            };
        }
        self.status = match mode {
            CommentFieldMode::Add => "Type the comment, Enter adds it".into(),
            CommentFieldMode::Reply(_) => "Type the reply, Enter adds it".into(),
            CommentFieldMode::Edit(_) => "Edit the comment, Enter saves it".into(),
        };
    }

    fn comment_resolve_click(&mut self, id: u32) {
        if !self.comments_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .toggle_comment_resolved(id)
            .map(|resolved| {
                if resolved {
                    "Comment thread resolved".to_string()
                } else {
                    "Comment thread reopened".to_string()
                }
            });
        self.apply_comments(result, true);
    }

    fn comment_delete_click(&mut self, id: u32) {
        if !self.comments_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .delete_comment(id)
            .map(|()| "Comment deleted (with its replies)".to_string());
        self.apply_comments(result, true);
    }

    /// Previous/Next anchor navigation from the panel:
    /// the caret move is the panel's own doing, so the
    /// panel re-pins to the new selection (a following
    /// Add anchors there) instead of going stale.
    fn comment_navigate_click(&mut self, forward: bool) {
        if !self.comments_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().navigate_comment(forward);
        match result {
            Ok(true) => {
                self.status = if forward {
                    "Next comment".into()
                } else {
                    "Previous comment".into()
                };
                if let Some(panel) = &mut self.comments_panel {
                    panel.refresh(&mut self.doc.borrow_mut(), true);
                }
                self.scroll_to_caret();
            }
            Ok(false) => {
                // No move is not always "none": with the
                // caret already on the only anchor, Next
                // wraps back to it and stays.
                let anchored = self
                    .comments_panel
                    .as_ref()
                    .is_some_and(|panel| panel.entries.iter().any(|e| e.anchored));
                self.status = if anchored {
                    "Already at the anchored comment".into()
                } else {
                    "No anchored comments to move to".into()
                };
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
    }

    /// Keys while the comments-panel field holds focus.
    /// Everything is consumed here (the caller stops
    /// propagation) so typing can never leak into the
    /// document; Enter applies the field, Esc closes
    /// back to the page.
    fn comments_panel_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        if cmd_mod {
            match ks.key.as_str() {
                "s" if extend => self.save_as_dialog(cx),
                "s" => self.save(cx),
                "z" | "y" => {
                    let redo = ks.key == "y" || extend;
                    let _ = if redo {
                        self.doc.borrow_mut().redo()
                    } else {
                        self.doc.borrow_mut().undo()
                    };
                    self.scroll_to_caret();
                }
                "a" => {
                    if let Some(panel) = &mut self.comments_panel {
                        panel.field.select_all();
                    }
                }
                "c" | "x" => {
                    let text = self
                        .comments_panel
                        .as_mut()
                        .map(|panel| panel.field.selected_text())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    if ks.key == "x"
                        && let Some(panel) = &mut self.comments_panel
                    {
                        panel.field.backspace();
                    }
                }
                "v" => {
                    if let Some(text) = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()))
                        && let Some(panel) = &mut self.comments_panel
                    {
                        // The field is single-line; a pasted
                        // newline becomes a space, never a
                        // paragraph the comment did not ask for.
                        panel.field.insert(&text.replace(['\n', '\r'], " "));
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        match ks.key.as_str() {
            "escape" => {
                self.close_comments_panel(window, cx);
                return;
            }
            "enter" => {
                self.comment_field_apply();
                cx.notify();
                return;
            }
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                if let Some(panel) = &mut self.comments_panel {
                    let field = &mut panel.field;
                    match ks.key.as_str() {
                        "backspace" => field.backspace(),
                        "delete" => field.delete(),
                        "left" => field.move_left(extend),
                        "right" => field.move_right(extend),
                        "home" => field.move_cursor(0, extend),
                        "end" => {
                            let len = field.text.len();
                            field.move_cursor(len, extend);
                        }
                        _ => unreachable!(),
                    }
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = ordinary_key_text(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.platform,
            ks.modifiers.alt,
            ev.prefer_character_input,
        ) && let Some(panel) = &mut self.comments_panel
        {
            panel.field.insert(&text);
            cx.notify();
        }
    }

    // --- Track changes (batch 22) --

    /// Toolbar Track changes (Ctrl+Shift+E): record
    /// edits as tracked changes, or stop recording. A
    /// protected refusal keeps the current state and
    /// says why; an open changes panel re-pins so its
    /// heading never claims the old tracking state.
    fn toggle_track_changes_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let enabled = !self.doc.borrow().track_changes_enabled();
        // Bind the result before matching (Dot PR #39
        // P2): matching on `self.doc.borrow_mut()…`
        // directly keeps that RefMut alive for the whole
        // match, and refreshing an open changes panel in
        // the Ok arm borrows again — a RefCell panic
        // whenever Track Changes is toggled with the
        // panel open.
        let result = self.doc.borrow_mut().set_track_changes(enabled);
        match result {
            Ok(on) => {
                self.status = if on {
                    "Track Changes on — edits are recorded as changes".into()
                } else {
                    "Track Changes off — edits apply directly".into()
                };
                if let Some(panel) = &mut self.changes_panel {
                    panel.refresh(&mut self.doc.borrow_mut());
                }
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
        // An open panel keeps focus, so typing still
        // cannot leak into the document behind it.
        if self.changes_panel.is_some() {
            window.focus(&self.changes_focus, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Open/close the changes panel from its toolbar
    /// button. Opening snapshots the change list and
    /// pins the selection Accept would act on (see
    /// `ChangesPanel`), closes every other panel, and
    /// focuses the panel so typing never leaks into the
    /// document behind it.
    fn toggle_changes_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changes_panel.is_some() {
            self.changes_panel = None;
            self.links_panel = None;
            window.focus(&self.focus, cx);
            cx.notify();
        } else {
            self.open_changes_panel(window, cx);
        }
    }

    fn open_changes_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_menu = None;
        self.table_menu = false;
        self.table_hover = None;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        if self.changes_panel.is_none() {
            self.changes_panel = Some(ChangesPanel::capture(&mut self.doc.borrow_mut()));
        }
        window.focus(&self.changes_focus, cx);
        cx.notify();
    }

    fn close_changes_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changes_panel = None;
        self.links_panel = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Whether the open panel still describes the exact
    /// document / revision / selection it snapshot. A
    /// stale apply refuses with the reason in the
    /// status bar and changes nothing.
    fn changes_pin_current(&mut self) -> bool {
        let current = self
            .changes_panel
            .as_ref()
            .is_some_and(|panel| panel.is_current(&self.doc.borrow()));
        if !current && self.changes_panel.is_some() {
            self.status =
                "Changes changed since the panel opened — close and reopen the Changes panel"
                    .into();
        }
        current
    }

    /// Previous/Next change navigation from the panel:
    /// the selection move is the panel's own doing, so
    /// the panel re-pins to it (a following Accept
    /// resolves that change) instead of going stale.
    /// Label of the panel row the navigated target
    /// names, when one is armed (Dot PR #39 P2): two
    /// style revisions at the document start share an
    /// anchor, so the status bar names the revision
    /// Accept would resolve instead of only saying it
    /// moved.
    fn changes_target_label(&self) -> Option<String> {
        let panel = self.changes_panel.as_ref()?;
        panel
            .target
            .and_then(|index| panel.entries.get(index))
            .map(change_entry_label)
    }

    fn change_navigate_click(&mut self, forward: bool) {
        if !self.changes_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().navigate_change(forward);
        match result {
            Ok(true) => {
                if let Some(panel) = &mut self.changes_panel {
                    panel.refresh(&mut self.doc.borrow_mut());
                }
                let direction = if forward { "Next" } else { "Previous" };
                self.status = match self.changes_target_label() {
                    Some(label) => format!("{direction} tracked change — {label}"),
                    None => format!("{direction} tracked change"),
                };
                self.scroll_to_caret();
            }
            Ok(false) => {
                let any = self
                    .changes_panel
                    .as_ref()
                    .is_some_and(|panel| !panel.entries.is_empty());
                self.status = if any {
                    "Already at the only tracked change in the body".into()
                } else {
                    "No tracked changes in the body to move to".into()
                };
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
    }

    /// Accept/Reject from the panel: this change (and
    /// move to the next, like Word) or all of them. A
    /// move-only outcome says so — nothing was resolved
    /// yet — and re-pins either way, because the
    /// selection the panel pinned has moved.
    fn change_resolve_click(&mut self, accept: bool, all: bool) {
        if !self.changes_pin_current() {
            return;
        }
        let verb = if accept { "accepted" } else { "rejected" };
        let result = {
            let mut doc = self.doc.borrow_mut();
            if all {
                doc.resolve_all_changes(accept)
            } else {
                doc.resolve_change(accept, true)
            }
        };
        match result {
            Ok(TrackedResolve::Resolved) => {
                if let Some(panel) = &mut self.changes_panel {
                    panel.refresh(&mut self.doc.borrow_mut());
                }
                let remaining = self
                    .changes_panel
                    .as_ref()
                    .map(|panel| panel.entries.len())
                    .unwrap_or(0);
                self.status = if all {
                    format!("All tracked changes {verb}")
                } else if remaining == 0 {
                    format!("Change {verb} — none left in the body")
                } else if let Some(label) = self.changes_target_label() {
                    format!(
                        "Change {verb} — next change selected: {label} ({remaining} left in the body)"
                    )
                } else {
                    format!("Change {verb} — next change selected ({remaining} left in the body)")
                };
                self.scroll_to_caret();
            }
            Ok(TrackedResolve::MovedToChange) => {
                if let Some(panel) = &mut self.changes_panel {
                    panel.refresh(&mut self.doc.borrow_mut());
                }
                let target = self
                    .changes_target_label()
                    .map(|label| format!(" ({label})"))
                    .unwrap_or_default();
                self.status = format!(
                    "Moved to the next tracked change{target} — {} again to {} it",
                    if accept { "Accept" } else { "Reject" },
                    if accept { "accept" } else { "reject" }
                );
                self.scroll_to_caret();
            }
            Ok(TrackedResolve::NoChange) => {
                self.status = if all {
                    "No tracked changes to resolve".into()
                } else {
                    "No tracked change at the selection".into()
                };
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
    }

    /// Keys while the changes panel holds focus.
    /// Everything is consumed here (the caller stops
    /// propagation) so typing can never leak into the
    /// document; Esc closes back to the page, and the
    /// global Save/undo chords behave as in the
    /// comments panel (an undo makes the pin stale,
    /// which the heading then says).
    fn changes_panel_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        if cmd_mod {
            match ks.key.as_str() {
                "s" if extend => self.save_as_dialog(cx),
                "s" => self.save(cx),
                // Track Changes itself acts with the panel
                // open (re-pinned), as the document handler
                // already allows; the panel holding focus
                // must not swallow its chord (Dot PR #39).
                "e" if extend && !ks.modifiers.alt => self.toggle_track_changes_click(window, cx),
                "z" | "y" => {
                    let redo = ks.key == "y" || extend;
                    let _ = if redo {
                        self.doc.borrow_mut().redo()
                    } else {
                        self.doc.borrow_mut().undo()
                    };
                    self.scroll_to_caret();
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        if ks.key == "escape" {
            self.close_changes_panel(window, cx);
            return;
        }
        cx.notify();
    }

    // --- Hyperlinks, bookmarks, TOC (batch 23) ---

    /// Open/close the links panel from its toolbar
    /// buttons: the same mode again closes it, another
    /// mode switches to a fresh snapshot of that mode.
    fn toggle_links_panel(&mut self, mode: LinksMode, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .links_panel
            .as_ref()
            .is_some_and(|panel| panel.mode == mode)
        {
            self.close_links_panel(window, cx);
        } else {
            self.open_links_panel(mode, window, cx);
        }
    }

    /// Open the links panel in `mode`, closing every
    /// other panel and focusing its field so typing
    /// edits the panel, never the document. Already
    /// open in that mode with a current pin (Ctrl+K
    /// again), it only refocuses — typed field text is
    /// never erased by reopening.
    fn open_links_panel(&mut self, mode: LinksMode, window: &mut Window, cx: &mut Context<Self>) {
        let already = self
            .links_panel
            .as_ref()
            .is_some_and(|panel| panel.mode == mode && panel.is_current(&self.doc.borrow()));
        if !already {
            self.font_menu = None;
            self.table_menu = false;
            self.table_hover = None;
            self.proofing_menu = false;
            self.suggestions_menu = false;
            self.picture_panel = None;
            self.page_setup_panel = None;
            self.comments_panel = None;
            self.changes_panel = None;
            self.links_panel = Some(LinksPanel::capture(&mut self.doc.borrow_mut(), mode));
        }
        window.focus(&self.links_focus, cx);
        cx.notify();
    }

    fn close_links_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links_panel = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Whether the open panel still describes the exact
    /// document / revision / selection it snapshot. A
    /// stale apply refuses with the reason in the
    /// status bar and changes nothing.
    fn links_pin_current(&mut self) -> bool {
        let current = self
            .links_panel
            .as_ref()
            .is_some_and(|panel| panel.is_current(&self.doc.borrow()));
        if !current && self.links_panel.is_some() {
            self.status =
                "Links changed since the panel opened — close and reopen the panel".into();
        }
        current
    }

    /// Bookkeep one links apply: success re-pins the
    /// panel to the new revision/selection and says
    /// what happened; a refusal (protected document,
    /// invalid name/address) keeps the panel open with
    /// the reason. Typed fields the apply did not
    /// consume survive (`preserve_*`).
    fn apply_links(
        &mut self,
        result: Result<String, String>,
        preserve_text: bool,
        preserve_address: bool,
        preserve_name: bool,
    ) {
        match result {
            Ok(status) => {
                self.status = status;
                if let Some(panel) = &mut self.links_panel {
                    panel.refresh(
                        &mut self.doc.borrow_mut(),
                        preserve_text,
                        preserve_address,
                        preserve_name,
                    );
                }
                self.scroll_to_caret();
            }
            Err(e) => self.status = e,
        }
        self.caret_on.set(true);
    }

    /// Apply link: the address field, or a place in
    /// this document when a target row was clicked.
    /// The display-text field rides along either way,
    /// literally — its leading/trailing spaces are
    /// never trimmed (Dot PR #40 P2), so an unedited
    /// prefill that includes the selection's spaces
    /// stays the bridge's same-address no-op and spaces
    /// the user added are an edit; only an empty field
    /// means keep-the-selection. The engine's kept-text
    /// warning becomes the status instead of a success
    /// claim.
    fn link_apply_click(&mut self, place: Option<LinkDestination>) {
        if !self.links_pin_current() {
            return;
        }
        let (text, address) = self
            .links_panel
            .as_ref()
            .map(|panel| (panel.text.text.clone(), panel.address.text.clone()))
            .unwrap_or_default();
        let destination = match place {
            Some(destination) => destination,
            None => {
                if address.trim().is_empty() {
                    self.status =
                        "Type a link address, or pick a place in this document below".into();
                    return;
                }
                LinkDestination::Url(address)
            }
        };
        let label = match &destination {
            LinkDestination::Url(url) => url.trim().to_string(),
            LinkDestination::Top => "the top of the document".into(),
            LinkDestination::Bookmark(name) => format!("bookmark {name}"),
            LinkDestination::Heading(_) => "the heading".into(),
        };
        let result = self
            .doc
            .borrow_mut()
            .insert_link(&destination, (!text.is_empty()).then_some(text.as_str()))
            .map(|warning| match warning {
                Some(warning) => warning,
                None => format!("Linked to {label}"),
            });
        self.apply_links(result, false, false, true);
    }

    fn link_remove_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().remove_link().map(|removed| {
            if removed {
                "Link removed — text kept".to_string()
            } else {
                "No link at the selection to remove".to_string()
            }
        });
        self.apply_links(result, false, false, true);
    }

    fn bookmark_add_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let name = self
            .links_panel
            .as_ref()
            .map(|panel| panel.name.text.trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            self.status = "Type a bookmark name first".into();
            return;
        }
        let existed = self
            .links_panel
            .as_ref()
            .is_some_and(|panel| panel.targets.bookmarks.contains(&name));
        let result = self.doc.borrow_mut().add_bookmark(&name).map(|changed| {
            if !changed {
                format!("Bookmark {name} already covers the selection")
            } else if existed {
                format!("Bookmark {name} moved to the selection")
            } else {
                format!("Bookmark {name} added")
            }
        });
        // The name was consumed; the field clears for
        // the next bookmark.
        self.apply_links(result, true, true, false);
    }

    fn bookmark_goto_click(&mut self, name: &str) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().goto_bookmark(name).map(|moved| {
            if moved {
                format!("Jumped to bookmark {name} — its text is selected")
            } else {
                format!("Already at bookmark {name}")
            }
        });
        self.apply_links(result, true, true, true);
    }

    fn bookmark_delete_click(&mut self, name: &str) {
        if !self.links_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .delete_bookmark(name)
            .map(|()| format!("Bookmark {name} deleted — text kept"));
        self.apply_links(result, true, true, true);
    }

    fn toc_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let levels = self
            .links_panel
            .as_ref()
            .map(|panel| panel.levels)
            .unwrap_or(3);
        let result = self.doc.borrow_mut().insert_toc(levels).map(|replaced| {
            if replaced {
                format!("Table of contents replaced (levels 1–{levels})")
            } else {
                format!("Table of contents inserted (levels 1–{levels})")
            }
        });
        self.apply_links(result, true, true, true);
    }

    fn toc_update_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().update_toc().map(|updated| {
            if updated {
                "Table of contents updated".to_string()
            } else {
                "No table of contents to update".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    fn toc_remove_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().remove_toc().map(|removed| {
            if removed {
                "Table of contents removed".to_string()
            } else {
                "No table of contents to remove".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    /// Insert caption (batch 24): the chosen label
    /// (or the custom-label field's text, literally —
    /// the bridge refuses what the engine would
    /// silently rewrite), the caption text field, and
    /// the position / exclude-label / format / chapter
    /// choices. The status is the inserted caption
    /// with its number, read back from the document.
    /// The caption text was consumed and clears; the
    /// custom label survives for the next caption.
    fn caption_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let options = CaptionOptions {
            label: if panel.caption_custom_label {
                panel.name.text.clone()
            } else {
                panel.caption_label.clone()
            },
            text: panel.text.text.clone(),
            above: panel.caption_above,
            exclude_label: panel.caption_exclude_label,
            format: panel.caption_format,
            chapter: (panel.caption_chapter > 0).then_some(panel.caption_chapter),
            separator: panel.caption_separator.clone(),
        };
        if options.label.trim().is_empty() {
            self.status = "Type a caption label, or pick Figure, Table, or Equation".into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .insert_caption(&options)
            .map(|caption| format!("Caption inserted: {caption}"));
        self.apply_links(result, false, true, true);
    }

    /// Insert cross-reference (batch 24) to the picked
    /// target row, showing the chosen text / page /
    /// label-and-number. The status is the field's
    /// result text; a duplicated or prefix-shadowed
    /// target is the bridge's refusal, unchanged.
    fn xref_insert_click(&mut self, target: &str) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let kind = panel.xref_kind.clone();
        let show = panel.xref_show;
        let result = self
            .doc
            .borrow_mut()
            .insert_cross_reference(&kind, target, show)
            .map(|inserted| format!("Cross-reference inserted: {inserted}"));
        self.apply_links(result, true, true, true);
    }

    /// Insert a table of figures (batch 25): the chosen
    /// label (or the custom-label field's text,
    /// literally — the bridge refuses what the engine
    /// would silently rewrite) and the include-label /
    /// page-number / right-align / leader choices. The
    /// status names the label, and says when no caption
    /// carries it yet, so an empty table is never
    /// dressed as a populated one.
    fn figures_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let options = FiguresOptions {
            label: if panel.figures_custom_label {
                panel.name.text.clone()
            } else {
                panel.figures_label.clone()
            },
            include_label: panel.figures_include_label,
            page_numbers: panel.figures_page_numbers,
            right_align: panel.figures_right_align,
            leader: panel.figures_leader,
        };
        if options.label.trim().is_empty() {
            self.status = "Type a caption label, or pick Figure, Table, or Equation".into();
            return;
        }
        // The engine matches a caption label by its SEQ
        // identifier, case-insensitively with whitespace
        // joined, so the empty-table warning compares
        // the same way.
        let normalize = |label: &str| {
            label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        let has_captions = panel
            .caption_labels
            .iter()
            .any(|label| normalize(label) == normalize(&options.label));
        let label = options.label.trim().to_string();
        let result = self.doc.borrow_mut().insert_figures(&options).map(|()| {
            if has_captions {
                format!("Table of figures inserted ({label})")
            } else {
                format!(
                    "Table of figures inserted ({label}) — no {label} captions yet, so it is empty"
                )
            }
        });
        self.apply_links(result, true, true, true);
    }

    fn figures_update_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().update_figures().map(|updated| {
            if updated {
                "Table of figures updated".to_string()
            } else {
                "No table of figures to update".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    /// Mark an index entry (batch 25): the entry,
    /// subentry, and cross-reference fields, the chosen
    /// page-range bookmark, bold/italic page number,
    /// and Mark All. The status is the mark count read
    /// back from the engine — zero is said, not dressed
    /// as a mark. The fields survive for the next mark,
    /// as Word's dialog stays open.
    fn index_mark_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let options = IndexEntryOptions {
            entry: panel.text.text.clone(),
            subentry: panel.address.text.clone(),
            cross_reference: panel.name.text.clone(),
            bookmark: panel.index_bookmark.clone(),
            bold: panel.index_bold,
            italic: panel.index_italic,
            all: panel.index_all,
        };
        if options.entry.trim().is_empty() {
            self.status = "Type an index entry, or select the text to mark".into();
            return;
        }
        let entry = options.entry.trim().to_string();
        let all = options.all;
        let result = self
            .doc
            .borrow_mut()
            .mark_index_entry(&options)
            .map(|marked| {
                if all {
                    if marked == 0 {
                        format!("Marked 0 paragraphs for {entry} — no unmarked match found")
                    } else {
                        format!(
                            "Index entry marked in {marked} paragraph{}: {entry}",
                            if marked == 1 { "" } else { "s" }
                        )
                    }
                } else {
                    format!("Index entry marked: {entry}")
                }
            });
        self.apply_links(result, true, true, true);
    }

    /// Insert the index, or re-set the standing index's
    /// settings (batch 25). The status says which, and
    /// when no entry is marked yet, so an empty index
    /// is never dressed as a populated one.
    fn index_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let options = IndexOptions {
            kind: panel.index_kind,
            columns: panel.index_columns,
            right_align: panel.index_right_align,
            leader: panel.index_leader,
            headings: panel.index_headings,
        };
        let marked = panel.index_state.marked;
        let result = self.doc.borrow_mut().insert_index(&options).map(|present| {
            if present {
                "Index settings updated".to_string()
            } else if marked == 0 {
                "Index inserted — no marked entries yet, so it is empty".to_string()
            } else {
                format!(
                    "Index inserted ({marked} marked entr{})",
                    if marked == 1 { "y" } else { "ies" }
                )
            }
        });
        self.apply_links(result, true, true, true);
    }

    fn index_update_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().update_index().map(|updated| {
            if updated {
                "Index updated".to_string()
            } else {
                "No index to update".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    /// Mark a citation for the table of authorities
    /// (batch 27): the entry field, prefilled from the
    /// selection. The status is the entry's mark count
    /// read back from the document, and says when a
    /// standing table needs Update to list the new
    /// mark — marking rebuilds nothing. The field
    /// survives for the next mark, as Word's dialog
    /// stays open.
    fn authority_mark_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let entry = panel.text.text.trim().to_string();
        if entry.is_empty() {
            self.status = "Type the citation to mark, or select it first".into();
            return;
        }
        let present = panel.auth_state.present;
        let result = self
            .doc
            .borrow_mut()
            .mark_authority_citation(&entry)
            .map(|count| {
                let marked = if count > 1 {
                    format!("Citation marked: {entry} ({count} marks)")
                } else {
                    format!("Citation marked: {entry}")
                };
                if present > 0 {
                    format!("{marked} — Update table to list it")
                } else {
                    marked
                }
            });
        self.apply_links(result, true, true, true);
    }

    /// Insert a table of authorities at the caret
    /// (batch 27). The status says when no citation is
    /// marked yet, so an empty table is never dressed
    /// as a populated one, and counts a table that
    /// already stood — inserting adds another.
    fn authorities_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let marked = panel.auth_state.marked;
        let result = self.doc.borrow_mut().insert_authorities().map(|present| {
            if present > 0 {
                format!(
                    "Table of authorities inserted — {present} already stood, now {}",
                    present + 1
                )
            } else if marked == 0 {
                "Table of authorities inserted — no marked citations yet, so it is empty"
                    .to_string()
            } else {
                format!(
                    "Table of authorities inserted ({marked} marked citation{})",
                    if marked == 1 { "" } else { "s" }
                )
            }
        });
        self.apply_links(result, true, true, true);
    }

    fn authorities_update_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().update_authorities().map(|updated| {
            if updated {
                "Table of authorities updated".to_string()
            } else {
                "No table of authorities to update".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    /// Insert the field as a new equation at the
    /// caret (batch 28), replacing the selection as
    /// Word does. The status is the equation's linear
    /// text and form read back from the document, so
    /// what the parser built — not what was typed —
    /// is what stands claimed. The field survives for
    /// the next insert, as Word's dialog stays open.
    fn equation_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let input = panel.text.text.clone();
        let format = panel.eq_format;
        let display = panel.eq_display;
        if input.trim().is_empty() {
            self.status = "Type an equation first — for example x=(−b±√(b^2−4ac))/2a".into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .insert_equation(&input, format, display)
            .map(|at| {
                format!(
                    "Equation inserted: {} ({})",
                    at.linear,
                    if at.display { "display" } else { "inline" }
                )
            });
        self.apply_links(result, true, true, true);
    }

    /// Insert a built-in equation row (batch 28) at
    /// the caret, replacing the selection, with the
    /// panel's display choice.
    fn equation_builtin_click(&mut self, id: &str) {
        if !self.links_pin_current() {
            return;
        }
        let display = self.links_panel.as_ref().and_then(|panel| panel.eq_display);
        let label = EQUATION_BUILTINS
            .iter()
            .find(|(known, _)| *known == id)
            .map(|(_, label)| *label)
            .unwrap_or(id);
        let result = self
            .doc
            .borrow_mut()
            .insert_builtin_equation(id, display)
            .map(|at| {
                format!(
                    "Equation inserted: {label} — {} ({})",
                    at.linear,
                    if at.display { "display" } else { "inline" }
                )
            });
        self.apply_links(result, true, true, true);
    }

    /// Replace the equation at the caret with the
    /// field (batch 28). Enter does this while an
    /// equation stands at the caret, and inserts
    /// otherwise — the panel note says so.
    fn equation_replace_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let input = panel.text.text.clone();
        let format = panel.eq_format;
        if input.trim().is_empty() {
            self.status = "Type the replacement equation first".into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .replace_equation(&input, format)
            .map(|at| format!("Equation replaced: {}", at.linear));
        self.apply_links(result, true, true, true);
    }

    /// Change the at-caret equation to display or
    /// inline (batch 28), whichever it is not.
    fn equation_display_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(at) = self
            .links_panel
            .as_ref()
            .and_then(|panel| panel.eq_state.at_caret.clone())
        else {
            self.status = "No equation at the caret".into();
            return;
        };
        let result = self
            .doc
            .borrow_mut()
            .set_equation_display(!at.display)
            .map(|at| {
                format!(
                    "Equation now {}: {}",
                    if at.display { "display" } else { "inline" },
                    at.linear
                )
            });
        self.apply_links(result, true, true, true);
    }

    /// Add or remove the at-caret equation's number
    /// (batch 28); adding forces display, and the
    /// status says so when it did.
    fn equation_number_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(at) = self
            .links_panel
            .as_ref()
            .and_then(|panel| panel.eq_state.at_caret.clone())
        else {
            self.status = "No equation at the caret".into();
            return;
        };
        let result = self
            .doc
            .borrow_mut()
            .set_equation_numbered(!at.numbered)
            .map(|now| {
                if now.numbered && !at.display {
                    format!("Equation numbered (now display): {}", now.linear)
                } else if now.numbered {
                    format!("Equation numbered: {}", now.linear)
                } else {
                    format!("Equation number removed: {}", now.linear)
                }
            });
        self.apply_links(result, true, true, true);
    }

    /// Convert the at-caret equation between built-up
    /// and linear form (batch 28), in the panel's
    /// input format.
    fn equation_convert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let Some(at) = panel.eq_state.at_caret.clone() else {
            self.status = "No equation at the caret".into();
            return;
        };
        let format = panel.eq_format;
        let result = self
            .doc
            .borrow_mut()
            .convert_equation(!at.linear_form, format)
            .map(|now| {
                format!(
                    "Equation now in {} form: {}",
                    if now.linear_form {
                        "linear"
                    } else {
                        "built-up"
                    },
                    now.linear
                )
            });
        self.apply_links(result, true, true, true);
    }

    /// Bookkeep one mail merge apply (batch 29):
    /// like `apply_links`, but a dialog landing after
    /// the panel closed (or switched mode) only sets
    /// the status — refreshing another mode's panel
    /// would re-pin state the user did not ask to
    /// move, and its stale heading is the honest
    /// signal there.
    fn apply_merge(&mut self, result: Result<String, String>) {
        if self
            .links_panel
            .as_ref()
            .is_some_and(|panel| panel.mode == LinksMode::MailMerge)
        {
            self.apply_links(result, true, true, true);
        } else {
            match result {
                Ok(status) => self.status = status,
                Err(e) => self.status = e,
            }
            self.caret_on.set(true);
        }
    }

    /// Start mail merge as a kind (batch 29): Letters
    /// / Directory / Normal are offered; the other
    /// engine kinds stand reported in the heading
    /// until one of these replaces them.
    fn merge_kind_click(&mut self, kind: MailMergeKind) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().set_mail_merge_kind(kind).map(|kind| {
            if kind == MailMergeKind::Normal {
                "Mail merge: Normal document — choose Letters or Directory to finish".to_string()
            } else {
                format!("Mail merge: {}", kind.label())
            }
        });
        self.apply_merge(result);
    }

    /// Select recipients (batch 29): the file picker,
    /// pinned like the picture picker — a document or
    /// selection that moved while it was open refuses
    /// the landing instead of loading a list against
    /// state the panel no longer describes.
    fn merge_recipients_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.links_pin_current() {
            return;
        }
        let pin = ImagePickerPin::capture(&self.doc.borrow());
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            // GPUI's prompt has no extension filter; the
            // label states the formats and the bridge
            // refuses anything else.
            prompt: Some("Select recipients (.csv, .tsv, .txt, .xlsx, .xlsm, .xls, .ods)".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |shell, cx| {
                    shell.merge_recipients_path(&path, None, &pin);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The recipients landing spot (batch 29): loaded
    /// names its fields and records; a multi-sheet
    /// workbook loads nothing and offers its sheets
    /// in the panel; a refusal keeps the list that
    /// stood.
    fn merge_recipients_path(&mut self, path: &Path, sheet: Option<&str>, pin: &ImagePickerPin) {
        if !pin.is_current(&self.doc.borrow()) {
            self.status = "Recipients not selected: the document or selection changed \
                           while the picker was open — try again"
                .into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .load_mail_merge_recipients(path, sheet);
        match result {
            Ok(MailMergeRecipients::Loaded {
                fields,
                records,
                sheet,
            }) => {
                if let Some(panel) = &mut self.links_panel
                    && panel.mode == LinksMode::MailMerge
                {
                    panel.merge_pending = None;
                    panel.merge_sheets = Vec::new();
                }
                let from = match &sheet {
                    Some(sheet) => format!(" from sheet {sheet}"),
                    None => String::new(),
                };
                self.apply_merge(Ok(format!(
                    "Recipients selected{from}: {records} record{}, fields {}",
                    if records == 1 { "" } else { "s" },
                    fields.join(", ")
                )));
            }
            Ok(MailMergeRecipients::ChooseSheet(sheets)) => {
                if let Some(panel) = &mut self.links_panel
                    && panel.mode == LinksMode::MailMerge
                {
                    panel.merge_pending = Some(path.to_path_buf());
                    panel.merge_sheets = sheets.clone();
                    self.status = format!(
                        "That workbook has {} sheets — pick one below; nothing loaded yet",
                        sheets.len()
                    );
                } else {
                    self.status = format!(
                        "That workbook has sheets ({}) — open Merge and select it again to pick one; nothing loaded",
                        sheets.join(", ")
                    );
                }
                self.caret_on.set(true);
            }
            Err(e) => self.apply_merge(Err(e)),
        }
    }

    /// Pick a sheet of the pending workbook (batch
    /// 29): loads that sheet, or keeps the choice
    /// standing with the refusal as the status.
    fn merge_sheet_click(&mut self, sheet: &str) {
        if !self.links_pin_current() {
            return;
        }
        let Some(path) = self
            .links_panel
            .as_ref()
            .and_then(|panel| panel.merge_pending.clone())
        else {
            self.status = "Select a workbook first".into();
            return;
        };
        let pin = ImagePickerPin::capture(&self.doc.borrow());
        self.merge_recipients_path(&path, Some(sheet), &pin);
    }

    /// Insert the field named in the panel field
    /// (batch 29), or a recipient-field row's field.
    /// The status is what the inserted field shows,
    /// and says when the name is not an exact
    /// recipient field — the heading's unknown list
    /// is the exact check after the insert.
    fn merge_insert_field_click(&mut self, field: Option<&str>) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let field = field
            .map(str::to_string)
            .unwrap_or_else(|| panel.text.text.trim().to_string());
        if field.is_empty() {
            self.status = "Type a merge field name first — for example Name".into();
            return;
        }
        let exact = panel
            .merge_state
            .fields
            .iter()
            .any(|header| header.eq_ignore_ascii_case(&field));
        let has_list = !panel.merge_state.fields.is_empty();
        let result = self.doc.borrow_mut().insert_merge_field(&field).map(|shown| {
            let shown = if shown.is_empty() {
                format!("«{field}» (blank for this record)")
            } else {
                shown
            };
            if has_list && !exact {
                format!(
                    "Merge field inserted: {shown} — not an exact recipient field; check the heading"
                )
            } else {
                format!("Merge field inserted: {shown}")
            }
        });
        self.apply_merge(result);
    }

    fn merge_address_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .insert_address_block()
            .map(|shown| format!("Address block inserted: {}", shown.replace('\n', " / ")));
        self.apply_merge(result);
    }

    fn merge_greeting_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .insert_greeting_line()
            .map(|shown| format!("Greeting line inserted: {shown}"));
        self.apply_merge(result);
    }

    fn merge_rule_click(&mut self, rule: MailMergeRule) {
        if !self.links_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .insert_merge_rule(rule)
            .map(|shown| match rule {
                MailMergeRule::Next => {
                    "Next-record rule inserted — fields after it use the next record".to_string()
                }
                MailMergeRule::MergeRec => {
                    if shown.is_empty() {
                        "Record-number field inserted".to_string()
                    } else {
                        format!("Record-number field inserted: {shown}")
                    }
                }
            });
        self.apply_merge(result);
    }

    /// Preview Results toggle (batch 29).
    fn merge_preview_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let preview = !panel.merge_state.preview;
        let result = self
            .doc
            .borrow_mut()
            .set_mail_merge_preview(preview)
            .map(|state| {
                if state.preview {
                    format!("Previewing record {} of {}", state.record, state.records)
                } else {
                    "Preview off — merge fields show their names".to_string()
                }
            });
        self.apply_merge(result);
    }

    /// Record navigation (batch 29): first / previous
    /// / next / last, clamped by the engine and
    /// reported as the record that stands.
    fn merge_record_click(&mut self, target: usize) {
        if !self.links_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .go_to_mail_merge_record(target)
            .map(|state| format!("Previewing record {} of {}", state.record, state.records));
        self.apply_merge(result);
    }

    /// Find a recipient by the panel field's text
    /// (batch 29) and preview that record.
    fn merge_find_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let text = self
            .links_panel
            .as_ref()
            .map(|panel| panel.text.text.clone())
            .unwrap_or_default();
        if text.trim().is_empty() {
            self.status = "Type text to find in a recipient record first".into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .find_mail_merge_recipient(&text)
            .map(|state| {
                format!(
                    "Found recipient — previewing record {} of {}",
                    state.record, state.records
                )
            });
        self.apply_merge(result);
    }

    /// Check for errors (batch 29): the snapshot's
    /// unknown fields and record count, said plainly.
    /// No document change; the pin still gates it, so
    /// a stale snapshot never passes as current.
    fn merge_check_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let state = &panel.merge_state;
        self.status = if state.fields.is_empty() {
            "Check: no recipients selected yet".to_string()
        } else if state.unknown_fields.is_empty() {
            format!(
                "Check: no errors — every merge field is in the recipient list ({} record{})",
                state.records,
                if state.records == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "Check: merge field{} {} not in the recipient list",
                if state.unknown_fields.len() == 1 {
                    ""
                } else {
                    "s"
                },
                state
                    .unknown_fields
                    .iter()
                    .map(|field| format!("«{field}»"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        self.caret_on.set(true);
    }

    /// Finish & Merge to a file (batch 29): the save
    /// picker, pinned like the recipients picker. The
    /// merged document is a new `.docx`; the template
    /// stands, and its own file is refused by the
    /// bridge.
    fn merge_finish_dialog(&mut self, current_only: bool, cx: &mut Context<Self>) {
        if !self.links_pin_current() {
            return;
        }
        let pin = ImagePickerPin::capture(&self.doc.borrow());
        let suggested = {
            let d = self.doc.borrow();
            let stem = d
                .name
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .filter(|stem| !stem.is_empty())
                .unwrap_or("untitled");
            format!("{stem}-merged.docx")
        };
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.merge_finish_path(&path, current_only, &pin);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn merge_finish_path(&mut self, path: &Path, current_only: bool, pin: &ImagePickerPin) {
        if !pin.is_current(&self.doc.borrow()) {
            self.status = "Nothing merged: the document or selection changed \
                           while the picker was open — try again"
                .into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .finish_mail_merge(path, current_only)
            .map(|records| {
                if records == 0 {
                    format!(
                        "Merged 0 records to {} — every record was skipped; the file holds an empty document",
                        path.display()
                    )
                } else {
                    format!(
                        "Merged {records} record{} to {} — this template stands as it was",
                        if records == 1 { "" } else { "s" },
                        path.display()
                    )
                }
            });
        self.apply_merge(result);
    }

    /// Bookkeep one print apply (batch 30): like
    /// `apply_merge`, a dialog landing after the
    /// panel closed (or switched mode) only sets the
    /// status.
    fn apply_print(&mut self, result: Result<String, String>) {
        if self
            .links_panel
            .as_ref()
            .is_some_and(|panel| panel.mode == LinksMode::Print)
        {
            self.apply_links(result, true, true, true);
        } else {
            match result {
                Ok(status) => self.status = status,
                Err(e) => self.status = e,
            }
            self.caret_on.set(true);
        }
    }

    /// Print settings are panel-local until the job
    /// runs (batch 30): range, parity, copies,
    /// collation, imposition, and paper clicks move
    /// no document state. They still refuse on a
    /// stale pin, like every panel control — the
    /// heading describes a document that moved, and
    /// settings chosen against it would print
    /// against another.
    fn print_range_click(&mut self, range: PrintRange) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel {
            panel.print_settings.range = range;
        }
    }

    fn print_parity_click(&mut self, parity: PrintParity) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel {
            panel.print_settings.parity = parity;
        }
    }

    fn print_per_sheet_click(&mut self, per_sheet: PagesPerSheet) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel {
            panel.print_settings.pages_per_sheet = per_sheet;
        }
    }

    /// Copies stepper (batch 30): bounded 1–999 in
    /// the panel, refused outside it in the bridge —
    /// never clamped into a different job.
    fn print_copies_click(&mut self, delta: i32) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel {
            let copies = panel.print_settings.copies as i32 + delta;
            panel.print_settings.copies = copies.clamp(1, 999) as u32;
        }
    }

    fn print_collate_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel {
            panel.print_settings.collate = !panel.print_settings.collate;
        }
    }

    /// Paper cycles document size → each standard
    /// paper → document size (batch 30): one row,
    /// every engine paper reachable, the label
    /// always naming what stands.
    fn print_paper_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel {
            panel.print_settings.paper = match &panel.print_settings.paper {
                None => Some(PRINT_PAPERS[0].to_string()),
                Some(current) => PRINT_PAPERS
                    .iter()
                    .position(|paper| paper == current)
                    .and_then(|index| PRINT_PAPERS.get(index + 1))
                    .map(|paper| paper.to_string()),
            };
        }
    }

    /// Print Markup toggle (batch 30): the session
    /// preference through the bridge, and this job's
    /// choice with it — later exports and jobs start
    /// from it, as in Word. It acts on the session,
    /// so a stale panel refuses like any apply.
    fn print_markup_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let want = !panel.print_settings.markup;
        let result = self.doc.borrow_mut().set_print_markup(want).map(|now| {
            if now {
                "Print Markup on — comments and tracked changes print".to_string()
            } else {
                "Print Markup off — comments and tracked changes do not print".to_string()
            }
        });
        let applied = result.is_ok();
        self.apply_print(result);
        if applied && let Some(panel) = &mut self.links_panel {
            panel.print_settings.markup = want;
        }
    }

    /// Print to PDF (batch 30): the save picker,
    /// pinned like the merge finish picker. The
    /// custom range field is read at click time, so
    /// what the field shows is what the job asks
    /// for; the suggested name says print, and the
    /// document stands exactly as it was.
    fn print_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.links_pin_current() {
            return;
        }
        let pin = ImagePickerPin::capture(&self.doc.borrow());
        // Settings as they stand at the click: a
        // change while the picker is open does not
        // silently become this job.
        let Some(panel) = &self.links_panel else {
            return;
        };
        let mut settings = panel.print_settings.clone();
        settings.pages = panel.text.text.clone();
        let suggested = {
            let d = self.doc.borrow();
            let stem = d
                .name
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .filter(|stem| !stem.is_empty())
                .unwrap_or("untitled");
            format!("{stem}-print.pdf")
        };
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.print_path(&path, &pin, &settings);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn print_path(&mut self, path: &Path, pin: &ImagePickerPin, settings: &PrintSettings) {
        if !pin.is_current(&self.doc.borrow()) {
            self.status = "Nothing printed: the document or selection changed \
                           while the picker was open — try again"
                .into();
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .print_to_pdf(settings, path)
            .map(|outcome| {
                format!(
                    "Printed {} page{} × {} cop{} to {} ({} bytes) — the document stands as it was",
                    outcome.chosen,
                    if outcome.chosen == 1 { "" } else { "s" },
                    outcome.copies,
                    if outcome.copies == 1 { "y" } else { "ies" },
                    path.display(),
                    outcome.bytes,
                )
            });
        self.apply_print(result);
    }

    /// Whether a fields action may run (batch 31):
    /// with the panel open its pin must be current,
    /// like every panel control; from a document
    /// shortcut (F9, Alt+F9, Shift+F9, Alt+F1) there
    /// is no snapshot to go stale.
    fn fields_pin_ok(&mut self) -> bool {
        self.links_panel.is_none() || self.links_pin_current()
    }

    /// Insert a field (batch 31): one of the panel's
    /// kinds, or the typed code when `kind` is `None`
    /// — replacing the selection, result computed by
    /// the engine. Refresh re-prefills the code
    /// field from the field now at the caret, so it
    /// always names what stands.
    fn field_insert_click(&mut self, kind: Option<FieldKind>) {
        if !self.fields_pin_ok() {
            return;
        }
        let result = match kind {
            Some(kind) => self
                .doc
                .borrow_mut()
                .insert_field(kind)
                .map(|instr| format!("Inserted {{ {instr} }} field")),
            None => {
                let code = self
                    .links_panel
                    .as_ref()
                    .map(|panel| panel.text.text.clone())
                    .unwrap_or_default();
                self.doc
                    .borrow_mut()
                    .insert_field_code(&code)
                    .map(|instr| format!("Inserted {{ {instr} }} field"))
            }
        };
        self.apply_links(result, false, true, true);
    }

    /// Re-code the selected field from the code field
    /// (batch 31; Enter in the fields panel when a
    /// field is selected, as Replace is in equations).
    fn field_set_code_click(&mut self) {
        if !self.fields_pin_ok() {
            return;
        }
        let code = self
            .links_panel
            .as_ref()
            .map(|panel| panel.text.text.clone())
            .unwrap_or_default();
        let result = self
            .doc
            .borrow_mut()
            .set_field_code(&code)
            .map(|instr| format!("Field code set to {{ {instr} }} — result updated"));
        self.apply_links(result, false, true, true);
    }

    /// Toggle the selected fields' code view (batch
    /// 31, Shift+F9) or every field's (Alt+F9): the
    /// status says which, never one dressed as the
    /// other.
    fn field_toggle_code_click(&mut self) {
        if !self.fields_pin_ok() {
            return;
        }
        let result = self.doc.borrow_mut().toggle_selected_field_code().map(|n| {
            format!(
                "Toggled code view for {n} selected field{} (Shift+F9)",
                if n == 1 { "" } else { "s" }
            )
        });
        self.apply_links(result, true, true, true);
    }

    fn field_codes_click(&mut self) {
        if !self.fields_pin_ok() {
            return;
        }
        let want = !self.doc.borrow_mut().fields_state().field_codes;
        let result = self.doc.borrow_mut().set_field_codes(want).map(|now| {
            if now {
                "Field codes shown (Alt+F9)".to_string()
            } else {
                "Field results shown (Alt+F9)".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    /// Lock the selected fields, or unlock them when
    /// every one already stands locked (batch 31):
    /// the button label names the direction, and the
    /// status reports the count the engine acted on.
    fn field_lock_click(&mut self) {
        if !self.fields_pin_ok() {
            return;
        }
        let selected = self.doc.borrow_mut().fields_state().selected;
        let locked = !selected.is_empty() && selected.iter().all(|field| field.locked);
        let result = self
            .doc
            .borrow_mut()
            .set_selected_fields_locked(!locked)
            .map(|n| {
                format!(
                    "{} {n} field{} — {}",
                    if locked { "Unlocked" } else { "Locked" },
                    if n == 1 { "" } else { "s" },
                    if locked {
                        "updates refresh the result again"
                    } else {
                        "updates keep the result as it stands"
                    },
                )
            });
        self.apply_links(result, true, true, true);
    }

    /// Unlink the selected fields to plain text
    /// (batch 31, Ctrl+Shift+F9 in Word; the panel
    /// button here): undo brings the field back, and
    /// the status says so instead of implying the
    /// text was always plain.
    fn field_unlink_click(&mut self) {
        if !self.fields_pin_ok() {
            return;
        }
        let result = self.doc.borrow_mut().unlink_selected_fields().map(|n| {
            format!(
                "Unlinked {n} field{} to plain text — Undo restores the field",
                if n == 1 { "" } else { "s" }
            )
        });
        self.apply_links(result, true, true, true);
    }

    /// Walk to the previous/next field (batch 31,
    /// Alt+Shift+F1 / Alt+F1): pure navigation, the
    /// panel re-pins on the field landed on and its
    /// code pre-fills the field.
    fn field_go_click(&mut self, forward: bool) {
        if !self.fields_pin_ok() {
            return;
        }
        let result = self.doc.borrow_mut().go_to_field(forward).map(|field| {
            format!(
                "{} field: {{ {} }}",
                if forward { "Next" } else { "Previous" },
                field.instr
            )
        });
        self.apply_links(result, false, true, true);
    }

    /// Save the source form (batch 26): a new source,
    /// or the source being edited — built on its
    /// snapshot entry, so fields the form does not show
    /// survive exactly, and an imported type the panel
    /// does not offer stands until a type is picked.
    /// The form clears on success, ready for the next
    /// source; a refusal keeps it with the reason.
    fn source_save_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let editing = panel.src_editing.clone();
        let mut options = match &editing {
            Some(tag) => panel
                .bib_state
                .sources
                .iter()
                .find(|entry| &entry.tag == tag)
                .map(|entry| entry.options())
                .unwrap_or_default(),
            None => SourceOptions::default(),
        };
        if let Some(kind) = panel.src_kind {
            options.kind = kind.value().to_string();
        }
        options.author = panel.src_author.text.clone();
        options.title = panel.src_title.text.clone();
        options.year = panel.src_year.text.clone();
        options.publisher = panel.src_publisher.text.clone();
        options.journal = panel.src_journal.text.clone();
        options.url = panel.src_url.text.clone();
        if options.author.trim().is_empty()
            && options.corporate.trim().is_empty()
            && options.title.trim().is_empty()
        {
            self.status = "Type a source author or title first".into();
            return;
        }
        let result = self.doc.borrow_mut().save_source(&options).map(|tag| {
            if editing.is_some() {
                format!("Source {tag} saved — citations and bibliography refreshed")
            } else {
                format!("Source added ({tag})")
            }
        });
        let saved = result.is_ok();
        self.apply_links(result, true, true, true);
        if saved && let Some(panel) = &mut self.links_panel {
            panel.clear_source_form();
        }
    }

    /// Load a source row into the form for editing
    /// (batch 26). No document change: the pin stands,
    /// and Save is what applies.
    fn source_edit_click(&mut self, index: usize) {
        if !self.links_pin_current() {
            return;
        }
        if let Some(panel) = &mut self.links_panel
            && let Some(entry) = panel.bib_state.sources.get(index).cloned()
        {
            panel.src_editing = Some(entry.tag.clone());
            panel.src_kind = SourceKind::from_value(&entry.kind);
            panel.src_author = TextField::new(entry.author.clone());
            panel.src_title = TextField::new(entry.title.clone());
            panel.src_year = TextField::new(entry.year.clone());
            panel.src_publisher = TextField::new(entry.publisher.clone());
            panel.src_journal = TextField::new(entry.journal.clone());
            panel.src_url = TextField::new(entry.url.clone());
            panel.field = LinksField::SrcAuthor;
            self.status = format!("Editing source {}", entry.tag);
        }
    }

    fn source_new_click(&mut self) {
        if let Some(panel) = &mut self.links_panel {
            panel.clear_source_form();
        }
        self.status = "New source — type an author and title, then Save source".into();
    }

    /// Remove a source row (batch 26). A cited source
    /// is the bridge's refusal, unchanged; removing the
    /// source the form was editing clears the form.
    fn source_remove_click(&mut self, tag: &str) {
        if !self.links_pin_current() {
            return;
        }
        let tag = tag.to_string();
        let result = self.doc.borrow_mut().remove_source(&tag).map(|removed| {
            if removed == 0 {
                format!("No source {tag} to remove")
            } else if removed == 1 {
                format!("Source {tag} removed")
            } else {
                format!("{removed} sources with tag {tag} removed")
            }
        });
        let removed = result.is_ok();
        self.apply_links(result, true, true, true);
        if removed
            && let Some(panel) = &mut self.links_panel
            && panel.src_editing.as_deref() == Some(tag.as_str())
        {
            panel.clear_source_form();
        }
    }

    /// Insert a citation to a source row at the caret
    /// (batch 26), with the pages field. As in Word it
    /// replaces the selection; the status is the
    /// citation text as it stands.
    fn source_cite_click(&mut self, tag: &str) {
        if !self.links_pin_current() {
            return;
        }
        let pages = self
            .links_panel
            .as_ref()
            .map(|panel| panel.cite_pages.text.clone())
            .unwrap_or_default();
        let result = self
            .doc
            .borrow_mut()
            .insert_citation(tag, &pages)
            .map(|inserted| format!("Citation inserted: {inserted}"));
        self.apply_links(result, true, true, true);
    }

    /// Give the document a citation style (batch 26):
    /// citations and bibliography entries refresh in
    /// the new style, or the refusal says why not.
    fn citation_style_click(&mut self, style: CitationStyle) {
        if !self.links_pin_current() {
            return;
        }
        let result = self
            .doc
            .borrow_mut()
            .set_citation_style(style)
            .map(|changed| {
                if changed {
                    format!("Citation style: {}", style.name())
                } else {
                    format!("Citation style already {}", style.name())
                }
            });
        self.apply_links(result, true, true, true);
    }

    /// Insert a bibliography at the caret (batch 26).
    /// The status says when it stands empty, lists
    /// every source because none is cited yet, or adds
    /// another beside one that stands — never dressing
    /// any of those as a plain populated list.
    fn bibliography_insert_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let Some(panel) = &self.links_panel else {
            return;
        };
        let title = panel.bib_title.text.clone();
        let sources = panel.bib_state.sources.len();
        let cited = panel
            .bib_state
            .sources
            .iter()
            .filter(|s| s.citations > 0)
            .count();
        let result = self
            .doc
            .borrow_mut()
            .insert_bibliography(&title)
            .map(|present| {
                if present > 0 {
                    format!(
                        "Bibliography inserted — {present} already stood, now {}",
                        present + 1
                    )
                } else if sources == 0 {
                    "Bibliography inserted — no sources yet, so it is empty".to_string()
                } else if cited == 0 {
                    format!(
                        "Bibliography inserted — lists all {sources} source{}, none cited yet",
                        if sources == 1 { "" } else { "s" }
                    )
                } else {
                    format!(
                        "Bibliography inserted ({cited} cited source{})",
                        if cited == 1 { "" } else { "s" }
                    )
                }
            });
        self.apply_links(result, true, true, true);
    }

    fn bibliography_update_click(&mut self) {
        if !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().update_bibliography().map(|updated| {
            if updated {
                "Bibliography updated — entries and citations refreshed".to_string()
            } else {
                "No bibliography to update".to_string()
            }
        });
        self.apply_links(result, true, true, true);
    }

    /// Update the document's fields (batch 24): caption
    /// numbers, cross-reference results, TOC entries —
    /// Word's Ctrl+A, F9, from either mode. Generated
    /// lists (table of figures, index) keep their own
    /// Update buttons; this never claims them.
    fn update_fields_click(&mut self) {
        if self.links_panel.is_some() && !self.links_pin_current() {
            return;
        }
        let result = self.doc.borrow_mut().update_fields().map(|()| {
            "Fields updated — caption numbers and cross-references refreshed".to_string()
        });
        self.apply_links(result, true, true, true);
    }

    /// Keys while the links panel holds focus. Typing
    /// edits the active field, Tab cycles the mode's
    /// fields, Enter applies, Esc closes back to the
    /// page; Ctrl+K / Ctrl+Shift+F5 switch modes, and
    /// the global Save/undo chords behave as in the
    /// comments panel (an undo makes the pin stale,
    /// which the heading then says).
    fn links_panel_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        // Mark Entry (Word: Alt+Shift+X) switches to the
        // index mode, like Ctrl+K / Ctrl+Shift+F5.
        if ks.key == "x" && ks.modifiers.alt && extend && !cmd_mod {
            self.open_links_panel(LinksMode::Index, window, cx);
            return;
        }
        // Mark Citation (Word: Alt+Shift+I) switches to
        // the authorities mode likewise.
        if ks.key == "i" && ks.modifiers.alt && extend && !cmd_mod {
            self.open_links_panel(LinksMode::Authorities, window, cx);
            return;
        }
        // Equation (Word: Alt+=) switches to the
        // equations mode likewise.
        if ks.key == "=" && ks.modifiers.alt && !extend && !cmd_mod {
            self.open_links_panel(LinksMode::Equations, window, cx);
            return;
        }
        // Field keys (Word, batch 31) act in the panel
        // too: F9 updates, Alt+F9 shows every code,
        // Shift+F9 flips the selected field's, Alt+F1 /
        // Alt+Shift+F1 walk the fields.
        if ks.key == "f9" && !cmd_mod {
            if ks.modifiers.alt && !extend {
                self.field_codes_click();
            } else if extend && !ks.modifiers.alt {
                self.field_toggle_code_click();
            } else if !extend && !ks.modifiers.alt {
                self.update_fields_click();
            }
            cx.notify();
            return;
        }
        if ks.key == "f1" && ks.modifiers.alt && !cmd_mod {
            self.field_go_click(!extend);
            cx.notify();
            return;
        }
        if cmd_mod {
            match ks.key.as_str() {
                "s" if extend => self.save_as_dialog(cx),
                "s" => self.save(cx),
                "k" if !extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Link, window, cx);
                    return;
                }
                "p" if !extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Print, window, cx);
                    return;
                }
                // Field (Word: Ctrl+F9, batch 31) switches
                // to the fields mode likewise.
                "f9" if !extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Fields, window, cx);
                    return;
                }
                "f5" if extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Bookmark, window, cx);
                    return;
                }
                "z" | "y" => {
                    let redo = ks.key == "y" || extend;
                    let _ = if redo {
                        self.doc.borrow_mut().redo()
                    } else {
                        self.doc.borrow_mut().undo()
                    };
                    self.scroll_to_caret();
                }
                "a" => {
                    if let Some(panel) = &mut self.links_panel {
                        panel.active_field().select_all();
                    }
                }
                "c" | "x" => {
                    let text = self
                        .links_panel
                        .as_mut()
                        .map(|panel| panel.active_field().selected_text())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    if ks.key == "x"
                        && let Some(panel) = &mut self.links_panel
                    {
                        panel.active_field().backspace();
                    }
                }
                "v" => {
                    if let Some(text) = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()))
                        && let Some(panel) = &mut self.links_panel
                    {
                        // Fields are one line: a pasted
                        // address/name keeps its first line
                        // only, never a newline the bridge
                        // would refuse whole.
                        let line = text.lines().next().unwrap_or_default();
                        if panel.mode == LinksMode::Figures {
                            panel.figures_custom_label = true;
                        }
                        if panel.mode == LinksMode::Print {
                            panel.print_settings.range = PrintRange::Custom;
                        }
                        panel.active_field().insert(line);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        match ks.key.as_str() {
            "escape" => {
                self.close_links_panel(window, cx);
                return;
            }
            "enter" => {
                match self.links_panel.as_ref().map(|panel| panel.mode) {
                    Some(LinksMode::Link) => self.link_apply_click(None),
                    Some(LinksMode::Bookmark) => self.bookmark_add_click(),
                    Some(LinksMode::Toc) => {
                        if self.links_panel.as_ref().is_some_and(|panel| panel.has_toc) {
                            self.toc_update_click();
                        } else {
                            self.toc_insert_click();
                        }
                    }
                    Some(LinksMode::Caption) => self.caption_insert_click(),
                    Some(LinksMode::Xref) => {
                        self.status = "Pick a cross-reference target below to insert it".into();
                    }
                    Some(LinksMode::Figures) => self.figures_insert_click(),
                    Some(LinksMode::Index) => self.index_mark_click(),
                    Some(LinksMode::Sources) => self.source_save_click(),
                    Some(LinksMode::Authorities) => self.authority_mark_click(),
                    Some(LinksMode::Equations) => {
                        if self
                            .links_panel
                            .as_ref()
                            .is_some_and(|panel| panel.eq_state.at_caret.is_some())
                        {
                            self.equation_replace_click();
                        } else {
                            self.equation_insert_click();
                        }
                    }
                    Some(LinksMode::MailMerge) => self.merge_insert_field_click(None),
                    Some(LinksMode::Print) => self.print_dialog(cx),
                    Some(LinksMode::Fields) => {
                        if self
                            .links_panel
                            .as_ref()
                            .is_some_and(|panel| !panel.fields_state.selected.is_empty())
                        {
                            self.field_set_code_click();
                        } else {
                            self.field_insert_click(None);
                        }
                    }
                    None => {}
                }
                cx.notify();
                return;
            }
            "tab" => {
                if let Some(panel) = &mut self.links_panel {
                    panel.field = match (panel.mode, panel.field) {
                        (LinksMode::Link, LinksField::Text) => LinksField::Address,
                        (LinksMode::Link, _) => LinksField::Text,
                        (LinksMode::Bookmark, _) => LinksField::Name,
                        (LinksMode::Toc, _) => LinksField::Text,
                        (LinksMode::Caption, LinksField::Text) => {
                            panel.caption_custom_label = true;
                            LinksField::Name
                        }
                        (LinksMode::Caption, _) => LinksField::Text,
                        (LinksMode::Xref, _) => LinksField::Text,
                        (LinksMode::Figures, _) => {
                            panel.figures_custom_label = true;
                            LinksField::Name
                        }
                        (LinksMode::Index, LinksField::Text) => LinksField::Address,
                        (LinksMode::Index, LinksField::Address) => LinksField::Name,
                        (LinksMode::Index, _) => LinksField::Text,
                        (LinksMode::Sources, LinksField::SrcAuthor) => LinksField::SrcTitle,
                        (LinksMode::Sources, LinksField::SrcTitle) => LinksField::SrcYear,
                        (LinksMode::Sources, LinksField::SrcYear) => LinksField::SrcPublisher,
                        (LinksMode::Sources, LinksField::SrcPublisher) => LinksField::SrcJournal,
                        (LinksMode::Sources, LinksField::SrcJournal) => LinksField::SrcUrl,
                        (LinksMode::Sources, LinksField::SrcUrl) => LinksField::CitePages,
                        (LinksMode::Sources, LinksField::CitePages) => LinksField::BibTitle,
                        (LinksMode::Sources, _) => LinksField::SrcAuthor,
                        (LinksMode::Authorities, _) => LinksField::Text,
                        (LinksMode::Equations, _) => LinksField::Text,
                        (LinksMode::MailMerge, _) => LinksField::Text,
                        (LinksMode::Print, _) => LinksField::Text,
                        (LinksMode::Fields, _) => LinksField::Text,
                    };
                    panel.active_field().select_all();
                }
                cx.notify();
                return;
            }
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                if let Some(panel) = &mut self.links_panel {
                    let field = panel.active_field();
                    match ks.key.as_str() {
                        "backspace" => field.backspace(),
                        "delete" => field.delete(),
                        "left" => field.move_left(extend),
                        "right" => field.move_right(extend),
                        "home" => field.move_cursor(0, extend),
                        "end" => {
                            let len = field.text.len();
                            field.move_cursor(len, extend);
                        }
                        _ => unreachable!(),
                    }
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = ordinary_key_text(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.platform,
            ks.modifiers.alt,
            ev.prefer_character_input,
        ) && let Some(panel) = &mut self.links_panel
            && !matches!(panel.mode, LinksMode::Toc | LinksMode::Xref)
        {
            // Typing in the figures custom-label field
            // chooses it, so typed text is never ignored
            // behind the Figure/Table/Equation choice.
            if panel.mode == LinksMode::Figures {
                panel.figures_custom_label = true;
            }
            // Typing a page range chooses Custom, so
            // Enter never prints All behind typed text.
            if panel.mode == LinksMode::Print {
                panel.print_settings.range = PrintRange::Custom;
            }
            panel.active_field().insert(&text);
            cx.notify();
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        // Clicking into the page dismisses an open font menu
        // or table panel.
        self.font_menu = None;
        self.table_menu = false;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        if let Some((page, x, y)) = self.page_point(ev.position) {
            self.caret_on.set(true);
            // GPUI click_count: 1 = caret, 2 = select word,
            // 3+ = select paragraph; shift extends (bridge).
            self.selecting =
                self.doc
                    .borrow_mut()
                    .click(page, x, y, ev.click_count, ev.modifiers.shift);
            // Clicking into the page while the bar is open
            // makes this the selection Esc returns to — the
            // pre-open snapshot no longer describes where
            // the user is working.
            if let Some(bar) = &mut self.find_bar {
                bar.saved = self.doc.borrow().save_selection();
            }
            cx.notify();
        }
    }

    /// Cancel an in-flight drag gesture (Dot PR #26 P2):
    /// mouse-up anywhere, focus/window-activation loss, or
    /// an editing key while the button is held. The bridge
    /// gesture is disarmed too, so later motion cannot extend
    /// a selection from the stale press anchor.
    fn cancel_gesture(&mut self) {
        self.selecting = false;
        self.doc.borrow_mut().cancel_drag();
    }

    fn on_mouse_up(&mut self) {
        self.cancel_gesture();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            // The release happened where we never saw it
            // (outside the window / over the toolbar): the
            // gesture is over, not resumable on re-entry.
            self.cancel_gesture();
            return;
        }
        if let Some((page, x, y)) = self.page_point(ev.position) {
            // Character-wise after a plain click, word/
            // paragraph-wise after a double/triple click. A
            // refused drag (revision fence tripped) ends the
            // gesture instead of retrying every motion.
            if !self.doc.borrow_mut().drag_to(page, x, y) {
                self.selecting = false;
            }
            cx.notify();
        }
    }

    // --- Find bar (batch 11) ---

    /// Open the find bar (Ctrl+F) or replace bar (Ctrl+H),
    /// or switch mode when already open. A single-line
    /// selection prefills the query (Word behavior);
    /// otherwise the last query returns, selected so typing
    /// replaces it. The pre-open selection is saved for Esc.
    fn open_find_bar(&mut self, replace_mode: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_gesture();
        self.font_menu = None;
        self.table_menu = false;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        if let Some(bar) = &mut self.find_bar {
            bar.replace_mode = replace_mode;
            bar.field = FindField::Query;
            bar.query.select_all();
            window.focus(&self.find_focus, cx);
            cx.notify();
            return;
        }
        let (saved, selected) = {
            let doc = self.doc.borrow();
            (doc.save_selection(), doc.selected_text())
        };
        let (last_query, last_replacement, match_case) = self.last_find.clone();
        let query = if !selected.is_empty()
            && !selected.contains('\n')
            && !selected.contains('\r')
            && selected.len() <= 200
        {
            selected
        } else {
            last_query
        };
        let mut bar = FindBar {
            replace_mode,
            query: TextField::new(query),
            replacement: TextField::new(last_replacement),
            field: FindField::Query,
            match_case,
            status: FindStatus::default(),
            saved,
            message: None,
        };
        bar.query.select_all();
        if !bar.query.text.is_empty() {
            match self.doc.borrow_mut().find(&bar.query.text, match_case) {
                Ok(status) => bar.status = status,
                Err(e) => bar.message = Some(e),
            }
        }
        self.find_bar = Some(bar);
        self.scroll_to_caret();
        window.focus(&self.find_focus, cx);
        cx.notify();
    }

    /// Close the bar: clear highlights, remember the fields,
    /// restore the pre-open selection (bridge refuses after
    /// an edit, so a replace keeps its current match),
    /// scroll the restored caret back into the viewport
    /// (find may have jumped pages away; Esc must not leave
    /// the caret off-screen — Dot PR #28 P3), and return
    /// keyboard focus to the document.
    fn close_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = self.find_bar.take() {
            self.last_find = (bar.query.text, bar.replacement.text, bar.match_case);
            let mut doc = self.doc.borrow_mut();
            doc.find_clear();
            doc.restore_selection(&bar.saved);
        }
        self.scroll_to_caret();
        self.caret_on.set(true);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Scroll so the caret/current match is inside the
    /// viewport (find next across pages must be visible).
    fn scroll_to_caret(&mut self) {
        let Some((page, r)) = self.doc.borrow().caret_rect() else {
            return;
        };
        let zoom = self.effective_zoom();
        let (offsets, _, _) = self.page_offsets(zoom);
        let Some(off) = offsets.get(page) else {
            return;
        };
        let y = off + r.y * zoom;
        let viewport_h = self.viewport.get().1;
        if y < self.scroll_y + 40.0 || y > self.scroll_y + viewport_h - 80.0 {
            self.scroll_y = (y - 120.0).max(0.0);
        }
    }

    /// Re-run the query after typing / match-case toggle.
    fn find_query_changed(&mut self) {
        let Some(bar) = &mut self.find_bar else {
            return;
        };
        bar.message = None;
        let query = bar.query.text.clone();
        let match_case = bar.match_case;
        match self.doc.borrow_mut().find(&query, match_case) {
            Ok(status) => {
                if let Some(bar) = &mut self.find_bar {
                    bar.status = status;
                }
            }
            Err(e) => {
                if let Some(bar) = &mut self.find_bar {
                    bar.message = Some(e);
                }
            }
        }
        self.scroll_to_caret();
    }

    fn find_step(&mut self, next: bool) {
        let result = if next {
            self.doc.borrow_mut().find_next()
        } else {
            self.doc.borrow_mut().find_previous()
        };
        if let Some(bar) = &mut self.find_bar {
            match result {
                Ok(status) => {
                    bar.status = status;
                    bar.message = None;
                }
                Err(e) => bar.message = Some(e),
            }
        }
        self.scroll_to_caret();
    }

    fn find_replace_one(&mut self) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let with = bar.replacement.text.clone();
        let result = self.doc.borrow_mut().replace_one(&with);
        if let Some(bar) = &mut self.find_bar {
            match result {
                Ok(st) => {
                    bar.status = self.doc.borrow().find_status();
                    bar.message = Some(if st.replaced > 0 {
                        "Replaced 1".into()
                    } else if st.remaining > 0 {
                        "Selected next match — Replace again to replace it".into()
                    } else if bar.status.total > 0 {
                        // Matches only outside the body: Replace
                        // (one) has nothing to select, and must
                        // not claim it selected a next match.
                        format!(
                            "No results in body — Replace All scope: {} total",
                            bar.status.total
                        )
                    } else {
                        "No results".into()
                    });
                }
                Err(e) => bar.message = Some(e),
            }
        }
        self.scroll_to_caret();
    }

    fn find_replace_all(&mut self) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let with = bar.replacement.text.clone();
        // Replace All scope is every shown story, so the
        // denominator is the all-story total the label
        // showed before the click, not the body count.
        let before = bar.status.total.max(bar.status.count);
        let result = self.doc.borrow_mut().replace_all(&with);
        if let Some(bar) = &mut self.find_bar {
            match result {
                Ok(replaced) => {
                    bar.status = self.doc.borrow().find_status();
                    bar.message = Some(if replaced < before {
                        format!(
                            "Replaced {replaced} of {before} — protected/unchanged matches kept"
                        )
                    } else {
                        format!("Replaced {replaced}")
                    });
                }
                Err(e) => bar.message = Some(e),
            }
        }
        self.scroll_to_caret();
    }

    /// Keys while the find bar holds focus. Everything is
    /// consumed here (the caller stops propagation) so
    /// typing can never leak into the document; Ctrl+S still
    /// saves, Ctrl+Z/Y undo/redo the document (e.g. a
    /// replace) with the bar staying open.
    fn find_bar_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        if cmd_mod {
            match ks.key.as_str() {
                "f" => {
                    self.open_find_bar(false, window, cx);
                    return;
                }
                "h" => {
                    self.open_find_bar(true, window, cx);
                    return;
                }
                "s" if extend => {
                    self.save_as_dialog(cx);
                    return;
                }
                "s" => {
                    self.save(cx);
                    return;
                }
                "z" | "y" => {
                    let redo = ks.key == "y" || extend;
                    let _ = if redo {
                        self.doc.borrow_mut().redo()
                    } else {
                        self.doc.borrow_mut().undo()
                    };
                    if let Ok(status) = self.doc.borrow_mut().find_refresh()
                        && let Some(bar) = &mut self.find_bar
                    {
                        bar.status = status;
                        bar.message = None;
                    }
                    self.scroll_to_caret();
                    cx.notify();
                    return;
                }
                "a" => {
                    if let Some(bar) = &mut self.find_bar {
                        bar.active_field().select_all();
                    }
                    cx.notify();
                    return;
                }
                "c" | "x" => {
                    let text = self
                        .find_bar
                        .as_mut()
                        .map(|bar| bar.active_field().selected_text())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    if ks.key == "x"
                        && let Some(bar) = &mut self.find_bar
                    {
                        let was_query = bar.field == FindField::Query;
                        bar.active_field().backspace();
                        if was_query {
                            self.find_query_changed();
                        }
                    }
                    cx.notify();
                    return;
                }
                "v" => {
                    if let Some(text) = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()))
                        && let Some(bar) = &mut self.find_bar
                    {
                        let was_query = bar.field == FindField::Query;
                        bar.active_field().insert(&text);
                        if was_query {
                            self.find_query_changed();
                        }
                    }
                    cx.notify();
                    return;
                }
                _ => return,
            }
        }
        match ks.key.as_str() {
            "escape" => {
                self.close_find_bar(window, cx);
                return;
            }
            "enter" => {
                let in_replace = self
                    .find_bar
                    .as_ref()
                    .is_some_and(|bar| bar.replace_mode && bar.field == FindField::Replace);
                if in_replace {
                    self.find_replace_one();
                } else {
                    self.find_step(!extend);
                }
                cx.notify();
                return;
            }
            "f3" => {
                self.find_step(!extend);
                cx.notify();
                return;
            }
            "tab" => {
                if let Some(bar) = &mut self.find_bar
                    && bar.replace_mode
                {
                    bar.field = match bar.field {
                        FindField::Query => FindField::Replace,
                        FindField::Replace => FindField::Query,
                    };
                    bar.active_field().select_all();
                }
                cx.notify();
                return;
            }
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                if let Some(bar) = &mut self.find_bar {
                    let was_query = bar.field == FindField::Query;
                    let field = bar.active_field();
                    match ks.key.as_str() {
                        "backspace" => field.backspace(),
                        "delete" => field.delete(),
                        "left" => field.move_left(extend),
                        "right" => field.move_right(extend),
                        "home" => field.move_cursor(0, extend),
                        "end" => {
                            let len = field.text.len();
                            field.move_cursor(len, extend);
                        }
                        _ => unreachable!(),
                    }
                    if was_query && matches!(ks.key.as_str(), "backspace" | "delete") {
                        self.find_query_changed();
                    }
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = ordinary_key_text(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.platform,
            ks.modifiers.alt,
            ev.prefer_character_input,
        ) && let Some(bar) = &mut self.find_bar
        {
            let was_query = bar.field == FindField::Query;
            bar.active_field().insert(&text);
            if was_query {
                self.find_query_changed();
            }
            cx.notify();
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        // Batch 15 keyboard focus model: F6 moves focus from
        // the document into the toolbar (Shift+F6 backwards),
        // Tab / Shift+Tab move between controls, Enter /
        // Space activates (GPUI built-in click), Esc returns
        // to the document. While a control holds focus, keys
        // must never type into the document — only the focus
        // keys above and global shortcuts below the gate act.
        let doc_focused = self.focus.is_focused(window);
        let find_focused = self.find_focus.is_focused(window);
        let picture_focused = self.picture_focus.is_focused(window);
        let page_setup_focused = self.page_setup_focus.is_focused(window);
        let comments_focused = self.comments_focus.is_focused(window);
        let changes_focused = self.changes_focus.is_focused(window);
        let links_focused = self.links_focus.is_focused(window);
        if ks.key == "f6" && !ks.modifiers.control && !ks.modifiers.alt {
            if ks.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.notify();
            return;
        }
        if !doc_focused
            && !find_focused
            && !picture_focused
            && !page_setup_focused
            && !comments_focused
            && !changes_focused
            && !links_focused
        {
            match ks.key.as_str() {
                "tab" if ks.modifiers.shift => {
                    window.focus_prev(cx);
                    cx.notify();
                    return;
                }
                "tab" => {
                    window.focus_next(cx);
                    cx.notify();
                    return;
                }
                "escape" => {
                    // Close an open panel first, like document
                    // Esc; otherwise return focus to the page.
                    if self.font_menu.is_some() {
                        self.font_menu = None;
                        window.focus(&self.focus, cx);
                    } else if self.table_menu {
                        self.table_menu = false;
                        self.table_hover = None;
                        window.focus(&self.focus, cx);
                    } else if self.proofing_menu {
                        self.proofing_menu = false;
                        window.focus(&self.focus, cx);
                    } else if self.page_setup_panel.is_some() {
                        self.page_setup_panel = None;
                        self.comments_panel = None;
                        self.changes_panel = None;
                        self.links_panel = None;
                        window.focus(&self.focus, cx);
                    } else if self.comments_panel.is_some() {
                        self.comments_panel = None;
                        window.focus(&self.focus, cx);
                    } else if self.changes_panel.is_some() {
                        self.changes_panel = None;
                        self.links_panel = None;
                        window.focus(&self.focus, cx);
                    } else if self.links_panel.is_some() {
                        self.links_panel = None;
                        window.focus(&self.focus, cx);
                    } else if self.picture_panel.is_some() {
                        self.picture_panel = None;
                        window.focus(&self.focus, cx);
                    } else if self.suggestions_menu {
                        self.suggestions_menu = false;
                        window.focus(&self.focus, cx);
                    } else {
                        window.focus(&self.focus, cx);
                    }
                    cx.notify();
                    return;
                }
                // Enter/Space activation is GPUI's built-in
                // focused-click; swallow here so it can never
                // also insert a paragraph/space in the document.
                "enter" | "space" => return,
                // Allowlist, not "any Ctrl chord" (Dot PR #32
                // P2): only the global Save / Find / Zoom
                // shortcuts fall through from a focused
                // control. Every document-editing chord —
                // Ctrl+X/V/C/Z/Y, formatting, alignment,
                // Ctrl+arrows, … — is swallowed here, so it
                // can never cut/paste/undo/format the document
                // behind the toolbar's back. Guards mirror the
                // handlers below exactly (e.g. Ctrl+Shift+F
                // is not Find and must not fall through to
                // the navigation/typing paths either).
                "s" if (ks.modifiers.control || ks.modifiers.platform) && !ks.modifiers.alt => {}
                "f" if (ks.modifiers.control || ks.modifiers.platform)
                    && !ks.modifiers.shift
                    && !ks.modifiers.alt => {}
                "=" | "+" | "-"
                    if (ks.modifiers.control || ks.modifiers.platform) && !ks.modifiers.alt => {}
                "0" if (ks.modifiers.control || ks.modifiers.platform)
                    && !ks.modifiers.shift
                    && !ks.modifiers.alt => {}
                // F7 next issue / Shift+F10 suggestions
                // (batch 18) are panel keys, not edits.
                "f7" if !ks.modifiers.control && !ks.modifiers.alt => {}
                // Ctrl+K link / Ctrl+Shift+F5 bookmark
                // (batch 23) open panels, not edits.
                "k" if (ks.modifiers.control || ks.modifiers.platform)
                    && !ks.modifiers.shift
                    && !ks.modifiers.alt => {}
                // Ctrl+P print panel (batch 30) opens a
                // panel, not an edit.
                "p" if (ks.modifiers.control || ks.modifiers.platform)
                    && !ks.modifiers.shift
                    && !ks.modifiers.alt => {}
                // Field keys (Word, batch 31): Ctrl+F9
                // opens the fields panel; F9 / Alt+F9 /
                // Shift+F9 / Alt+F1 act on fields, like
                // F7 above — none types into the document
                // behind the toolbar.
                "f9" if !ks.modifiers.control || ks.modifiers.alt => {}
                "f9" if (ks.modifiers.control || ks.modifiers.platform)
                    && !ks.modifiers.shift
                    && !ks.modifiers.alt => {}
                "f1" if ks.modifiers.alt && !ks.modifiers.control && !ks.modifiers.platform => {}
                "f5" if (ks.modifiers.control || ks.modifiers.platform)
                    && ks.modifiers.shift
                    && !ks.modifiers.alt => {}
                // Alt+Shift+X mark index entry (batch 25)
                // opens the index panel, not an edit.
                "x" if ks.modifiers.alt
                    && ks.modifiers.shift
                    && !ks.modifiers.control
                    && !ks.modifiers.platform => {}
                // Alt+Shift+I mark citation (batch 27)
                // opens the authorities panel, not an edit.
                "i" if ks.modifiers.alt
                    && ks.modifiers.shift
                    && !ks.modifiers.control
                    && !ks.modifiers.platform => {}
                // Alt+= equation (batch 28) opens the
                // equations panel, not an edit.
                "=" if ks.modifiers.alt
                    && !ks.modifiers.shift
                    && !ks.modifiers.control
                    && !ks.modifiers.platform => {}
                "f10" if ks.modifiers.shift && !ks.modifiers.control && !ks.modifiers.alt => {}
                _ => return,
            }
        }
        // Editing/navigation key while the mouse button is
        // held cancels the drag gesture first (Dot PR #26
        // P2): the key then acts on the current selection,
        // and later mouse motion cannot resurrect the stale
        // press anchor. Pure modifier presses don't cancel.
        if self.selecting
            && !matches!(
                ks.key.as_str(),
                "shift" | "control" | "alt" | "platform" | "capslock"
            )
        {
            self.cancel_gesture();
        }
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        // While the links panel is open its fields own
        // typing and field chords even when focus sits
        // on the document (a toolbar click's mouse-up
        // refocuses the document after the panel
        // opens): route them to the panel instead of
        // editing behind it (batch 23).
        if self.links_panel.is_some() && !links_focused {
            let panel_key = if cmd_mod {
                matches!(
                    ks.key.as_str(),
                    "a" | "c" | "x" | "v" | "k" | "p" | "f5" | "f9" | "s" | "z" | "y"
                )
            } else {
                ordinary_key_text(
                    &ks.key,
                    ks.key_char.as_deref(),
                    ks.modifiers.control,
                    ks.modifiers.platform,
                    ks.modifiers.alt,
                    ev.prefer_character_input,
                )
                .is_some()
                    || matches!(
                        ks.key.as_str(),
                        "backspace"
                            | "delete"
                            | "enter"
                            | "tab"
                            | "left"
                            | "right"
                            | "home"
                            | "end"
                            | "f9"
                            | "f1"
                    )
            };
            if panel_key {
                self.links_panel_key(ev, window, cx);
                return;
            }
        }
        // Batch 18 proofing keys (Word): F7 selects the
        // next issue and opens suggestions over it;
        // Shift+F10 opens suggestions for the caret word.
        if ks.key == "f7" && !cmd_mod && !ks.modifiers.alt {
            self.next_issue(window, cx);
            return;
        }
        // Mark Entry (Word: Alt+Shift+X, batch 25) opens
        // the index panel over the selection.
        if ks.key == "x" && extend && ks.modifiers.alt && !cmd_mod {
            self.open_links_panel(LinksMode::Index, window, cx);
            return;
        }
        // Mark Citation (Word: Alt+Shift+I, batch 27)
        // opens the authorities panel over the selection.
        if ks.key == "i" && extend && ks.modifiers.alt && !cmd_mod {
            self.open_links_panel(LinksMode::Authorities, window, cx);
            return;
        }
        // Equation (Word: Alt+=, batch 28) opens the
        // equations panel over the selection.
        if ks.key == "=" && !extend && ks.modifiers.alt && !cmd_mod {
            self.open_links_panel(LinksMode::Equations, window, cx);
            return;
        }
        // Field keys (Word, batch 31): F9 updates the
        // fields, Alt+F9 shows every code, Shift+F9
        // flips the selected field's, Alt+F1 /
        // Alt+Shift+F1 walk the fields. Ctrl+F9 below
        // opens the fields panel.
        if ks.key == "f9" && !cmd_mod {
            if ks.modifiers.alt && !extend {
                self.field_codes_click();
            } else if extend && !ks.modifiers.alt {
                self.field_toggle_code_click();
            } else if !extend && !ks.modifiers.alt {
                self.update_fields_click();
            }
            cx.notify();
            return;
        }
        if ks.key == "f1" && ks.modifiers.alt && !cmd_mod {
            self.field_go_click(!extend);
            self.scroll_to_caret();
            cx.notify();
            return;
        }
        if ks.key == "f10" && extend && !cmd_mod && !ks.modifiers.alt {
            if !self.suggestions_menu {
                self.toggle_suggestions_menu(window, cx);
            }
            return;
        }
        // Ordinary typing inserts from the physical key_char
        // below; composition is disabled at the boundary (#11).
        if cmd_mod {
            // While the changes panel is open, only the
            // chords that do not edit behind it act
            // (batch 22): Save, undo/redo (the pin then
            // reads stale, honestly), Track Changes
            // itself (re-pinned), Find (closes the
            // panel), copy, and zoom. Formatting, cut,
            // paste, alignment, and the rest wait for
            // Esc — the same rule as plain typing below.
            if self.changes_panel.is_some()
                && !matches!(
                    ks.key.as_str(),
                    "s" | "z" | "y" | "f" | "c" | "=" | "+" | "-" | "0"
                )
                && !(ks.key == "e" && extend && !ks.modifiers.alt)
            {
                self.status = "Changes panel open — Esc closes it, then edit".into();
                cx.notify();
                return;
            }
            // Same rule for the links panel (batch 23):
            // field chords were routed above; Find and
            // zoom act, the rest wait for Esc.
            if self.links_panel.is_some() && !matches!(ks.key.as_str(), "f" | "=" | "+" | "-" | "0")
            {
                self.status = "Links panel open — Esc closes it, then edit".into();
                cx.notify();
                return;
            }
            match ks.key.as_str() {
                // Zoom text (batch 15): Ctrl+= / Ctrl+- step
                // the discrete zoom, Ctrl+0 fits page width —
                // the toolbar buttons' keyboard equivalents.
                "=" | "+" if !ks.modifiers.alt => {
                    let current = self.effective_zoom();
                    self.fit = false;
                    self.zoom = ZOOM_STEPS
                        .iter()
                        .find(|z| **z > current + 0.01)
                        .copied()
                        .unwrap_or(2.0);
                    self.status = format!("Zoom {:.0}%", self.zoom * 100.0);
                    cx.notify();
                    return;
                }
                "-" if !ks.modifiers.alt => {
                    let current = self.effective_zoom();
                    self.fit = false;
                    self.zoom = ZOOM_STEPS
                        .iter()
                        .rev()
                        .find(|z| **z < current - 0.01)
                        .copied()
                        .unwrap_or(0.5);
                    self.status = format!("Zoom {:.0}%", self.zoom * 100.0);
                    cx.notify();
                    return;
                }
                "0" if !extend && !ks.modifiers.alt => {
                    self.fit = true;
                    self.status = "Zoom fit page width".into();
                    cx.notify();
                    return;
                }
                "f" if !extend && !ks.modifiers.alt => {
                    self.open_find_bar(false, window, cx);
                    return;
                }
                "h" if !extend && !ks.modifiers.alt => {
                    self.open_find_bar(true, window, cx);
                    return;
                }
                "s" if extend => {
                    self.save_as_dialog(cx);
                    return;
                }
                "s" => {
                    self.save(cx);
                    return;
                }
                "a" => {
                    let _ = self.doc.borrow_mut().select_all();
                    cx.notify();
                    return;
                }
                "c" => {
                    if let Ok(text) = self.doc.borrow_mut().copy_plain() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return;
                }
                "x" => {
                    if let Ok(text) = self.doc.borrow_mut().cut_plain() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    self.caret_on.set(true);
                    cx.notify();
                    return;
                }
                "v" => {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()));
                    let result = match text {
                        Some(t) => self.doc.borrow_mut().paste_plain(&t),
                        None => Err("the clipboard is empty".into()),
                    };
                    if let Err(e) = result {
                        self.status = e;
                    }
                    self.caret_on.set(true);
                    cx.notify();
                    return;
                }
                "b" => {
                    let _ = self.doc.borrow_mut().toggle_bold();
                    cx.notify();
                    return;
                }
                "i" => {
                    let _ = self.doc.borrow_mut().toggle_italic();
                    cx.notify();
                    return;
                }
                "u" => {
                    let _ = self.doc.borrow_mut().toggle_underline();
                    cx.notify();
                    return;
                }
                // Font size stepper (Word: Ctrl+Shift+> / <,
                // the engine's grow/shrink list step).
                "." | ">" if extend && !ks.modifiers.alt => {
                    let result = self.doc.borrow_mut().grow_font();
                    self.apply_font(result, false);
                    cx.notify();
                    return;
                }
                "," | "<" if extend && !ks.modifiers.alt => {
                    let result = self.doc.borrow_mut().shrink_font();
                    self.apply_font(result, false);
                    cx.notify();
                    return;
                }
                // Headings (Word: Ctrl+Alt+1/2/3) and Normal
                // (Ctrl+Shift+N). Plain Ctrl+1/2/3 stay unbound.
                "1" if ks.modifiers.alt && !extend => {
                    let _ = self.doc.borrow_mut().set_para_style(ParaStyle::Heading1);
                    cx.notify();
                    return;
                }
                "2" if ks.modifiers.alt && !extend => {
                    let _ = self.doc.borrow_mut().set_para_style(ParaStyle::Heading2);
                    cx.notify();
                    return;
                }
                "3" if ks.modifiers.alt && !extend => {
                    let _ = self.doc.borrow_mut().set_para_style(ParaStyle::Heading3);
                    cx.notify();
                    return;
                }
                "n" if extend && !ks.modifiers.alt => {
                    let _ = self.doc.borrow_mut().set_para_style(ParaStyle::Normal);
                    cx.notify();
                    return;
                }
                // Bullets (Word: Ctrl+Shift+L); plain Ctrl+L
                // below stays Align Left.
                "l" if extend && !ks.modifiers.alt => {
                    let _ = self.doc.borrow_mut().toggle_list(ListKind::Bullet);
                    cx.notify();
                    return;
                }
                // Indent/outdent (Word: Ctrl+M / Ctrl+Shift+M):
                // list level in a list, paragraph indent outside.
                "m" if extend && !ks.modifiers.alt => {
                    let _ = self.doc.borrow_mut().outdent();
                    cx.notify();
                    return;
                }
                "m" if !extend && !ks.modifiers.alt => {
                    let _ = self.doc.borrow_mut().indent();
                    cx.notify();
                    return;
                }
                // Notes and comments (Word: Ctrl+Alt+F
                // footnote, Ctrl+Alt+D endnote, Ctrl+Alt+M
                // new comment). The Alt guard keeps plain
                // Ctrl+F/M with Find/indent above.
                "f" if ks.modifiers.alt && !extend => {
                    self.insert_note_click(NoteKind::Footnote, window, cx);
                    return;
                }
                "d" if ks.modifiers.alt && !extend => {
                    self.insert_note_click(NoteKind::Endnote, window, cx);
                    return;
                }
                "m" if ks.modifiers.alt && !extend => {
                    self.open_comments_panel(window, cx);
                    return;
                }
                // Link (Word: Ctrl+K) and Bookmark
                // (Ctrl+Shift+F5) panels (batch 23).
                "k" if !extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Link, window, cx);
                    return;
                }
                "f5" if extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Bookmark, window, cx);
                    return;
                }
                // Print panel (Word: Ctrl+P, batch 30):
                // print to PDF, no printer wired yet.
                "p" if !extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Print, window, cx);
                    return;
                }
                // Fields panel (Word: Ctrl+F9, batch 31).
                "f9" if !extend && !ks.modifiers.alt => {
                    self.open_links_panel(LinksMode::Fields, window, cx);
                    return;
                }
                // Track Changes (Word: Ctrl+Shift+E); plain
                // Ctrl+E below stays Align Center.
                "e" if extend && !ks.modifiers.alt => {
                    self.toggle_track_changes_click(window, cx);
                    return;
                }
                // Alignment (Word: Ctrl+L/E/R/J). Shifted
                // variants are not alignment (Ctrl+Shift+L is
                // Bullets above).
                "l" if !extend => {
                    let _ = self.doc.borrow_mut().set_alignment(Alignment::Left);
                    cx.notify();
                    return;
                }
                "e" if !extend => {
                    let _ = self.doc.borrow_mut().set_alignment(Alignment::Center);
                    cx.notify();
                    return;
                }
                "r" if !extend => {
                    let _ = self.doc.borrow_mut().set_alignment(Alignment::Right);
                    cx.notify();
                    return;
                }
                "j" if !extend => {
                    let _ = self.doc.borrow_mut().set_alignment(Alignment::Justify);
                    cx.notify();
                    return;
                }
                "z" if extend => {
                    let _ = self.doc.borrow_mut().redo();
                    cx.notify();
                    return;
                }
                "z" => {
                    let _ = self.doc.borrow_mut().undo();
                    cx.notify();
                    return;
                }
                "y" => {
                    let _ = self.doc.borrow_mut().redo();
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        // While the changes panel is open, document
        // editing keys never edit behind it (batch 22):
        // the panel has no field to type into, and an
        // edit would stale its pin mid-review. Focus
        // normally sits in the panel, whose handler
        // consumes keys; this covers the page still
        // holding focus right after the panel opens.
        // Esc, navigation, and Ctrl chords above still
        // act; clicking the page closes the panel first.
        if self.changes_panel.is_some()
            && matches!(ks.key.as_str(), "backspace" | "delete" | "enter" | "tab")
        {
            self.status = "Changes panel open — Esc closes it, then edit".into();
            cx.notify();
            return;
        }
        match ks.key.as_str() {
            "backspace" => {
                let _ = self.doc.borrow_mut().backspace();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "delete" => {
                let _ = self.doc.borrow_mut().delete_forward();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "enter" => {
                let _ = self.doc.borrow_mut().new_paragraph();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "tab" => {
                // In a table, Tab moves to the next cell
                // (selecting its content, adding a row after
                // the last cell) and Shift+Tab to the
                // previous cell — a table cell wins over the
                // list rule, as in Word. In a list, Tab at
                // the item start (or with a selection)
                // demotes and Shift+Tab promotes; elsewhere
                // Tab inserts a tab character and Shift+Tab
                // does nothing.
                let mut doc = self.doc.borrow_mut();
                let result = if doc.table_state().is_some() {
                    if extend { doc.back_tab() } else { doc.tab() }
                } else if doc.list_kind().is_some() && extend {
                    doc.outdent()
                } else if doc.list_kind().is_some()
                    && (doc.has_selection() || doc.paragraph_selection_bytes().1 == 0)
                {
                    doc.indent()
                } else if !extend {
                    doc.tab()
                } else {
                    Ok(())
                };
                drop(doc);
                match result {
                    // Tab/Shift+Tab can land pages away in a
                    // multi-page table (next cell across a
                    // page break, row added at the end):
                    // follow the caret into the viewport
                    // (Dot PR #30 P2). Pure navigation stays
                    // pure — scrolling is shell-only, no
                    // undo step, no dirty flag.
                    Ok(()) => self.scroll_to_caret(),
                    Err(e) => self.status = e,
                }
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "escape" => {
                // An open font menu or table panel closes
                // first; then the find bar (open but document
                // focused after a page click: Esc still
                // closes it).
                if self.font_menu.is_some() {
                    self.font_menu = None;
                    cx.notify();
                } else if self.table_menu {
                    self.table_menu = false;
                    self.table_hover = None;
                    cx.notify();
                } else if self.proofing_menu {
                    self.proofing_menu = false;
                    cx.notify();
                } else if self.page_setup_panel.is_some() {
                    self.page_setup_panel = None;
                    self.comments_panel = None;
                    self.changes_panel = None;
                    self.links_panel = None;
                    cx.notify();
                } else if self.comments_panel.is_some() {
                    self.comments_panel = None;
                    cx.notify();
                } else if self.changes_panel.is_some() {
                    self.changes_panel = None;
                    self.links_panel = None;
                    cx.notify();
                } else if self.links_panel.is_some() {
                    self.links_panel = None;
                    cx.notify();
                } else if self.picture_panel.is_some() {
                    self.picture_panel = None;
                    cx.notify();
                } else if self.suggestions_menu {
                    self.suggestions_menu = false;
                    cx.notify();
                } else if self.find_bar.is_some() {
                    self.close_find_bar(window, cx);
                } else if self.doc.borrow().header_footer_kind().is_some() {
                    self.close_header_footer_click(window, cx);
                } else if self.doc.borrow().note_kind_at_caret().is_some() {
                    self.return_to_body_click(window, cx);
                }
                return;
            }
            _ => {}
        }
        if let Some(text) = ordinary_key_text(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.control,
            ks.modifiers.platform,
            ks.modifiers.alt,
            ev.prefer_character_input,
        ) {
            if self.changes_panel.is_some() {
                self.status = "Changes panel open — Esc closes it, then edit".into();
                cx.notify();
                return;
            }
            if let Err(e) = insert_plain_text(&mut self.doc.borrow_mut(), None, &text) {
                self.status = e;
            }
            self.caret_on.set(true);
            cx.notify();
            return;
        }
        let cmd = match ks.key.as_str() {
            "left" if ks.modifiers.control || ks.modifiers.alt => Some("caret.wordLeft"),
            "right" if ks.modifiers.control || ks.modifiers.alt => Some("caret.wordRight"),
            "left" => Some("caret.left"),
            "right" => Some("caret.right"),
            "up" if ks.modifiers.control => Some("caret.paraUp"),
            "down" if ks.modifiers.control => Some("caret.paraDown"),
            "up" => Some("caret.up"),
            "down" => Some("caret.down"),
            "home" if ks.modifiers.control => Some("caret.docStart"),
            "end" if ks.modifiers.control => Some("caret.docEnd"),
            "home" => Some("caret.home"),
            "end" => Some("caret.end"),
            "pageup" => Some("caret.pageUp"),
            "pagedown" => Some("caret.pageDown"),
            _ => None,
        };
        if let Some(cmd) = cmd {
            self.caret_on.set(true);
            if let Err(e) = self.doc.borrow_mut().nav(cmd, extend) {
                self.status = e;
            }
            cx.notify();
        }
    }

    /// Swap in a newly opened/recovered document: active-doc
    /// slot, revision tracking, and discard confirmation all
    /// follow the new document, never the previous one.
    fn replace_doc(&mut self, mut doc: DocumentView) {
        // The custom dictionary follows the shell, not
        // the document: wire it into the new document so
        // added words neither squiggle nor stop persisting
        // after Open/Recover.
        if let Some(path) = self.dictionary_path.clone()
            && path.exists()
            && let Err(e) = doc.wire_custom_dictionary(&path)
        {
            self.status = format!("Custom dictionary unavailable: {e}");
        }
        self.suggestions_cache = None;
        self.last_content_revision = doc.content_revision();
        self.last_edit_at = std::time::Instant::now();
        self.last_autosave_at = std::time::Instant::now();
        *self.confirm_discard.borrow_mut() = None;
        self.doc = Rc::new(RefCell::new(doc));
        *self.active_doc.borrow_mut() = self.doc.clone();
        self.selecting = false;
        self.scroll_y = 0.0;
        // The find bar's saved selection belongs to the old
        // document; the bar never carries across a switch.
        if let Some(bar) = self.find_bar.take() {
            self.last_find = (bar.query.text, bar.replacement.text, bar.match_case);
        }
        // Same for the font menu and its family list: both
        // describe the old document.
        self.font_menu = None;
        self.font_families = FontFamilies::default();
        self.table_menu = false;
        self.table_hover = None;
        self.proofing_menu = false;
        self.suggestions_menu = false;
        self.picture_panel = None;
        self.page_setup_panel = None;
        self.comments_panel = None;
        self.changes_panel = None;
        self.links_panel = None;
        // A pending lossy confirmation described the old
        // document; it never carries across a switch. Same
        // for recorded Markdown consent.
        self.pending_lossy = None;
        self.markdown_confirmed = None;
    }

    fn after_save(&mut self, path: &Path) {
        // This session's autosave is superseded by the explicit
        // save. Undecided recovery offers are NOT: Save/Save As
        // must never silently decide them (Dot PR #21 round 2
        // P1) — they stay displayed and protected until the
        // user picks Recover or Discard for each. Candidates
        // beside a Save As target are discovered here, before
        // the next timer autosave (round 4 P1).
        self.recovery.after_save(&mut self.doc.borrow_mut());
        *self.confirm_discard.borrow_mut() = None;
        self.status = format!("Saved {}", path.display());
    }

    /// Recover one candidate (discard confirmation already
    /// passed): it becomes the active document, saving back to
    /// the original path. Remaining candidates stay offered
    /// and protected; the recovered content is immediately
    /// autosaved to this session's target so a second crash
    /// cannot lose it before the next timer tick.
    fn recover_candidate(&mut self, recovery: &Path) -> Result<(), String> {
        // Origin is this candidate's own document (round 4
        // P1): recovering B's copy saves back to B even when
        // A's offers are also pending. An untitled candidate's
        // original is None and stays None (round 5 P1): falling
        // back to the active document's path made Ctrl+S
        // silently overwrite that file (Save As B, then Recover
        // the untitled copy, then Save wrote over B). With no
        // path, Save opens the Save As dialog instead.
        let offer = self
            .recovery
            .offers
            .iter()
            .find(|o| o.path == recovery)
            .ok_or_else(|| "recovery candidate is no longer offered".to_string())?;
        let original = offer.original.clone();
        let offered_identity = offer.identity;
        // Never take the operation lock on this session's own
        // slot marker (round 11 P2): that is the reservation
        // lock this session already holds, and a second lock
        // on it must refuse instead of deadlocking the UI.
        if self.recovery.session.as_deref() == Some(recovery) {
            self.recovery.offers.retain(|o| o.path != recovery);
            return Err(format!(
                "{} is now this session's autosave slot — not recovered",
                recovery.display()
            ));
        }
        // Identity re-validation (round 7 P1): never Recover
        // (and then delete) a live instance's locked slot.
        if candidate_active_elsewhere(recovery, self.recovery.session.as_deref()) {
            self.recovery.offers.retain(|o| o.path != recovery);
            return Err(format!(
                "{} is another instance's active autosave — not recovered",
                recovery.display()
            ));
        }
        // Serialize against another instance's Discard/
        // promotion on this candidate and require the exact
        // offered version (round 8 P1, as in discard()):
        // BOTH identities present and equal (round 10 P1 —
        // an unknown offered identity used to skip the
        // check, so a stale Recover opened and then deleted
        // a new instance's autosave reusing the slot). On
        // refusal the file is kept and re-offered under its
        // current identity, or the offer revoked when gone.
        let _candidate_lock = lock_recovery_operation(recovery)?;
        let current = file_identity(recovery);
        let exact = matches!(
            (offered_identity, current),
            (Some(offered), Some(now)) if offered == now
        );
        if !exact {
            match current {
                None => self.recovery.offers.retain(|o| o.path != recovery),
                Some(now) => {
                    if let Some(offer) =
                        self.recovery.offers.iter_mut().find(|o| o.path == recovery)
                    {
                        offer.identity = Some(now);
                    }
                }
            }
            return Err(format!(
                "{} changed since it was offered — review the new copy before recovering",
                recovery.display()
            ));
        }
        let doc = DocumentView::open_recovery(recovery, original.as_deref())?;
        {
            let mut old = self.doc.borrow_mut();
            self.recovery.release_session(Some(&mut old));
        }
        self.replace_doc(doc);
        // Reserved slot beside the recovered document, never
        // the shared main recovery path (round 6 P2); the
        // candidate file itself still exists, so allocation
        // can never pick it or another undecided copy.
        self.recovery.ensure_session(&mut self.doc.borrow_mut());
        let target = match self.recovery.session.clone() {
            Some(fresh) => fresh,
            // All slots full of undecided candidates: autosave
            // the recovered content back onto its own candidate
            // file (same content, now this session's own copy);
            // timer autosave refuses until a slot frees up.
            None => recovery.to_path_buf(),
        };
        let result = finish_recover_autosave(&self.doc, &mut self.recovery, recovery, &target);
        // Remaining offers stay protected on the new document;
        // candidates beside its path join them. On autosave
        // failure the candidate itself is still offered.
        self.recovery.refresh(&mut self.doc.borrow_mut());
        result
    }

    /// Discard one candidate: only that file is deleted.
    /// When the last offer is decided, this session's autosave
    /// is promoted to the main recovery copy; while offers
    /// remain, a freed slot is reallocated (round 4 P2).
    fn discard_candidate(&mut self, recovery: &Path) {
        match self.recovery.discard(&mut self.doc.borrow_mut(), recovery) {
            Ok(()) => self.status = "Recovery copy discarded".into(),
            Err(e) => self.status = e,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (path, format) = {
            let doc = self.doc.borrow();
            (doc.path().map(|p| p.to_path_buf()), doc.format())
        };
        let Some(path) = path else {
            self.save_as_dialog(cx);
            return;
        };
        // Dot PR #31 P1: Ctrl+S on a Markdown working
        // document is a lossy write, so it needs the same
        // explicit confirmation as Save As .md — per
        // revision. Editing a reopened .md with underline
        // or color and pressing Ctrl+S used to write the
        // .md (dropping them) and clear the .docx recovery
        // copy with no warning at all. Until the user
        // confirms this exact revision, nothing is written
        // and the recovery copy stays intact; only the
        // already-consented revision saves directly.
        if format == Some(DocFormat::Markdown) {
            let doc = self.doc.borrow();
            let consented = self.markdown_confirmed.as_ref().is_some_and(
                |(doc_id, content_revision, confirmed_path)| {
                    *doc_id == doc.id()
                        && *content_revision == doc.content_revision()
                        && *confirmed_path == path
                },
            );
            if !consented {
                self.pending_lossy = Some(PendingLossy::arm(&doc, path, DocFormat::Markdown));
                self.status =
                    "Markdown is lossy — confirm in the warning row; nothing written yet".into();
                cx.notify();
                return;
            }
        }
        match save_active(&self.doc, None) {
            Ok(path) => self.after_save(&path),
            Err(e) => self.status = format!("Save failed: {e}"),
        }
        cx.notify();
    }

    /// Route a Save As target by format (batch 14). GPUI's
    /// path prompt has no extension filter, so the dialog
    /// filter is the suggested `.docx` name plus this
    /// routing: `.docx` (primary, lossless) saves at once;
    /// `.md` and `.pdf` write nothing yet — they arm the
    /// lossy confirmation row; anything else is refused
    /// with the supported formats named. A `.pdf` picked in
    /// Save As is an export, never a working-format switch.
    fn request_save_as(&mut self, path: PathBuf) {
        match DocFormat::from_path(&path) {
            Some(DocFormat::Docx) => {
                self.pending_lossy = None;
                match save_active(&self.doc, Some(&path)) {
                    Ok(saved) => self.after_save(&saved),
                    Err(e) => self.status = format!("Save failed: {e}"),
                }
            }
            Some(format @ (DocFormat::Markdown | DocFormat::Pdf)) => {
                self.pending_lossy = Some(PendingLossy::arm(&self.doc.borrow(), path, format));
                self.status = format!(
                    "{} is lossy — confirm in the warning row, or cancel to keep .docx",
                    format.label()
                );
            }
            None => {
                self.status = "Save As supports .docx (primary), .md, or .pdf export only".into();
            }
        }
    }

    /// Route an Export PDF target: always the lossy
    /// confirmation row first, even for a `.pdf` name the
    /// user typed — export never saves the document.
    fn request_export_pdf(&mut self, path: PathBuf) {
        if DocFormat::from_path(&path) != Some(DocFormat::Pdf) {
            self.status = "PDF export target must end in .pdf".into();
            return;
        }
        self.pending_lossy = Some(PendingLossy::arm(&self.doc.borrow(), path, DocFormat::Pdf));
        self.status = "PDF export is lossy and does not save — confirm in the warning row".into();
    }

    /// The confirmation row's explicit click. A stale
    /// confirmation (document edited or replaced since the
    /// warning was shown) writes nothing and re-arms for
    /// the current state, so the warning always describes
    /// exactly what would be written.
    fn confirm_pending_lossy(&mut self) {
        let Some(pending) = self.pending_lossy.take() else {
            return;
        };
        if !pending.is_current(&self.doc.borrow()) {
            self.status =
                "Document changed since the warning — review it again before writing".into();
            self.pending_lossy = Some(PendingLossy::arm(
                &self.doc.borrow(),
                pending.path,
                pending.format,
            ));
            return;
        }
        match pending.format {
            DocFormat::Markdown => match save_active(&self.doc, Some(&pending.path)) {
                Ok(saved) => {
                    // Consent recorded only now, after the
                    // confirmed write succeeded, and only for
                    // this exact revision: the next edit's
                    // Ctrl+S arms the warning again. Recovery
                    // cleanup happens inside the save above /
                    // after_save below — never before consent.
                    self.markdown_confirmed =
                        Some((pending.doc_id, pending.content_revision, saved.clone()));
                    self.after_save(&saved);
                    self.status = format!(
                        "Saved {} (Markdown, lossy — .docx stays primary)",
                        saved.display()
                    );
                }
                Err(e) => self.status = format!("Save failed: {e}"),
            },
            DocFormat::Pdf => {
                let result = self.doc.borrow_mut().export_pdf(&pending.path);
                match result {
                    Ok(()) => {
                        self.status = if self.doc.borrow().dirty() {
                            format!(
                                "Exported {} — document itself is still unsaved (Ctrl+S)",
                                pending.path.display()
                            )
                        } else {
                            format!("Exported {}", pending.path.display())
                        };
                    }
                    Err(e) => self.status = format!("PDF export failed: {e}"),
                }
            }
            DocFormat::Docx => {}
        }
    }

    fn cancel_pending_lossy(&mut self) {
        if self.pending_lossy.take().is_some() {
            self.status = "Cancelled — nothing written; .docx stays primary".into();
        }
    }

    fn save_as_dialog(&mut self, cx: &mut Context<Self>) {
        // Suggested name is the dialog filter GPUI allows:
        // the current working name for .docx/.md documents,
        // `.docx` (primary) for anything else.
        let suggested = {
            let d = self.doc.borrow();
            match d.format() {
                Some(DocFormat::Docx | DocFormat::Markdown) => d.name.clone(),
                _ => "untitled.docx".into(),
            }
        };
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.request_save_as(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn export_pdf_dialog(&mut self, cx: &mut Context<Self>) {
        let suggested = {
            let d = self.doc.borrow();
            let stem = d
                .name
                .rsplit_once('.')
                .map(|(stem, _)| stem)
                .filter(|stem| !stem.is_empty())
                .unwrap_or("untitled");
            format!("{stem}.pdf")
        };
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.request_export_pdf(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_dialog(&mut self, cx: &mut Context<Self>) {
        // Unsaved guard: first Open with dirty doc arms discard
        // confirmation instead of silently dropping edits.
        {
            let doc = self.doc.borrow();
            if !discard_allowed(&doc, &self.confirm_discard, DiscardAction::Open) {
                self.status =
                    "Unsaved changes — Ctrl+S to save, or click Open again to discard".into();
                cx.notify();
                return;
            }
        }
        *self.confirm_discard.borrow_mut() = None;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            // GPUI's prompt has no extension filter; the
            // label states the filter and the bridge refuses
            // anything else (PDF is export-only).
            prompt: Some("Open document (.docx, .md)".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |shell, cx| {
                    match DocumentView::open_path(&path) {
                        Ok(mut doc) => {
                            shell.status = if doc.format() == Some(DocFormat::Markdown) {
                                format!(
                                    "Opened {} (Markdown, lossy — Save As .docx for the primary format)",
                                    doc.name
                                )
                            } else {
                                format!("Opened {}", doc.name)
                            };
                            // No composition state exists to carry
                            // into the new document (#11 deferred).
                            // All undecided candidates for the new
                            // document are offered and protected;
                            // the previous document's offers stay
                            // on disk for its next open.
                            shell.recovery = RecoveryState::new(&mut doc);
                            shell.replace_doc(doc);
                            shell.painter.borrow_mut().clear_slots(cx);
                        }
                        Err(e) => shell.status = format!("Open failed: {e}"),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.painted_once && self.fixture_focus_toolbar {
            // Batch 15 screenshot evidence: real keyboard
            // focus on the first toolbar control, ring and
            // all — the same state F6 produces. Second render,
            // because tab stops register during the first paint.
            self.fixture_focus_toolbar = false;
            window.focus_next(cx);
        }
        if !self.painted_once {
            self.painted_once = true;

            // Unsaved close guard: first close attempt with a
            // dirty doc is refused and arms confirmation; a
            // second attempt discards. Never silent data loss.
            let active = self.active_doc.clone();
            let confirm = self.confirm_discard.clone();
            window.on_window_should_close(cx, move |_, _| close_allowed(&active, &confirm));
            let caret_on = self.caret_on.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(530))
                        .await;
                    caret_on.set(!caret_on.get());
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    let alive = this.update(cx, |shell, cx| {
                        let now = std::time::Instant::now();
                        let (dirty, content_revision, edits, autosaved_revision) = {
                            let d = shell.doc.borrow();
                            (
                                d.dirty(),
                                d.content_revision(),
                                d.edits_since_autosave(),
                                d.last_autosaved_content_revision(),
                            )
                        };
                        if content_revision != shell.last_content_revision {
                            shell.last_content_revision = content_revision;
                            shell.last_edit_at = now;
                        }
                        let idle = now.duration_since(shell.last_edit_at).as_millis() as u64;
                        let since = now.duration_since(shell.last_autosave_at).as_millis() as u64;
                        if autosave_due(dirty, idle, since, edits)
                            && autosaved_revision != Some(content_revision)
                        {
                            // Refresh inside: candidates beside a
                            // changed path are protected before
                            // this write (round 4 P1).
                            let target =
                                shell.recovery.autosave_target(&mut shell.doc.borrow_mut());
                            match target {
                                Some(target) => {
                                    match shell.doc.borrow_mut().autosave_recovery_to(&target) {
                                        Ok(_) => {
                                            shell.recovery.note_autosave_written(&target);
                                            shell.last_autosave_at = now;
                                            shell.status = "Autosaved recovery copy".into();
                                        }
                                        Err(e) => {
                                            shell.status = format!("Autosave failed: {e}")
                                        }
                                    }
                                }
                                None => {
                                    shell.last_autosave_at = now;
                                    shell.status = "Autosave paused: recovery slots full — Recover or Discard a recovery copy".into();
                                }
                            }
                            cx.notify();
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
            // Focus loss / window deactivation cancels an
            // in-flight drag gesture (Dot PR #26 P2): a
            // release outside the window must not leave a
            // stale anchor armed for the next motion.
            let focus = self.focus.clone();
            self._gesture_subscriptions
                .push(cx.on_blur(&focus, window, |shell, _, _| shell.cancel_gesture()));
            self._gesture_subscriptions
                .push(cx.observe_window_activation(window, |shell, window, _| {
                    if !window.is_window_active() {
                        shell.cancel_gesture();
                    }
                }));
            // Scripted demo edits live in the fixture-only
            // harness (`apply_demo_fixture`, from `Shell::new`);
            // render never edits the document. WC_SHOT only
            // schedules the screenshot quit, and `WC_SHOT=0`
            // does not enable it.
            if env_flag_named("WC_SHOT") {
                cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(4))
                        .await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
        }
        // Batch 15 deferred work: the unsupported scan and the
        // word recount run only once the document has been
        // quiet for a beat (caret-blink repaints drive them);
        // mid-typing they would restart on every revision.
        {
            let content_revision = self.doc.borrow().content_revision();
            if content_revision != self.render_content_revision {
                self.render_content_revision = content_revision;
                self.last_change_at = std::time::Instant::now();
            }
        }
        let idle = self.last_change_at.elapsed() >= std::time::Duration::from_millis(700);
        let zoom = self.effective_zoom();
        let (offsets, heights, total_h) = self.page_offsets(zoom);
        let viewport_h = self.viewport.get().1;
        let max_scroll = (total_h - viewport_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);
        let pages = visible_pages(&offsets, &heights, self.scroll_y, viewport_h);
        let first_visible = pages.first().copied().unwrap_or(0);
        let zoom_label = if self.fit {
            format!("Fit {:.0}%", zoom * 100.0)
        } else {
            format!("{:.0}%", zoom * 100.0)
        };
        let (
            doc_name,
            doc_pages,
            doc_words,
            doc_dirty,
            fmt,
            font,
            align,
            para_style,
            list_kind,
            can_undo,
            can_redo,
            table_state,
            proofing,
        ) = {
            let mut d = self.doc.borrow_mut();
            let (fmt, font, proofing) = d.toolbar_state();
            // Exact count when cached or idle; otherwise the
            // last count, stale-marked in the status bar.
            let words = match d.word_count_if_cached() {
                Some(count) => format!("{count} words"),
                None if idle || d.last_word_count().is_none() => {
                    format!("{} words", d.word_count())
                }
                None => format!("~{} words", d.last_word_count().unwrap_or(0)),
            };
            (
                d.name.clone(),
                d.page_count(),
                words,
                d.dirty(),
                fmt,
                font,
                d.alignment(),
                d.para_style(),
                d.list_kind(),
                d.can_undo(),
                d.can_redo(),
                d.table_state(),
                proofing,
            )
        };
        let status = format!(
            "{}{} · page {}/{} · {} · {} · slot cache {} slots {:.1}MB",
            doc_name,
            if doc_dirty { " ●" } else { "" },
            (first_visible + 1).min(doc_pages),
            doc_pages,
            doc_words,
            self.status,
            self.painter.borrow().slot_count(),
            self.painter.borrow().slot_cache_bytes() as f32 / 1e6,
        );

        // Pre-extract scenes for visible pages (bridge cache hits on
        // repaint); painter borrows them inside the canvas closure.
        let scenes: Vec<(usize, f32, std::sync::Arc<wc_bridge::page_scene::PageScene>)> = pages
            .iter()
            .filter_map(|&p| self.doc.borrow_mut().scene(p).map(|s| (p, offsets[p], s)))
            .collect();
        let page_sizes: Vec<(f32, f32)> = {
            let d = self.doc.borrow();
            (0..d.page_count()).map(|p| d.page_size(p)).collect()
        };
        // Find bar truthfulness on every repaint: an edit
        // outside the bar (typing in the page, undo) fences
        // the matches stale — refresh them; the count label
        // always reflects where the selection actually is.
        if self.find_bar.is_some() {
            if self.doc.borrow().find_stale() {
                let _ = self.doc.borrow_mut().find_refresh();
            }
            let status = self.doc.borrow().find_status();
            if let Some(bar) = &mut self.find_bar {
                bar.status = status;
            }
        }
        let selection_rects = self.doc.borrow().selection_rects();
        let find_rects = if self.find_bar.is_some() {
            self.doc.borrow().find_match_rects()
        } else {
            Vec::new()
        };
        let find_current_active = find_rects.iter().any(|(_, _, current)| *current);
        let caret_rect = self.doc.borrow().caret_rect();
        let caret_visible = self.caret_on.get();
        // Screen-reader document description (batch 15): the
        // caret paragraph is the text a reader lands on; the
        // canvas itself is painted glyphs accesskit cannot see.
        let caret_paragraph = self.doc.borrow().paragraph_text();
        let canvas_bounds = self.canvas_bounds.clone();
        let entity = cx.entity();
        let focus = self.focus.clone();
        let painter = self.painter.clone();
        let viewport = self.viewport.clone();
        let scroll_y = self.scroll_y;
        let doc = self.doc.clone();

        // Every control is a real accessible button (batch
        // 15): role + name + tooltip + shortcut for assistive
        // technology, focusable with a visible ring, Enter /
        // Space activates (GPUI built-in). F6 enters the
        // toolbar, Tab moves, Esc returns to the document.
        let button = |label: &'static str| {
            let (name, tip, shortcut) = control_spec(label);
            let mut el = div()
                .id(label)
                .debug_selector(move || format!("toolbar-{label}"))
                .role(Role::Button)
                .aria_label(name)
                .aria_description(tip.clone())
                .focusable()
                .tab_stop(true)
                .tooltip(tooltip(tip))
                .px_3()
                .py_1()
                .rounded_md()
                .border_2()
                .border_color(gpui::transparent_black())
                .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                .bg(rgb(palette::CONTROL_BG))
                .text_color(rgb(palette::TEXT))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                .child(label);
            if let Some(shortcut) = shortcut {
                el = el.aria_keyshortcuts(shortcut);
            }
            el
        };

        let unsupported = self
            .doc
            .borrow_mut()
            .unsupported_elements_with_budget(if idle { UNSUPPORTED_SCAN_BUDGET } else { 0 });
        // A Markdown working document keeps its lossy
        // nature in the banner, not only in the warning
        // row: every Ctrl+S revision needs consent first.
        let format_note = if self.doc.borrow().format() == Some(DocFormat::Markdown) {
            "Markdown document (lossy) · "
        } else {
            ""
        };
        // Banner honesty (batch 15): "all elements native" is
        // claimed only once the scan completed; while it is
        // still walking pages the banner says so, with the
        // counts found so far never dressed as final.
        let scan_note = if unsupported.complete {
            String::new()
        } else {
            format!(
                " · scanning hybrid elements… ({}/{} pages)",
                unsupported.scanned_pages, unsupported.total_pages
            )
        };
        let banner = if unsupported.counts.is_empty() && unsupported.complete {
            format!(
                "ALPHA v0.1.0-alpha — IME composition deferred (#11) · {format_note}Save atomic .docx (primary) / .md · Export PDF · all elements native"
            )
        } else if unsupported.counts.is_empty() {
            format!(
                "ALPHA v0.1.0-alpha — IME composition deferred (#11) · {format_note}Save atomic .docx (primary) / .md · Export PDF{scan_note}"
            )
        } else {
            let parts: Vec<String> = unsupported
                .counts
                .iter()
                .map(|(l, n)| format!("{l} ×{n}"))
                .collect();
            format!(
                "ALPHA v0.1.0-alpha — IME composition deferred (#11) · {format_note}Save atomic .docx (primary) / .md · Export PDF · hybrid raster: {}{scan_note}",
                parts.join(", ")
            )
        };
        let toggle = |label: &'static str, active: bool, enabled: bool| {
            let (name, tip, shortcut) = control_spec(label);
            // GPUI/accesskit has no disabled flag on divs, so
            // unavailable is part of the accessible name.
            let name = if enabled {
                name
            } else {
                format!("{name} (unavailable)")
            };
            let mut el = div()
                .id(label)
                .debug_selector(move || format!("toolbar-{label}"))
                .role(Role::Button)
                .aria_label(name)
                .aria_description(tip.clone())
                .focusable()
                .tab_stop(true)
                .tooltip(tooltip(tip))
                .px_3()
                .py_1()
                .rounded_md()
                .border_2()
                .border_color(gpui::transparent_black())
                .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                .bg(if active {
                    rgb(palette::CONTROL_ACTIVE_BG)
                } else {
                    rgb(palette::CONTROL_BG)
                })
                .text_color(if enabled {
                    rgb(palette::TEXT)
                } else {
                    rgb(palette::TEXT_DISABLED)
                })
                // Disabled (Undo/Redo with empty history) is truly
                // non-interactive: default cursor, no hover affordance.
                .when(enabled, |s| {
                    s.cursor_pointer()
                        .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                })
                .child(label);
            if let Some(shortcut) = shortcut {
                el = el.aria_keyshortcuts(shortcut);
            }
            // Honest state semantics: formatting/list/style
            // controls are toggles, Table/Find open a panel
            // (expanded), Undo/Redo are plain buttons.
            el = match label {
                "Table" | "Find" | "Language" | "Suggestions" | "Picture" | "Page setup"
                | "Comments" | "Changes" | "Link" | "Bookmark" | "TOC" | "Caption"
                | "Cross-ref" => el.aria_expanded(active),
                "Undo" | "Redo" => el,
                _ => el.aria_toggled(if active {
                    Toggled::True
                } else {
                    Toggled::False
                }),
            };
            el
        };

        let hf_kind = self.doc.borrow().header_footer_kind();
        let note_kind = self.doc.borrow().note_kind_at_caret();
        let track_enabled = self.doc.borrow().track_changes_enabled();

        // Font menu row (batch 12), built only when a menu is
        // open: a family dropdown per script slot (that
        // slot's document fonts first, then that menu's
        // available families — deduped per menu, so a family
        // used only in the other slot stays selectable here —
        // scrollable), size dropdown (Word's list),
        // or color palette. The active entry is highlighted
        // per slot — a named East Asian face only in the EA
        // menu, never the Latin family standing in for it;
        // a mixed selection highlights none.
        let font_menu_row = self.font_menu.map(|menu| {
            let panel = div()
                .flex()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT));
            match menu {
                FontMenu::Family | FontMenu::EastAsianFamily => {
                    let east_asian = menu == FontMenu::EastAsianFamily;
                    let row = |family: &String, section: &'static str| {
                        let active = if east_asian {
                            font.east_asian_named
                                && font
                                    .east_asian_family
                                    .as_deref()
                                    .is_some_and(|f| f.eq_ignore_ascii_case(family))
                        } else {
                            font.family
                                .as_deref()
                                .is_some_and(|f| f.eq_ignore_ascii_case(family))
                        };
                        let name = family.clone();
                        let selector = if east_asian {
                            format!("font-east-asian-family-{family}")
                        } else {
                            format!("font-family-{family}")
                        };
                        div()
                            .id(format!(
                                "{}-{section}-{family}",
                                if east_asian { "ea" } else { "latin" }
                            ))
                            .debug_selector(move || selector.clone())
                            .role(Role::MenuItem)
                            .aria_label(if east_asian {
                                format!("East Asian font {family}")
                            } else {
                                format!("Latin font {family}")
                            })
                            .aria_selected(active)
                            .focusable()
                            .tab_stop(true)
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .bg(if active {
                                rgb(palette::CONTROL_ACTIVE_BG)
                            } else {
                                rgb(palette::CONTROL_BG)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child(if active {
                                format!("✓ {family}")
                            } else {
                                family.clone()
                            })
                            .on_click(cx.listener(move |s, _, window, cx| {
                                let result = if east_asian {
                                    s.doc.borrow_mut().set_east_asian_font_family(&name)
                                } else {
                                    s.doc.borrow_mut().set_font_family(&name)
                                };
                                s.apply_font(result, true);
                                window.focus(&s.focus, cx);
                                cx.notify();
                            }))
                    };
                    let (list_id, heading, document, available) = if east_asian {
                        (
                            "font-east-asian-family-list",
                            "East Asian — in document",
                            &self.font_families.document_east_asian,
                            &self.font_families.available_east_asian,
                        )
                    } else {
                        (
                            "font-family-list",
                            "Latin / complex script — in document",
                            &self.font_families.document,
                            &self.font_families.available,
                        )
                    };
                    let mut list = div()
                        .id(list_id)
                        .debug_selector(move || list_id.to_string())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w_72()
                        .max_h(px(260.0))
                        .overflow_y_scroll()
                        .child(div().text_color(rgb(palette::TEXT_HEADING)).child(heading));
                    for family in document {
                        list = list.child(row(family, "doc"));
                    }
                    list = list.child(
                        div()
                            .text_color(rgb(palette::TEXT_HEADING))
                            .child("All fonts"),
                    );
                    for family in available {
                        list = list.child(row(family, "all"));
                    }
                    panel.child(list)
                }
                FontMenu::Size => {
                    let mut row = panel.flex_row().flex_wrap().items_center().gap_2();
                    for size in FONT_SIZES {
                        let active = font.size.is_some_and(|s| (s - size).abs() < 0.01);
                        let label = font_size_label(size);
                        let selector = format!("font-size-{label}");
                        row = row.child(
                            div()
                                .id(selector.clone())
                                .debug_selector(move || selector.clone())
                                .role(Role::MenuItem)
                                .aria_label(format!("Font size {label} points"))
                                .aria_selected(active)
                                .focusable()
                                .tab_stop(true)
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_2()
                                .border_color(gpui::transparent_black())
                                .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                                .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                                .bg(if active {
                                    rgb(palette::CONTROL_ACTIVE_BG)
                                } else {
                                    rgb(palette::CONTROL_BG)
                                })
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                                .child(label)
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    let result = s.doc.borrow_mut().set_font_size(size);
                                    s.apply_font(result, true);
                                    window.focus(&s.focus, cx);
                                    cx.notify();
                                })),
                        );
                    }
                    row
                }
                FontMenu::Color => {
                    let mut row = panel.flex_row().flex_wrap().items_center().gap_2();
                    for (name, color) in FONT_COLORS {
                        let active = font.color == Some(color);
                        let selector = format!("font-color-{name}");
                        let swatch = match color {
                            FontColor::Auto => rgb(0xffffff),
                            FontColor::Rgb(value) => rgb(value),
                        };
                        row = row.child(
                            div()
                                .id(selector.clone())
                                .debug_selector(move || selector.clone())
                                .role(Role::MenuItem)
                                .aria_label(format!("Font color {name}"))
                                .aria_selected(active)
                                .focusable()
                                .tab_stop(true)
                                .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                                .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_2()
                                .border_color(if active { rgb(0xffffff) } else { rgb(0x555555) })
                                .bg(rgb(palette::CONTROL_BG))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                                .child(div().w_4().h_4().rounded_sm().bg(swatch))
                                .child(if active {
                                    format!("✓ {name}")
                                } else {
                                    name.to_string()
                                })
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    let result = s.doc.borrow_mut().set_font_color(color);
                                    s.apply_font(result, true);
                                    window.focus(&s.focus, cx);
                                    cx.notify();
                                })),
                        );
                    }
                    row
                }
            }
        });

        // Table panel row (batch 13), built only when open:
        // the insert picker (hover highlights the rectangle
        // that a click inserts, label states its size) and
        // the row/column/selection controls, disabled
        // honestly when the caret is not in a table.
        let table_menu_row = if self.table_menu {
            let in_table = table_state.is_some();
            let mut picker = div().flex().flex_col().gap_1().child(
                div()
                    .debug_selector(|| "table-picker-label".to_string())
                    .text_color(rgb(palette::TEXT_DIM))
                    .child(table_picker_label(self.table_hover)),
            );
            for row in 1..=TABLE_PICKER_ROWS {
                let mut cells = div().flex().flex_row().gap_1();
                for col in 1..=TABLE_PICKER_COLS {
                    let highlighted = self
                        .table_hover
                        .is_some_and(|(rows, cols)| row <= rows && col <= cols);
                    let selector = format!("table-picker-{row}x{col}");
                    cells = cells.child(
                        div()
                            .id(selector.clone())
                            .debug_selector(move || selector.clone())
                            .role(Role::Button)
                            .aria_label(format!("Insert table {row} rows by {col} columns"))
                            .tooltip(tooltip(format!("Insert table: {row} rows × {col} columns")))
                            .focusable()
                            .tab_stop(true)
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded_sm()
                            .border_1()
                            .border_color(if highlighted {
                                rgb(0x4da3ff)
                            } else {
                                rgb(0x555555)
                            })
                            .bg(if highlighted {
                                rgb(palette::CONTROL_ACTIVE_BG)
                            } else {
                                rgb(palette::CONTROL_BG)
                            })
                            .cursor_pointer()
                            .on_hover(cx.listener(move |s, hovered: &bool, _, cx| {
                                if *hovered {
                                    s.table_hover = Some((row, col));
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |s, _, window, cx| {
                                let result = s.doc.borrow_mut().insert_table(row, col);
                                s.apply_table(result, true);
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                    );
                }
                picker = picker.child(cells);
            }
            let action = |label: &'static str| {
                let (name, tip, _) = control_spec(label);
                let name = if in_table {
                    name
                } else {
                    format!("{name} (unavailable — caret is not in a table)")
                };
                div()
                    .id(label)
                    .debug_selector(move || format!("toolbar-{label}"))
                    .role(Role::Button)
                    .aria_label(name)
                    .aria_description(tip.clone())
                    .focusable()
                    .tab_stop(true)
                    .tooltip(tooltip(tip))
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .bg(rgb(palette::CONTROL_BG))
                    .text_color(if in_table {
                        rgb(palette::TEXT)
                    } else {
                        rgb(palette::TEXT_DISABLED)
                    })
                    .when(in_table, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                    })
                    .child(label)
            };
            let controls = div()
                .flex()
                .flex_col()
                .gap_2()
                .w(px(620.0))
                .child(
                    div()
                        .debug_selector(|| "table-state".to_string())
                        .text_color(rgb(palette::TEXT_DIM))
                        .child(table_state_label(table_state)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            action("Row Above").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().insert_row_above();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Row Below").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().insert_row_below();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Column Left").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().insert_column_left();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Column Right").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().insert_column_right();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Delete Row").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().delete_row();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(action("Delete Column").on_click(cx.listener(
                            |s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().delete_column();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            },
                        ))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            action("Select Cell").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().select_cell();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Select Row").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().select_row();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Select Column").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().select_column();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            action("Select Table").on_click(cx.listener(|s, _, window, cx| {
                                if s.doc.borrow().table_state().is_some() {
                                    let result = s.doc.borrow_mut().select_table();
                                    s.apply_table(result, false);
                                }
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                        ),
                );
            Some(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_4()
                    .px_3()
                    .py_2()
                    .bg(rgb(palette::PANEL_BG))
                    .text_color(rgb(palette::TEXT))
                    .child(picker)
                    .child(controls),
            )
        } else {
            None
        };

        // Proofing panel row (batch 17), built only when
        // open: the built-in language choices for the
        // selection (active one checked; a selection whose
        // language is not built in checks none and the
        // heading says what it is), do-not-check, and the
        // honest scope note — other languages need a
        // dictionary this frontend does not install yet,
        // so they are not offered as if they would proof.
        let proofing_menu_row = if self.proofing_menu {
            let entry = |selector: String,
                         label: String,
                         aria: String,
                         active: bool|
             -> gpui::Stateful<gpui::Div> {
                div()
                    .id(selector.clone())
                    .debug_selector(move || selector.clone())
                    .role(Role::MenuItem)
                    .aria_label(aria)
                    .aria_selected(active)
                    .focusable()
                    .tab_stop(true)
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .bg(if active {
                        rgb(palette::CONTROL_ACTIVE_BG)
                    } else {
                        rgb(palette::CONTROL_BG)
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                    .child(if active {
                        format!("✓ {label}")
                    } else {
                        label
                    })
            };
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .child(
                    div()
                        .debug_selector(|| "proofing-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(format!(
                            "Proofing language — {}",
                            proofing_language_label(&proofing)
                        )),
                );
            for (tag, name) in PROOFING_LANGUAGES {
                let active = !proofing.no_proof
                    && proofing
                        .language
                        .as_deref()
                        .is_some_and(|lang| lang.eq_ignore_ascii_case(tag));
                row = row.child(
                    entry(
                        format!("proofing-language-{tag}"),
                        format!("{name} ({tag})"),
                        format!("Proofing language {name}"),
                        active,
                    )
                    .on_click(cx.listener(move |s, _, window, cx| {
                        let result = s.doc.borrow_mut().set_proofing_language(tag);
                        s.apply_proofing(result);
                        window.focus(&s.focus, cx);
                        cx.notify();
                    })),
                );
            }
            row = row
                .child(
                    entry(
                        "proofing-no-proof".to_string(),
                        "Do not check".to_string(),
                        "Do not check spelling or grammar for the selection".to_string(),
                        proofing.no_proof,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        let current = s.doc.borrow_mut().proofing_state().no_proof;
                        let result = s.doc.borrow_mut().set_no_proof(!current);
                        s.apply_proofing(result);
                        window.focus(&s.focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .text_color(rgb(palette::TEXT_DIM))
                        .child("Applies to the selection · built-in English dictionaries only"),
                );
            Some(row)
        } else {
            None
        };

        // Suggestions panel row (batch 18), built only
        // when open: the issue at the caret, its
        // suggestions as buttons, and — spelling only —
        // Ignore All / Add to Dictionary. No issue at the
        // caret says so; grammar offers suggestions but
        // no ignore/add (its text may span words).
        let suggestions_menu_row = if self.suggestions_menu {
            let issue = self.suggestions_issue();
            let entry =
                |selector: String, label: String, aria: String| -> gpui::Stateful<gpui::Div> {
                    div()
                        .id(selector.clone())
                        .debug_selector(move || selector.clone())
                        .role(Role::MenuItem)
                        .aria_label(aria)
                        .focusable()
                        .tab_stop(true)
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .border_2()
                        .border_color(gpui::transparent_black())
                        .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .bg(rgb(palette::CONTROL_BG))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                        .child(label)
                };
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .child(
                    div()
                        .debug_selector(|| "suggestions-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(suggestions_heading(issue.as_ref())),
                );
            if let Some(issue) = issue {
                if issue.suggestions.is_empty() {
                    row = row.child(
                        div()
                            .debug_selector(|| "suggestions-none".to_string())
                            .text_color(rgb(palette::TEXT_DIM))
                            .child("(no suggestions)"),
                    );
                }
                for (i, suggestion) in issue.suggestions.iter().enumerate() {
                    let expected = issue.text.clone();
                    let suggestion = suggestion.clone();
                    row = row.child(
                        entry(
                            format!("suggestion-{i}"),
                            suggestion.clone(),
                            format!("Replace {:?} with {suggestion:?}", issue.text),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.apply_suggestion_click(&expected, &suggestion);
                            window.focus(&s.focus, cx);
                            cx.notify();
                        })),
                    );
                }
                if issue.kind == ProofingIssueKind::Spelling {
                    let expected = issue.text.clone();
                    row = row.child(
                        entry(
                            "suggestions-ignore".to_string(),
                            "Ignore All".to_string(),
                            format!(
                                "Ignore all occurrences of {:?} for this session",
                                issue.text
                            ),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.ignore_all_click(&expected);
                            window.focus(&s.focus, cx);
                            cx.notify();
                        })),
                    );
                    let expected = issue.text.clone();
                    row = row.child(
                        entry(
                            "suggestions-add".to_string(),
                            "Add to Dictionary".to_string(),
                            format!("Add {:?} to the custom dictionary", issue.text),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.add_to_dictionary_click(&expected);
                            window.focus(&s.focus, cx);
                            cx.notify();
                        })),
                    );
                }
            }
            Some(row)
        } else {
            None
        };

        // Find bar row (batch 11), built only when open.
        let find_button = |label: &'static str, active: bool| {
            let (name, tip, shortcut) = control_spec(label);
            let mut el = div()
                .id(label)
                .debug_selector(move || format!("find-{label}"))
                .role(Role::Button)
                .aria_label(name)
                .aria_description(tip.clone())
                .focusable()
                .tab_stop(true)
                .tooltip(tooltip(tip))
                .px_2()
                .py_1()
                .rounded_md()
                .border_2()
                .border_color(gpui::transparent_black())
                .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                .bg(if active {
                    rgb(palette::CONTROL_ACTIVE_BG)
                } else {
                    rgb(palette::CONTROL_BG)
                })
                .text_color(rgb(palette::TEXT))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                .child(label);
            if let Some(shortcut) = shortcut {
                el = el.aria_keyshortcuts(shortcut);
            }
            if label == "Aa" {
                el = el.aria_toggled(if active {
                    Toggled::True
                } else {
                    Toggled::False
                });
            }
            el
        };
        let field_el = |field: &TextField,
                        placeholder: &'static str,
                        active: bool,
                        selector: &'static str,
                        width: f32| {
            // Non-breaking spaces so leading/trailing spaces
            // in the query stay visible.
            let show = |s: &str| s.replace(' ', "\u{00a0}");
            let mut el = div()
                .id(selector)
                .debug_selector(move || selector.to_string())
                .role(Role::TextInput)
                .aria_label(placeholder)
                .aria_value(field.text.clone())
                .aria_placeholder(placeholder)
                .w(px(width))
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(palette::FIELD_BG))
                .border_1()
                .border_color(if active {
                    rgb(palette::CONTROL_ACTIVE_BG)
                } else {
                    rgb(0x555555)
                })
                .text_color(rgb(palette::FIELD_TEXT))
                .cursor_text()
                .flex()
                .flex_row()
                .items_center()
                .overflow_hidden();
            if field.text.is_empty() {
                el = el.child(
                    div()
                        .text_color(rgb(palette::PLACEHOLDER))
                        .child(if active {
                            format!("│{placeholder}")
                        } else {
                            placeholder.to_string()
                        }),
                );
            } else if let Some(range) = field.selected_range() {
                el = el
                    .child(show(&field.text[..range.start]))
                    .child(
                        div()
                            .bg(rgb(palette::CONTROL_ACTIVE_BG))
                            .child(show(&field.text[range.clone()])),
                    )
                    .child(show(&field.text[range.end..]));
            } else if active {
                el = el.child(format!(
                    "{}│{}",
                    show(&field.text[..field.cursor]),
                    show(&field.text[field.cursor..])
                ));
            } else {
                el = el.child(show(&field.text));
            }
            el
        };
        let find_bar_row = self.find_bar.as_ref().map(|bar| {
            let count_label = find_count_label(&bar.query.text, bar.status);
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .track_focus(&self.find_focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                    // Bar keys never reach the document handler.
                    cx.stop_propagation();
                    s.find_bar_key(ev, window, cx);
                }))
                .child(
                    field_el(
                        &bar.query,
                        "Find",
                        bar.field == FindField::Query,
                        "find-query",
                        224.0,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        if let Some(bar) = &mut s.find_bar {
                            bar.field = FindField::Query;
                        }
                        window.focus(&s.find_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .debug_selector(|| "find-count".to_string())
                        .text_color(rgb(palette::TEXT_DIM))
                        .child(count_label),
                )
                .child(
                    find_button("Prev", false).on_click(cx.listener(|s, _, window, cx| {
                        s.find_step(false);
                        window.focus(&s.find_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    find_button("Next", false).on_click(cx.listener(|s, _, window, cx| {
                        s.find_step(true);
                        window.focus(&s.find_focus, cx);
                        cx.notify();
                    })),
                )
                .child(find_button("Aa", bar.match_case).on_click(cx.listener(
                    |s, _, window, cx| {
                        if let Some(bar) = &mut s.find_bar {
                            bar.match_case = !bar.match_case;
                        }
                        s.find_query_changed();
                        window.focus(&s.find_focus, cx);
                        cx.notify();
                    },
                )));
            if bar.replace_mode {
                row = row
                    .child(
                        field_el(
                            &bar.replacement,
                            "Replace with",
                            bar.field == FindField::Replace,
                            "find-replacement",
                            224.0,
                        )
                        .on_click(cx.listener(|s, _, window, cx| {
                            if let Some(bar) = &mut s.find_bar {
                                bar.field = FindField::Replace;
                            }
                            window.focus(&s.find_focus, cx);
                            cx.notify();
                        })),
                    )
                    .child(find_button("Replace", false).on_click(cx.listener(
                        |s, _, window, cx| {
                            s.find_replace_one();
                            window.focus(&s.find_focus, cx);
                            cx.notify();
                        },
                    )))
                    .child(
                        find_button("All", false).on_click(cx.listener(|s, _, window, cx| {
                            s.find_replace_all();
                            window.focus(&s.find_focus, cx);
                            cx.notify();
                        })),
                    );
            } else {
                row = row.child(find_button("Replace…", false).on_click(cx.listener(
                    |s, _, window, cx| {
                        s.open_find_bar(true, window, cx);
                    },
                )));
            }
            if let Some(message) = &bar.message {
                row = row.child(
                    div()
                        .debug_selector(|| "find-message".to_string())
                        .text_color(rgb(palette::BANNER_TEXT))
                        .child(message.clone()),
                );
            }
            row.child(
                find_button("Close", false).on_click(cx.listener(|s, _, window, cx| {
                    s.close_find_bar(window, cx);
                })),
            )
        });

        // Picture panel row (batch 19), built only when
        // open: targeted size/alt heading, percent and
        // original-size resize, exact width field, alt
        // text field. No single targeted picture (or a
        // stale pin) disables every control honestly —
        // the heading says why, clicks change nothing.
        let picture_panel_row = self.picture_panel.as_ref().map(|panel| {
            let stale = !panel.is_current(&self.doc.borrow());
            let enabled = panel.state.is_some() && !stale;
            let entry =
                |selector: String, label: String, aria: String| -> gpui::Stateful<gpui::Div> {
                    div()
                        .id(selector.clone())
                        .debug_selector(move || selector.clone())
                        .role(Role::Button)
                        .aria_label(if enabled {
                            aria
                        } else {
                            format!("{aria} (unavailable)")
                        })
                        .focusable()
                        .tab_stop(true)
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .border_2()
                        .border_color(gpui::transparent_black())
                        .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .bg(rgb(palette::CONTROL_BG))
                        .text_color(if enabled {
                            rgb(palette::TEXT)
                        } else {
                            rgb(palette::TEXT_DISABLED)
                        })
                        .when(enabled, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                        })
                        .child(label)
                };
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .track_focus(&self.picture_focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                    // Panel keys never reach the document handler.
                    cx.stop_propagation();
                    s.picture_panel_key(ev, window, cx);
                }))
                .child(
                    div()
                        .debug_selector(|| "picture-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(picture_heading(panel.state.as_ref(), stale)),
                );
            for percent in [50.0_f32, 75.0, 125.0, 150.0] {
                row = row.child(
                    entry(
                        format!("picture-scale-{percent:.0}"),
                        format!("{percent:.0}%"),
                        format!("Resize picture to {percent:.0}% of its current size"),
                    )
                    .on_click(cx.listener(move |s, _, window, cx| {
                        if s.picture_panel.as_ref().is_some_and(|p| p.state.is_some()) {
                            s.picture_scale_click(percent);
                        }
                        window.focus(&s.picture_focus, cx);
                        cx.notify();
                    })),
                );
            }
            row = row
                .child(
                    entry(
                        "picture-original".to_string(),
                        "Original size".to_string(),
                        "Restore the picture to its original size".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.picture_panel.as_ref().is_some_and(|p| p.state.is_some()) {
                            s.picture_original_click();
                        }
                        window.focus(&s.picture_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    field_el(
                        &panel.width,
                        "Width (pt)",
                        panel.field == PictureField::Width,
                        "picture-width-field",
                        224.0,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        if let Some(panel) = &mut s.picture_panel {
                            panel.field = PictureField::Width;
                        }
                        window.focus(&s.picture_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "picture-width-apply".to_string(),
                        "Set width".to_string(),
                        "Set the picture width in points, proportions kept".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.picture_panel.as_ref().is_some_and(|p| p.state.is_some()) {
                            s.picture_width_apply();
                        }
                        window.focus(&s.picture_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    field_el(
                        &panel.alt,
                        "Alt text",
                        panel.field == PictureField::Alt,
                        "picture-alt-field",
                        224.0,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        if let Some(panel) = &mut s.picture_panel {
                            panel.field = PictureField::Alt;
                        }
                        window.focus(&s.picture_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "picture-alt-apply".to_string(),
                        "Set alt text".to_string(),
                        "Set the picture alt text".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.picture_panel.as_ref().is_some_and(|p| p.state.is_some()) {
                            s.picture_alt_apply();
                        }
                        window.focus(&s.picture_focus, cx);
                        cx.notify();
                    })),
                );
            row
        });

        // Page setup panel row (batch 20), built only
        // when open: caret-section heading, margin
        // presets + exact margin fields, orientation,
        // columns (equal One/Two/Three, unequal
        // Left/Right, separator line, space field). A
        // stale pin disables every control honestly —
        // the heading says why, clicks change nothing.
        let page_setup_panel_row = self.page_setup_panel.as_ref().map(|panel| {
            let stale = !panel.is_current(&self.doc.borrow());
            let enabled = !stale;
            let state = &panel.state;
            let entry = |selector: String,
                         label: String,
                         aria: String,
                         active: bool|
             -> gpui::Stateful<gpui::Div> {
                div()
                    .id(selector.clone())
                    .debug_selector(move || selector.clone())
                    .role(Role::Button)
                    .aria_label(if enabled {
                        aria
                    } else {
                        format!("{aria} (unavailable)")
                    })
                    .when(
                        !matches!(label.as_str(), "Apply margins" | "Set space"),
                        |el| {
                            el.aria_toggled(if active {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                        },
                    )
                    .focusable()
                    .tab_stop(true)
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .bg(if active {
                        rgb(palette::CONTROL_ACTIVE_BG)
                    } else {
                        rgb(palette::CONTROL_BG)
                    })
                    .text_color(if enabled {
                        rgb(palette::TEXT)
                    } else {
                        rgb(palette::TEXT_DISABLED)
                    })
                    .when(enabled, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                    })
                    .child(if active {
                        format!("✓ {label}")
                    } else {
                        label
                    })
            };
            let group_label =
                |text: &'static str| div().text_color(rgb(palette::TEXT_HEADING)).child(text);
            let mut margins_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(group_label("Margins"));
            for preset in MarginPreset::ALL {
                let [top, bottom, left, right] = preset.margins_pt();
                margins_row = margins_row.child(
                    entry(
                        format!(
                            "page-margins-{}",
                            preset.label().to_lowercase().replace(' ', "-")
                        ),
                        preset.label().to_string(),
                        format!(
                            "{} margins, top {} bottom {} left {} right {} points{}",
                            preset.label(),
                            pt_label(top),
                            pt_label(bottom),
                            pt_label(left),
                            pt_label(right),
                            if preset == MarginPreset::Mirrored {
                                ", mirror margins on"
                            } else {
                                ""
                            },
                        ),
                        state.margin_preset() == Some(preset),
                    )
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.margin_preset_click(preset);
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                );
            }
            let margin_field = |field: &TextField,
                                label: &'static str,
                                aria: &'static str,
                                kind: PageSetupField,
                                selector: &'static str| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().text_color(rgb(palette::TEXT_DIM)).child(label))
                    .child(
                        field_el(field, aria, panel.field == kind, selector, 72.0).on_click(
                            cx.listener(move |s, _, window, cx| {
                                if let Some(panel) = &mut s.page_setup_panel {
                                    panel.field = kind;
                                }
                                window.focus(&s.page_setup_focus, cx);
                                cx.notify();
                            }),
                        ),
                    )
            };
            let exact_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(margin_field(
                    &panel.top,
                    "Top",
                    "Top margin (pt)",
                    PageSetupField::Top,
                    "page-margin-top-field",
                ))
                .child(margin_field(
                    &panel.bottom,
                    "Bottom",
                    "Bottom margin (pt)",
                    PageSetupField::Bottom,
                    "page-margin-bottom-field",
                ))
                .child(margin_field(
                    &panel.left,
                    "Left",
                    "Left margin (pt)",
                    PageSetupField::Left,
                    "page-margin-left-field",
                ))
                .child(margin_field(
                    &panel.right,
                    "Right",
                    "Right margin (pt)",
                    PageSetupField::Right,
                    "page-margin-right-field",
                ))
                .child(div().text_color(rgb(palette::TEXT_DIM)).child("pt"))
                .child(
                    entry(
                        "page-margins-apply".to_string(),
                        "Apply margins".to_string(),
                        "Apply the exact margins in points".to_string(),
                        false,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.margins_apply();
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                );
            let mut layout_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(group_label("Orientation"))
                .child(
                    entry(
                        "page-orientation-portrait".to_string(),
                        "Portrait".to_string(),
                        "Portrait orientation".to_string(),
                        !state.landscape,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.orientation_click(false);
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "page-orientation-landscape".to_string(),
                        "Landscape".to_string(),
                        "Landscape orientation".to_string(),
                        state.landscape,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.orientation_click(true);
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                )
                .child(group_label("Columns"));
            for (count, label) in [(1_u32, "One"), (2, "Two"), (3, "Three")] {
                layout_row = layout_row.child(
                    entry(
                        format!("page-columns-{count}"),
                        label.to_string(),
                        format!("{label} equal column{}", if count == 1 { "" } else { "s" }),
                        state.columns == count && !state.columns_unequal,
                    )
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.columns_click(count);
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                );
            }
            layout_row = layout_row
                .child(
                    entry(
                        "page-columns-left".to_string(),
                        "Left".to_string(),
                        "Two columns, narrow left".to_string(),
                        state.columns_unequal && state.columns_narrow_left == Some(true),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.columns_unequal_click(true);
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "page-columns-right".to_string(),
                        "Right".to_string(),
                        "Two columns, narrow right".to_string(),
                        state.columns_unequal && state.columns_narrow_left == Some(false),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.columns_unequal_click(false);
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "page-columns-separator".to_string(),
                        "Separator".to_string(),
                        "Line between columns".to_string(),
                        state.column_separator,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.column_separator_click();
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                )
                .child(margin_field(
                    &panel.space,
                    "Space",
                    "Column space (pt)",
                    PageSetupField::Space,
                    "page-column-space-field",
                ))
                .child(div().text_color(rgb(palette::TEXT_DIM)).child("pt"))
                .child(
                    entry(
                        "page-column-space-apply".to_string(),
                        "Set space".to_string(),
                        "Set the space between equal columns in points".to_string(),
                        false,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.column_space_apply();
                        window.focus(&s.page_setup_focus, cx);
                        cx.notify();
                    })),
                );
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .track_focus(&self.page_setup_focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                    // Panel keys never reach the document handler.
                    cx.stop_propagation();
                    s.page_setup_panel_key(ev, window, cx);
                }))
                .child(
                    div()
                        .debug_selector(|| "page-setup-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(page_setup_heading(state, stale)),
                )
                .child(margins_row)
                .child(exact_row)
                .child(layout_row)
        });

        // Comments panel row (batch 21), built only when
        // open: heading, Previous/Next anchor navigation,
        // one row per comment/reply (capped, with the
        // remainder counted honestly) with Reply / Edit /
        // Resolve / Delete, and the field whose mode the
        // row buttons arm. A stale pin disables every
        // control — the heading says why, clicks change
        // nothing.
        let comments_panel_row = self.comments_panel.as_ref().map(|panel| {
            let stale = !panel.is_current(&self.doc.borrow());
            let enabled = !stale;
            let entry =
                |selector: String, label: String, aria: String| -> gpui::Stateful<gpui::Div> {
                    div()
                        .id(selector.clone())
                        .debug_selector(move || selector.clone())
                        .role(Role::Button)
                        .aria_label(if enabled {
                            aria
                        } else {
                            format!("{aria} (unavailable)")
                        })
                        .focusable()
                        .tab_stop(true)
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .border_2()
                        .border_color(gpui::transparent_black())
                        .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .bg(rgb(palette::CONTROL_BG))
                        .text_color(if enabled {
                            rgb(palette::TEXT)
                        } else {
                            rgb(palette::TEXT_DISABLED)
                        })
                        .when(enabled, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                        })
                        .child(label)
                };
            let nav_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    entry(
                        "comment-previous".to_string(),
                        "Previous".to_string(),
                        "Previous comment".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.comment_navigate_click(false);
                        window.focus(&s.comments_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "comment-next".to_string(),
                        "Next".to_string(),
                        "Next comment".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.comment_navigate_click(true);
                        window.focus(&s.comments_focus, cx);
                        cx.notify();
                    })),
                );
            const MAX_COMMENT_ROWS: usize = 50;
            let mut list = div().flex().flex_col().gap_1();
            for comment in panel.entries.iter().take(MAX_COMMENT_ROWS) {
                let id = comment.id;
                let label = comment_entry_label(comment);
                let row = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(comment.parent.is_some(), |el| el.pl_6())
                    .child(
                        div()
                            .debug_selector(move || format!("comment-entry-{id}"))
                            .text_color(if comment.thread_resolved {
                                rgb(palette::TEXT_DIM)
                            } else {
                                rgb(palette::TEXT)
                            })
                            .child(label),
                    )
                    .child(
                        entry(
                            format!("comment-reply-{id}"),
                            "Reply".to_string(),
                            format!("Reply to comment {id}"),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.comment_mode_click(CommentFieldMode::Reply(id));
                            window.focus(&s.comments_focus, cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        entry(
                            format!("comment-edit-{id}"),
                            "Edit".to_string(),
                            format!("Edit comment {id}"),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.comment_mode_click(CommentFieldMode::Edit(id));
                            window.focus(&s.comments_focus, cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        entry(
                            // The selector carries the
                            // rendered label (Dot PR #39
                            // P3), like `toolbar-{label}`:
                            // a test can then assert the
                            // button a user sees says
                            // Reopen, not only that the
                            // label function would.
                            format!(
                                "comment-resolve-{id}-{}",
                                comment_toggle_label(comment).to_lowercase()
                            ),
                            comment_toggle_label(comment).to_string(),
                            format!("{} comment thread {id}", comment_toggle_label(comment)),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.comment_resolve_click(id);
                            window.focus(&s.comments_focus, cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        entry(
                            format!("comment-delete-{id}"),
                            "Delete".to_string(),
                            format!("Delete comment {id} with its replies"),
                        )
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.comment_delete_click(id);
                            window.focus(&s.comments_focus, cx);
                            cx.notify();
                        })),
                    );
                list = list.child(row);
            }
            if panel.entries.len() > MAX_COMMENT_ROWS {
                list = list.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                    "… and {} more comments (first {MAX_COMMENT_ROWS} shown)",
                    panel.entries.len() - MAX_COMMENT_ROWS
                )));
            }
            let field_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    field_el(
                        &panel.field,
                        match panel.mode {
                            CommentFieldMode::Add => "New comment",
                            CommentFieldMode::Reply(_) => "Reply",
                            CommentFieldMode::Edit(_) => "Edit comment",
                        },
                        true,
                        "comment-field",
                        420.0,
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        window.focus(&s.comments_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "comment-apply".to_string(),
                        panel.mode.apply_label().to_string(),
                        format!("{} (Enter)", panel.mode.apply_label()),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.comment_field_apply();
                        window.focus(&s.comments_focus, cx);
                        cx.notify();
                    })),
                )
                .when(panel.mode != CommentFieldMode::Add, |el| {
                    el.child(
                        entry(
                            "comment-mode-cancel".to_string(),
                            "Cancel".to_string(),
                            "Cancel reply/edit, back to a new comment".to_string(),
                        )
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.comment_mode_click(CommentFieldMode::Add);
                            window.focus(&s.comments_focus, cx);
                            cx.notify();
                        })),
                    )
                });
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .track_focus(&self.comments_focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                    // Panel keys never reach the document handler.
                    cx.stop_propagation();
                    s.comments_panel_key(ev, window, cx);
                }))
                .child(
                    div()
                        .debug_selector(|| "comments-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(comments_heading(&panel.entries, stale)),
                )
                .child(nav_row)
                .child(list)
                .child(field_row)
        });

        // Changes panel row (batch 22), built only when
        // open: heading, Previous/Next change navigation,
        // Accept/Reject this change (and move to the
        // next) or all of them, and one row per tracked
        // change in the body (capped, with the remainder
        // counted honestly). Rows carry no per-row
        // Accept: changes have no id, and a style or
        // table change can only be resolved as the
        // navigated target — Previous/Next plus Accept is
        // the honest path. A stale pin disables every
        // control — the heading says why, clicks change
        // nothing.
        let changes_panel_row = self.changes_panel.as_ref().map(|panel| {
            let stale = !panel.is_current(&self.doc.borrow());
            let enabled = !stale;
            let entry =
                |selector: String, label: String, aria: String| -> gpui::Stateful<gpui::Div> {
                    div()
                        .id(selector.clone())
                        .debug_selector(move || selector.clone())
                        .role(Role::Button)
                        .aria_label(if enabled {
                            aria
                        } else {
                            format!("{aria} (unavailable)")
                        })
                        .focusable()
                        .tab_stop(true)
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .border_2()
                        .border_color(gpui::transparent_black())
                        .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                        .bg(rgb(palette::CONTROL_BG))
                        .text_color(if enabled {
                            rgb(palette::TEXT)
                        } else {
                            rgb(palette::TEXT_DISABLED)
                        })
                        .when(enabled, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                        })
                        .child(label)
                };
            let actions_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    entry(
                        "change-previous".to_string(),
                        "Previous".to_string(),
                        "Previous tracked change".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.change_navigate_click(false);
                        window.focus(&s.changes_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "change-next".to_string(),
                        "Next".to_string(),
                        "Next tracked change".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.change_navigate_click(true);
                        window.focus(&s.changes_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "change-accept".to_string(),
                        "Accept".to_string(),
                        "Accept this change and move to the next".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.change_resolve_click(true, false);
                        window.focus(&s.changes_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "change-reject".to_string(),
                        "Reject".to_string(),
                        "Reject this change and move to the next".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.change_resolve_click(false, false);
                        window.focus(&s.changes_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "change-accept-all".to_string(),
                        "Accept all".to_string(),
                        "Accept all tracked changes in the document".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.change_resolve_click(true, true);
                        window.focus(&s.changes_focus, cx);
                        cx.notify();
                    })),
                )
                .child(
                    entry(
                        "change-reject-all".to_string(),
                        "Reject all".to_string(),
                        "Reject all tracked changes in the document".to_string(),
                    )
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.change_resolve_click(false, true);
                        window.focus(&s.changes_focus, cx);
                        cx.notify();
                    })),
                );
            const MAX_CHANGE_ROWS: usize = 50;
            let mut list = div().flex().flex_col().gap_1();
            for (index, change) in panel.entries.iter().take(MAX_CHANGE_ROWS).enumerate() {
                // The targeted row is marked (Dot PR #39
                // P2): collapsed-anchor revisions share
                // their anchor, so the panel itself must
                // say which one Accept would resolve. The
                // selector carries the mark, like the
                // toolbar selectors carry their label.
                let targeted = panel.target == Some(index);
                list = list.child(
                    div()
                        .debug_selector(move || {
                            if targeted {
                                format!("change-entry-{index}-target")
                            } else {
                                format!("change-entry-{index}")
                            }
                        })
                        .text_color(rgb(if targeted {
                            palette::TEXT_HEADING
                        } else {
                            palette::TEXT
                        }))
                        .child(if targeted {
                            format!("▸ {}", change_entry_label(change))
                        } else {
                            change_entry_label(change)
                        }),
                );
            }
            if panel.entries.len() > MAX_CHANGE_ROWS {
                list = list.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                    "… and {} more changes (first {MAX_CHANGE_ROWS} shown)",
                    panel.entries.len() - MAX_CHANGE_ROWS
                )));
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .track_focus(&self.changes_focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                    // Panel keys never reach the document handler.
                    cx.stop_propagation();
                    s.changes_panel_key(ev, window, cx);
                }))
                .child(
                    div()
                        .debug_selector(|| "changes-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(changes_heading(&panel.entries, panel.tracking, stale)),
                )
                .child(actions_row)
                .child(list)
        });

        // Links panel row (batch 23), built only when
        // open: one panel, thirteen modes. Link: display
        // text + address fields, Apply / Remove, and
        // place-in-document targets (top, headings,
        // bookmarks — capped, remainder counted).
        // Bookmark: name field + Add, one row per body
        // bookmark with Go / Delete. TOC: level choice,
        // Insert-or-Replace / Update / Remove. Caption
        // and Cross-ref (batch 24), Figures and Index
        // (batch 25), Sources (batch 26), Authorities
        // (batch 27), and Equations (batch 28) follow
        // the same shape. A stale pin
        // disables every control — the heading says why,
        // clicks change nothing.
        let links_panel_row = self.links_panel.as_ref().map(|panel| {
            let stale = !panel.is_current(&self.doc.borrow());
            let entry = |selector: String,
                         label: String,
                         aria: String,
                         enabled: bool|
             -> gpui::Stateful<gpui::Div> {
                let enabled = enabled && !stale;
                div()
                    .id(selector.clone())
                    .debug_selector(move || selector.clone())
                    .role(Role::Button)
                    .aria_label(if enabled {
                        aria
                    } else {
                        format!("{aria} (unavailable)")
                    })
                    .focusable()
                    .tab_stop(true)
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                    .bg(rgb(palette::CONTROL_BG))
                    .text_color(if enabled {
                        rgb(palette::TEXT)
                    } else {
                        rgb(palette::TEXT_DISABLED)
                    })
                    .when(enabled, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                    })
                    .child(label)
            };
            let body = match panel.mode {
                LinksMode::Link => {
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                "Text to display",
                                panel.field == LinksField::Text,
                                "link-text-field",
                                260.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Text;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            field_el(
                                &panel.address,
                                "Address",
                                panel.field == LinksField::Address,
                                "link-address-field",
                                340.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Address;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "link-apply".to_string(),
                                "Apply link".to_string(),
                                "Apply link to the selection (Enter)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.link_apply_click(None);
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "link-remove".to_string(),
                                "Remove link".to_string(),
                                "Remove the hyperlink, keep the text".to_string(),
                                panel.link_state != LinkState::None,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.link_remove_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    const MAX_PLACE_ROWS: usize = 20;
                    let mut places = div().flex().flex_col().gap_1().child(
                        div()
                            .text_color(rgb(palette::TEXT_HEADING))
                            .child("Place in this document:"),
                    );
                    places = places.child(
                        div().flex().flex_row().items_center().gap_2().child(
                            entry(
                                "link-place-top".to_string(),
                                "Top of the Document".to_string(),
                                "Link to the top of the document".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.link_apply_click(Some(LinkDestination::Top));
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        ),
                    );
                    for heading in panel.targets.headings.iter().take(MAX_PLACE_ROWS) {
                        let block = heading.block;
                        let label = heading_target_label(heading.level, &heading.text);
                        places = places.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .when(heading.level > 1, |el| el.pl_6())
                                .child(
                                    entry(
                                        format!("link-heading-{block}"),
                                        label.clone(),
                                        format!("Link to heading {label}"),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, window, cx| {
                                            s.link_apply_click(Some(LinkDestination::Heading(
                                                block,
                                            )));
                                            window.focus(&s.links_focus, cx);
                                            cx.notify();
                                        },
                                    )),
                                ),
                        );
                    }
                    if panel.targets.headings.len() > MAX_PLACE_ROWS {
                        places =
                            places.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                                "… and {} more headings (first {MAX_PLACE_ROWS} shown)",
                                panel.targets.headings.len() - MAX_PLACE_ROWS
                            )));
                    }
                    for name in panel.targets.bookmarks.iter().take(MAX_PLACE_ROWS) {
                        let target = name.clone();
                        places = places.child(
                            div().flex().flex_row().items_center().gap_2().child(
                                entry(
                                    format!("link-bookmark-{name}"),
                                    format!("Bookmark: {name}"),
                                    format!("Link to bookmark {name}"),
                                    true,
                                )
                                .on_click(cx.listener(
                                    move |s, _, window, cx| {
                                        s.link_apply_click(Some(LinkDestination::Bookmark(
                                            target.clone(),
                                        )));
                                        window.focus(&s.links_focus, cx);
                                        cx.notify();
                                    },
                                )),
                            ),
                        );
                    }
                    if panel.targets.bookmarks.len() > MAX_PLACE_ROWS {
                        places =
                            places.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                                "… and {} more bookmarks (first {MAX_PLACE_ROWS} shown)",
                                panel.targets.bookmarks.len() - MAX_PLACE_ROWS
                            )));
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(fields_row)
                        .child(places)
                }
                LinksMode::Bookmark => {
                    let field_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.name,
                                "Bookmark name",
                                panel.field == LinksField::Name,
                                "bookmark-name-field",
                                300.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Name;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "bookmark-add".to_string(),
                                "Add bookmark".to_string(),
                                "Bookmark the selection under this name (Enter)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.bookmark_add_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Letters, numbers, underscores; starts with a letter; 40 max. \
                             Re-adding a name moves it.",
                        ));
                    const MAX_BOOKMARK_ROWS: usize = 50;
                    let mut list = div().flex().flex_col().gap_1();
                    if panel.targets.bookmarks.is_empty() {
                        list = list.child(
                            div()
                                .text_color(rgb(palette::TEXT_DIM))
                                .child("No bookmarks in the body yet."),
                        );
                    }
                    for name in panel.targets.bookmarks.iter().take(MAX_BOOKMARK_ROWS) {
                        let go_name = name.clone();
                        let delete_name = name.clone();
                        list = list.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .debug_selector({
                                            let selector = format!("bookmark-entry-{name}");
                                            move || selector.clone()
                                        })
                                        .child(name.clone()),
                                )
                                .child(
                                    entry(
                                        format!("bookmark-go-{name}"),
                                        "Go".to_string(),
                                        format!("Go to bookmark {name}, select its text"),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, window, cx| {
                                            s.bookmark_goto_click(&go_name);
                                            window.focus(&s.links_focus, cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    entry(
                                        format!("bookmark-delete-{name}"),
                                        "Delete".to_string(),
                                        format!("Delete bookmark {name}, keep its text"),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, window, cx| {
                                            s.bookmark_delete_click(&delete_name);
                                            window.focus(&s.links_focus, cx);
                                            cx.notify();
                                        },
                                    )),
                                ),
                        );
                    }
                    if panel.targets.bookmarks.len() > MAX_BOOKMARK_ROWS {
                        list = list.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                            "… and {} more bookmarks (first {MAX_BOOKMARK_ROWS} shown)",
                            panel.targets.bookmarks.len() - MAX_BOOKMARK_ROWS
                        )));
                    }
                    div().flex().flex_col().gap_2().child(field_row).child(list)
                }
                LinksMode::Toc => {
                    let mut levels_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Levels:"));
                    for level in 1..=4u8 {
                        let active = panel.levels == level;
                        levels_row = levels_row.child(
                            entry(
                                format!("toc-level-{level}"),
                                if active {
                                    format!("✓ 1–{level}")
                                } else {
                                    format!("1–{level}")
                                },
                                format!("Table of contents heading levels 1 to {level}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.levels = level;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    let actions_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "toc-insert".to_string(),
                                if panel.has_toc {
                                    "Replace TOC".to_string()
                                } else {
                                    "Insert TOC".to_string()
                                },
                                if panel.has_toc {
                                    "Replace the table of contents where it stands".to_string()
                                } else {
                                    "Insert a table of contents at the caret".to_string()
                                },
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.toc_insert_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "toc-update".to_string(),
                                "Update TOC".to_string(),
                                "Rebuild table of contents entries and page numbers".to_string(),
                                panel.has_toc,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.toc_update_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "toc-remove".to_string(),
                                "Remove TOC".to_string(),
                                "Remove the table of contents, title and entries".to_string(),
                                panel.has_toc,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.toc_remove_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Entries collect heading styles, hyperlinked, with page numbers.",
                        ));
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(levels_row)
                        .child(actions_row)
                }
                LinksMode::Caption => {
                    // Label row: Figure / Table / Equation,
                    // labels already in use, and a custom
                    // label (Word's New Label) typed in the
                    // field below.
                    let mut label_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Label:"));
                    let mut labels = vec![
                        "Figure".to_string(),
                        "Table".to_string(),
                        "Equation".to_string(),
                    ];
                    for label in &panel.caption_labels {
                        if !labels.contains(label) {
                            labels.push(label.clone());
                        }
                    }
                    const MAX_LABELS: usize = 13;
                    for label in labels.iter().take(MAX_LABELS) {
                        let active = !panel.caption_custom_label && &panel.caption_label == label;
                        let choice = label.clone();
                        label_row = label_row.child(
                            entry(
                                format!("caption-label-{label}"),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.clone()
                                },
                                format!("Caption label {label}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.caption_label = choice.clone();
                                        panel.caption_custom_label = false;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    if labels.len() > MAX_LABELS {
                        label_row = label_row.child(
                            div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                                "… and {} more labels (first {MAX_LABELS} shown)",
                                labels.len() - MAX_LABELS
                            )),
                        );
                    }
                    label_row = label_row.child(
                        entry(
                            "caption-label-custom".to_string(),
                            if panel.caption_custom_label {
                                "✓ New label".to_string()
                            } else {
                                "New label".to_string()
                            },
                            "Caption label of your own, typed in the field below".to_string(),
                            true,
                        )
                        .on_click(cx.listener(|s, _, window, cx| {
                            if let Some(panel) = &mut s.links_panel {
                                panel.caption_custom_label = true;
                                panel.field = LinksField::Name;
                            }
                            window.focus(&s.links_focus, cx);
                            cx.notify();
                        })),
                    );
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.name,
                                "New label",
                                panel.field == LinksField::Name,
                                "caption-custom-label-field",
                                180.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.caption_custom_label = true;
                                        panel.field = LinksField::Name;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            field_el(
                                &panel.text,
                                "Caption text",
                                panel.field == LinksField::Text,
                                "caption-text-field",
                                340.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Text;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "caption-insert".to_string(),
                                "Insert caption".to_string(),
                                "Insert the caption at the caret (Enter)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.caption_insert_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "update-fields".to_string(),
                                "Update fields".to_string(),
                                "Update caption numbers, cross-references, and tables of contents"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.update_fields_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    // Position, exclude-label, number
                    // format, chapter number + separator.
                    let mut options_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Position:"));
                    for (above, selector, label) in [
                        (false, "caption-position-below", "Below"),
                        (true, "caption-position-above", "Above"),
                    ] {
                        let active = panel.caption_above == above;
                        options_row = options_row.child(
                            entry(
                                selector.to_string(),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.to_string()
                                },
                                format!("Caption {label} the caret paragraph, table, or object"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.caption_above = above;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    options_row = options_row
                        .child(
                            entry(
                                "caption-exclude-label".to_string(),
                                if panel.caption_exclude_label {
                                    "✓ Exclude label".to_string()
                                } else {
                                    "Exclude label".to_string()
                                },
                                "Show only the number, without the label".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.caption_exclude_label = !panel.caption_exclude_label;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(div().child("Number:"));
                    for (index, format) in CaptionFormat::ALL.iter().enumerate() {
                        let format = *format;
                        let active = panel.caption_format == format;
                        options_row = options_row.child(
                            entry(
                                format!("caption-format-{index}"),
                                if active {
                                    format!("✓ {}", format.label())
                                } else {
                                    format.label().to_string()
                                },
                                format!("Caption number format {}", format.label()),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.caption_format = format;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    let mut chapter_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Chapter number:"));
                    for level in 0..=3u8 {
                        let active = panel.caption_chapter == level;
                        let label = if level == 0 {
                            "None".to_string()
                        } else {
                            format!("Heading {level}")
                        };
                        chapter_row = chapter_row.child(
                            entry(
                                format!("caption-chapter-{level}"),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.clone()
                                },
                                format!("Caption chapter number: {label}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.caption_chapter = level;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    if panel.caption_chapter > 0 {
                        chapter_row = chapter_row.child(div().child("Separator:"));
                        for (index, separator) in ["-", ".", ":", "—", "–"].iter().enumerate() {
                            let separator = separator.to_string();
                            let active = panel.caption_separator == separator;
                            let choice = separator.clone();
                            chapter_row = chapter_row.child(
                                entry(
                                    format!("caption-separator-{index}"),
                                    if active {
                                        format!("✓ {separator}")
                                    } else {
                                        separator.clone()
                                    },
                                    format!("Chapter separator {separator}"),
                                    true,
                                )
                                .on_click(cx.listener(
                                    move |s, _, window, cx| {
                                        if let Some(panel) = &mut s.links_panel {
                                            panel.caption_separator = choice.clone();
                                        }
                                        window.focus(&s.links_focus, cx);
                                        cx.notify();
                                    },
                                )),
                            );
                        }
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(label_row)
                        .child(fields_row)
                        .child(options_row)
                        .child(chapter_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Following captions of the label renumber. \
                             Captions insert from the body text.",
                        ))
                }
                LinksMode::Xref => {
                    // Reference type row: headings,
                    // bookmarks, caption labels (the three
                    // built in, plus labels in use).
                    let mut kinds = vec![
                        CrossRefKind::Heading,
                        CrossRefKind::Bookmark,
                        CrossRefKind::Caption("Figure".to_string()),
                        CrossRefKind::Caption("Table".to_string()),
                        CrossRefKind::Caption("Equation".to_string()),
                    ];
                    for label in &panel.caption_labels {
                        let kind = CrossRefKind::Caption(label.clone());
                        if !kinds.contains(&kind) {
                            kinds.push(kind);
                        }
                    }
                    const MAX_KINDS: usize = 15;
                    let mut kind_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Reference type:"));
                    for (index, kind) in kinds.iter().take(MAX_KINDS).enumerate() {
                        let active = &panel.xref_kind == kind;
                        let choice = kind.clone();
                        let label = kind.label();
                        kind_row = kind_row.child(
                            entry(
                                format!("xref-kind-{index}"),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.clone()
                                },
                                format!("Cross-reference to: {label}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    let targets = s.doc.borrow().cross_ref_targets(&choice);
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.xref_kind = choice.clone();
                                        panel.xref_targets = targets;
                                        // Label-and-number is
                                        // captions only.
                                        if panel.xref_show == CrossRefShow::Number
                                            && !matches!(panel.xref_kind, CrossRefKind::Caption(_))
                                        {
                                            panel.xref_show = CrossRefShow::Text;
                                        }
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    if kinds.len() > MAX_KINDS {
                        kind_row = kind_row.child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            format!(
                                "… and {} more labels (first {MAX_KINDS} shown)",
                                kinds.len() - MAX_KINDS
                            ),
                        ));
                    }
                    // What it shows: entire text/caption,
                    // page number, label-and-number
                    // (captions only — disabled otherwise,
                    // never silently mapped).
                    let caption_kind = matches!(panel.xref_kind, CrossRefKind::Caption(_));
                    let mut show_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Insert reference to:"));
                    for (show, selector, label, enabled) in [
                        (
                            CrossRefShow::Text,
                            "xref-show-text",
                            if caption_kind {
                                "Entire caption"
                            } else {
                                "Entire text"
                            },
                            true,
                        ),
                        (CrossRefShow::Page, "xref-show-page", "Page number", true),
                        (
                            CrossRefShow::Number,
                            "xref-show-number",
                            "Only label and number",
                            caption_kind,
                        ),
                    ] {
                        let active = panel.xref_show == show;
                        show_row = show_row.child(
                            entry(
                                selector.to_string(),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.to_string()
                                },
                                format!("Cross-reference shows: {label}"),
                                enabled,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if enabled && let Some(panel) = &mut s.links_panel {
                                        panel.xref_show = show;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    show_row = show_row.child(
                        entry(
                            "update-fields".to_string(),
                            "Update fields".to_string(),
                            "Update caption numbers, cross-references, and tables of contents"
                                .to_string(),
                            true,
                        )
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.update_fields_click();
                            window.focus(&s.links_focus, cx);
                            cx.notify();
                        })),
                    );
                    const MAX_XREF_ROWS: usize = 50;
                    let mut list = div().flex().flex_col().gap_1();
                    if panel.xref_targets.is_empty() {
                        list = list.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                            "No {} targets in the body yet.",
                            panel.xref_kind.label()
                        )));
                    }
                    for (index, target) in panel.xref_targets.iter().take(MAX_XREF_ROWS).enumerate()
                    {
                        let ambiguous = !DocumentView::cross_ref_target_unambiguous(
                            &panel.xref_targets,
                            target,
                        );
                        let label: String = target.chars().take(80).collect();
                        let label = label.replace('\n', " ");
                        let choice = target.clone();
                        list = list.child(
                            div().flex().flex_row().items_center().gap_2().child(
                                entry(
                                    format!("xref-target-{index}"),
                                    if ambiguous {
                                        format!("{label} (ambiguous)")
                                    } else {
                                        label.clone()
                                    },
                                    if ambiguous {
                                        format!(
                                            "{label} matches more than one target — \
                                             rename or edit one first"
                                        )
                                    } else {
                                        format!("Insert cross-reference to {label}")
                                    },
                                    !ambiguous,
                                )
                                .on_click(cx.listener(
                                    move |s, _, window, cx| {
                                        s.xref_insert_click(&choice);
                                        window.focus(&s.links_focus, cx);
                                        cx.notify();
                                    },
                                )),
                            ),
                        );
                    }
                    if panel.xref_targets.len() > MAX_XREF_ROWS {
                        list = list.child(div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                            "… and {} more targets (first {MAX_XREF_ROWS} shown)",
                            panel.xref_targets.len() - MAX_XREF_ROWS
                        )));
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(kind_row)
                        .child(show_row)
                        .child(list)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Inserting replaces the selection. \
                             Ambiguous targets stay disabled until renamed.",
                        ))
                }
                LinksMode::Figures => {
                    // Label row: Figure / Table / Equation,
                    // labels already in use, and a custom
                    // label typed in the field below — the
                    // caption panel's row, for the table
                    // that lists that label's captions.
                    let blocked = panel.figures_state.locked || panel.figures_state.unreachable;
                    let mut label_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Caption label:"));
                    let mut labels = vec![
                        "Figure".to_string(),
                        "Table".to_string(),
                        "Equation".to_string(),
                    ];
                    for label in &panel.caption_labels {
                        if !labels.contains(label) {
                            labels.push(label.clone());
                        }
                    }
                    const MAX_FIGURE_LABELS: usize = 13;
                    for label in labels.iter().take(MAX_FIGURE_LABELS) {
                        let active = !panel.figures_custom_label && &panel.figures_label == label;
                        let choice = label.clone();
                        label_row = label_row.child(
                            entry(
                                format!("figures-label-{label}"),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.clone()
                                },
                                format!("Table of figures caption label {label}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.figures_label = choice.clone();
                                        panel.figures_custom_label = false;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    if labels.len() > MAX_FIGURE_LABELS {
                        label_row = label_row.child(
                            div().text_color(rgb(palette::TEXT_DIM)).child(format!(
                                "… and {} more labels (first {MAX_FIGURE_LABELS} shown)",
                                labels.len() - MAX_FIGURE_LABELS
                            )),
                        );
                    }
                    label_row = label_row.child(
                        entry(
                            "figures-label-custom".to_string(),
                            if panel.figures_custom_label {
                                "✓ New label".to_string()
                            } else {
                                "New label".to_string()
                            },
                            "Table of figures caption label of your own, typed in the field below"
                                .to_string(),
                            true,
                        )
                        .on_click(cx.listener(|s, _, window, cx| {
                            if let Some(panel) = &mut s.links_panel {
                                panel.figures_custom_label = true;
                                panel.field = LinksField::Name;
                            }
                            window.focus(&s.links_focus, cx);
                            cx.notify();
                        })),
                    );
                    let actions_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.name,
                                "New label",
                                panel.field == LinksField::Name,
                                "figures-custom-label-field",
                                180.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.figures_custom_label = true;
                                        panel.field = LinksField::Name;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "figures-insert".to_string(),
                                "Insert table of figures".to_string(),
                                "Insert a table of figures at the caret (Enter)".to_string(),
                                !blocked,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.figures_insert_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "figures-update".to_string(),
                                "Update table of figures".to_string(),
                                "Rebuild table of figures entries and page numbers".to_string(),
                                !blocked && !panel.figures_state.labels.is_empty(),
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.figures_update_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    // Include-label, page numbers, and —
                    // only where they take effect, disabled
                    // rather than silently mapped otherwise
                    // — right-align and tab leader.
                    let mut options_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "figures-include-label".to_string(),
                                if panel.figures_include_label {
                                    "✓ Include label and number".to_string()
                                } else {
                                    "Include label and number".to_string()
                                },
                                "Entries show the caption label and number".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.figures_include_label = !panel.figures_include_label;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "figures-page-numbers".to_string(),
                                if panel.figures_page_numbers {
                                    "✓ Show page numbers".to_string()
                                } else {
                                    "Show page numbers".to_string()
                                },
                                "Entries show the caption page number".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.figures_page_numbers = !panel.figures_page_numbers;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "figures-right-align".to_string(),
                                if panel.figures_right_align {
                                    "✓ Right align page numbers".to_string()
                                } else {
                                    "Right align page numbers".to_string()
                                },
                                "Page numbers right-aligned with a tab leader".to_string(),
                                panel.figures_page_numbers,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel
                                        && panel.figures_page_numbers
                                    {
                                        panel.figures_right_align = !panel.figures_right_align;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(div().child("Tab leader:"));
                    for (index, leader) in ListTabLeader::ALL.iter().enumerate() {
                        let leader = *leader;
                        let active = panel.figures_leader == leader;
                        let enabled = panel.figures_page_numbers && panel.figures_right_align;
                        options_row = options_row.child(
                            entry(
                                format!("figures-leader-{index}"),
                                if active {
                                    format!("✓ {}", leader.label())
                                } else {
                                    leader.label().to_string()
                                },
                                format!("Table of figures tab leader {}", leader.label()),
                                enabled,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel
                                        && panel.figures_page_numbers
                                        && panel.figures_right_align
                                    {
                                        panel.figures_leader = leader;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(label_row)
                        .child(actions_row)
                        .child(options_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Entries collect that label's captions. Inserting adds \
                             another table; Update fields does not rebuild it — \
                             use Update table of figures.",
                        ))
                }
                LinksMode::Index => {
                    let blocked = panel.index_state.locked || panel.index_state.unreachable;
                    // Mark-entry fields: entry, subentry,
                    // cross-reference, and the page-range
                    // bookmark choices (a cross-reference
                    // and a bookmark together refuse at
                    // Mark entry — the engine would drop
                    // the bookmark — with the reason as
                    // the status).
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                "Main entry",
                                panel.field == LinksField::Text,
                                "index-entry-field",
                                200.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Text;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            field_el(
                                &panel.address,
                                "Subentry",
                                panel.field == LinksField::Address,
                                "index-subentry-field",
                                180.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Address;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            field_el(
                                &panel.name,
                                "Cross-reference (See …)",
                                panel.field == LinksField::Name,
                                "index-crossref-field",
                                200.0,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.field = LinksField::Name;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "index-mark".to_string(),
                                "Mark entry".to_string(),
                                "Mark this index entry at the selection (Enter)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.index_mark_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    let mut mark_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Page range bookmark:"))
                        .child(
                            entry(
                                "index-bookmark-none".to_string(),
                                if panel.index_bookmark.is_none() {
                                    "✓ None".to_string()
                                } else {
                                    "None".to_string()
                                },
                                "No bookmark page range".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.index_bookmark = None;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    const MAX_INDEX_BOOKMARKS: usize = 10;
                    for bookmark in panel.targets.bookmarks.iter().take(MAX_INDEX_BOOKMARKS) {
                        let active = panel.index_bookmark.as_ref() == Some(bookmark);
                        let choice = bookmark.clone();
                        mark_row = mark_row.child(
                            entry(
                                format!("index-bookmark-{bookmark}"),
                                if active {
                                    format!("✓ {bookmark}")
                                } else {
                                    bookmark.clone()
                                },
                                format!("Index page range over bookmark {bookmark}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.index_bookmark = Some(choice.clone());
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    if panel.targets.bookmarks.len() > MAX_INDEX_BOOKMARKS {
                        mark_row = mark_row.child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            format!(
                                "… and {} more bookmarks (first {MAX_INDEX_BOOKMARKS} shown)",
                                panel.targets.bookmarks.len() - MAX_INDEX_BOOKMARKS
                            ),
                        ));
                    }
                    for (selector, label, aria, active, toggle) in [
                        (
                            "index-bold",
                            "Bold page number",
                            "Index page number in bold",
                            panel.index_bold,
                            0u8,
                        ),
                        (
                            "index-italic",
                            "Italic page number",
                            "Index page number in italic",
                            panel.index_italic,
                            1u8,
                        ),
                        (
                            "index-all",
                            "Mark all",
                            "Mark every paragraph carrying the text",
                            panel.index_all,
                            2u8,
                        ),
                    ] {
                        mark_row = mark_row.child(
                            entry(
                                selector.to_string(),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.to_string()
                                },
                                aria.to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        match toggle {
                                            0 => panel.index_bold = !panel.index_bold,
                                            1 => panel.index_italic = !panel.index_italic,
                                            _ => panel.index_all = !panel.index_all,
                                        }
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    // Insert/settings row: type, columns,
                    // letter headings, right-align and —
                    // only where it takes effect — leader.
                    let mut settings_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Type:"));
                    for (kind, selector) in [
                        (IndexType::Indented, "index-type-indented"),
                        (IndexType::RunIn, "index-type-runin"),
                    ] {
                        let active = panel.index_kind == kind;
                        settings_row = settings_row.child(
                            entry(
                                selector.to_string(),
                                if active {
                                    format!("✓ {}", kind.label())
                                } else {
                                    kind.label().to_string()
                                },
                                format!("Index type {}", kind.label()),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.index_kind = kind;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    settings_row = settings_row.child(div().child("Columns:"));
                    for columns in 1..=4u8 {
                        let active = panel.index_columns == columns;
                        settings_row = settings_row.child(
                            entry(
                                format!("index-columns-{columns}"),
                                if active {
                                    format!("✓ {columns}")
                                } else {
                                    columns.to_string()
                                },
                                format!("Index columns {columns}"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.index_columns = columns;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    settings_row = settings_row
                        .child(
                            entry(
                                "index-headings".to_string(),
                                if panel.index_headings {
                                    "✓ Letter headings".to_string()
                                } else {
                                    "Letter headings".to_string()
                                },
                                "Letter headings between index groups".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.index_headings = !panel.index_headings;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "index-right-align".to_string(),
                                if panel.index_right_align {
                                    "✓ Right align page numbers".to_string()
                                } else {
                                    "Right align page numbers".to_string()
                                },
                                "Page numbers right-aligned with a tab leader".to_string(),
                                true,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.index_right_align = !panel.index_right_align;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(div().child("Tab leader:"));
                    for (index, leader) in ListTabLeader::ALL.iter().enumerate() {
                        let leader = *leader;
                        let active = panel.index_leader == leader;
                        settings_row = settings_row.child(
                            entry(
                                format!("index-leader-{index}"),
                                if active {
                                    format!("✓ {}", leader.label())
                                } else {
                                    leader.label().to_string()
                                },
                                format!("Index tab leader {}", leader.label()),
                                panel.index_right_align,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel
                                        && panel.index_right_align
                                    {
                                        panel.index_leader = leader;
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    let actions_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "index-insert".to_string(),
                                if panel.index_state.present {
                                    "Apply index settings".to_string()
                                } else {
                                    "Insert index".to_string()
                                },
                                if panel.index_state.present {
                                    "Give the standing index these settings and rebuild it"
                                        .to_string()
                                } else {
                                    "Insert the index at the caret".to_string()
                                },
                                !blocked,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.index_insert_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            entry(
                                "index-update".to_string(),
                                "Update index".to_string(),
                                "Rebuild index entries and page numbers".to_string(),
                                !blocked && panel.index_state.present,
                            )
                            .on_click(cx.listener(
                                |s, _, window, cx| {
                                    s.index_update_click();
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(fields_row)
                        .child(mark_row)
                        .child(settings_row)
                        .child(actions_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Marking keeps the selection; marks in the body are \
                             collected. Update fields does not rebuild the index — \
                             use Update index.",
                        ))
                }
                LinksMode::Authorities => {
                    // Table of authorities (batch 27): the
                    // citation entry field (prefilled from
                    // the selection), Mark citation, the
                    // distinct marked entries with their
                    // counts, and Insert/Update table. A
                    // locked or unreachable generated list
                    // disables insert/update — the heading
                    // says why — while marking, which
                    // rebuilds nothing, stays available.
                    let blocked = panel.auth_state.locked || panel.auth_state.unreachable;
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                "Citation (long form)",
                                panel.field == LinksField::Text,
                                "authorities-entry-field",
                                340.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::Text;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "authorities-mark".to_string(),
                                "Mark citation".to_string(),
                                "Mark this citation at the selection (Enter)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.authority_mark_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let mut entries_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Marked:"));
                    if panel.auth_state.entries.is_empty() {
                        entries_row = entries_row.child(
                            div()
                                .text_color(rgb(palette::TEXT_DIM))
                                .child("none yet"),
                        );
                    }
                    const MAX_AUTHORITY_ENTRIES: usize = 10;
                    for (entry_text, count) in
                        panel.auth_state.entries.iter().take(MAX_AUTHORITY_ENTRIES)
                    {
                        let label = if entry_text.is_empty() {
                            "(empty entry)".to_string()
                        } else {
                            entry_text.clone()
                        };
                        entries_row = entries_row.child(div().child(if *count > 1 {
                            format!("{label} ×{count}")
                        } else {
                            label
                        }));
                    }
                    if panel.auth_state.entries.len() > MAX_AUTHORITY_ENTRIES {
                        entries_row =
                            entries_row.child(div().text_color(rgb(palette::TEXT_DIM)).child(
                                format!(
                                    "… and {} more entries (first {MAX_AUTHORITY_ENTRIES} shown)",
                                    panel.auth_state.entries.len() - MAX_AUTHORITY_ENTRIES
                                ),
                            ));
                    }
                    let actions_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "authorities-insert".to_string(),
                                "Insert table".to_string(),
                                "Insert a table of authorities at the caret".to_string(),
                                !blocked,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.authorities_insert_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "authorities-update".to_string(),
                                "Update table".to_string(),
                                "Rebuild table of authorities entries and page numbers"
                                    .to_string(),
                                !blocked && panel.auth_state.present > 0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.authorities_update_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(fields_row)
                        .child(entries_row)
                        .child(actions_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Marking keeps the selection; marks in the body are \
                             collected, categories are not grouped. Update fields \
                             does not rebuild the table — use Update table.",
                        ))
                }
                LinksMode::Equations => {
                    // Equations (batch 28): the equation
                    // field (prefilled from the selection,
                    // or the at-caret equation's linear
                    // text), input format and display
                    // choices, Insert / Replace, built-in
                    // rows, and the at-caret actions —
                    // disabled with no equation at the
                    // caret, the heading says why.
                    let at_caret = panel.eq_state.at_caret.clone();
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                match panel.eq_format {
                                    EquationFormat::Linear => {
                                        "Equation (linear, e.g. x=(−b±√(b^2−4ac))/2a)"
                                    }
                                    EquationFormat::Latex => {
                                        "Equation (LaTeX, e.g. \\frac{-b}{2a})"
                                    }
                                },
                                panel.field == LinksField::Text,
                                "equations-field",
                                340.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::Text;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "equations-insert".to_string(),
                                "Insert equation".to_string(),
                                "Insert this equation at the caret, replacing the selection"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.equation_insert_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "equations-replace".to_string(),
                                "Replace at caret".to_string(),
                                "Replace the equation at the caret with this input (Enter)"
                                    .to_string(),
                                at_caret.is_some(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.equation_replace_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let mut choices_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Input:"));
                    for (format, label) in [
                        (EquationFormat::Linear, "Linear"),
                        (EquationFormat::Latex, "LaTeX"),
                    ] {
                        let active = panel.eq_format == format;
                        choices_row = choices_row.child(
                            entry(
                                format!("equations-format-{label}"),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.to_string()
                                },
                                format!("Read the field as {label}"),
                                !active,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.eq_format = format;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    choices_row = choices_row.child(div().child("Insert as:"));
                    for (choice, label, aria) in [
                        (None, "Auto", "Display on an empty line, inline in text"),
                        (Some(true), "Display", "Insert as a display equation"),
                        (Some(false), "Inline", "Insert as an inline equation"),
                    ] {
                        let active = panel.eq_display == choice;
                        choices_row = choices_row.child(
                            entry(
                                format!("equations-display-{label}"),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.to_string()
                                },
                                aria.to_string(),
                                !active,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.eq_display = choice;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    let mut builtins_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Built-in:"));
                    for (id, label) in EQUATION_BUILTINS {
                        builtins_row = builtins_row.child(
                            entry(
                                format!("equations-builtin-{id}"),
                                label.to_string(),
                                format!("Insert built-in equation: {label}"),
                                true,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.equation_builtin_click(id);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    let actions_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("At caret:"))
                        .child(
                            entry(
                                "equations-toggle-display".to_string(),
                                match &at_caret {
                                    Some(at) if at.display => {
                                        "Change to inline".to_string()
                                    }
                                    _ => "Change to display".to_string(),
                                },
                                "Change the equation at the caret to display or inline"
                                    .to_string(),
                                at_caret.is_some(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.equation_display_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "equations-number".to_string(),
                                match &at_caret {
                                    Some(at) if at.numbered => {
                                        "Remove number".to_string()
                                    }
                                    _ => "Add number (#)".to_string(),
                                },
                                "Add or remove the automatic equation number"
                                    .to_string(),
                                at_caret.is_some(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.equation_number_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "equations-convert".to_string(),
                                match &at_caret {
                                    Some(at) if at.linear_form => {
                                        "Convert to built-up".to_string()
                                    }
                                    _ => "Convert to linear".to_string(),
                                },
                                "Convert the equation at the caret between built-up and linear form"
                                    .to_string(),
                                at_caret.is_some(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.equation_convert_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(fields_row)
                        .child(choices_row)
                        .child(builtins_row)
                        .child(actions_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Insert replaces the selection; Enter replaces the equation                              at the caret, or inserts when none stands there. Six of the                              engine's built-in equations are offered. Typing inside an                              equation is not wired yet — replace it whole here.",
                        ))
                }
                LinksMode::MailMerge => {
                    // Mail merge (batch 29): kind choice,
                    // recipient selection (with sheet
                    // choice for a multi-sheet workbook),
                    // merge field insert by name or row,
                    // address block / greeting line /
                    // rules, preview with record
                    // navigation and find, check, and
                    // finish to a new file. Controls that
                    // need records disable without them —
                    // the heading says why.
                    let state = panel.merge_state.clone();
                    let has_records = state.records > 0;
                    let mut kind_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Start:"));
                    for (kind, label) in [
                        (MailMergeKind::Letters, "Letters"),
                        (MailMergeKind::Directory, "Directory"),
                        (MailMergeKind::Normal, "Normal"),
                    ] {
                        let active = state.kind == Some(kind);
                        kind_row = kind_row.child(
                            entry(
                                format!("merge-kind-{}", kind.name()),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.to_string()
                                },
                                format!("Start mail merge: {}", kind.label()),
                                !active,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.merge_kind_click(kind);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    kind_row = kind_row.child(
                        entry(
                            "merge-recipients".to_string(),
                            "Select recipients…".to_string(),
                            "Select a recipient list file (.csv, .tsv, .txt, .xlsx, .xlsm, .xls, .ods)"
                                .to_string(),
                            true,
                        )
                        .on_click(cx.listener(|s, _, window, cx| {
                            s.merge_recipients_dialog(cx);
                            window.focus(&s.links_focus, cx);
                            cx.notify();
                        })),
                    );
                    let mut sheets_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2();
                    if !panel.merge_sheets.is_empty() {
                        sheets_row = sheets_row.child(div().child("Sheet:"));
                        for (index, sheet) in
                            panel.merge_sheets.iter().take(12).enumerate()
                        {
                            let sheet = sheet.clone();
                            sheets_row = sheets_row.child(
                                entry(
                                    format!("merge-sheet-{index}"),
                                    sheet.clone(),
                                    format!("Load recipients from sheet {sheet}"),
                                    true,
                                )
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    s.merge_sheet_click(&sheet);
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                })),
                            );
                        }
                        if panel.merge_sheets.len() > 12 {
                            sheets_row = sheets_row.child(div().child(format!(
                                "+{} more sheets not shown",
                                panel.merge_sheets.len() - 12
                            )));
                        }
                    }
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                "Merge field / find recipient (e.g. Name)",
                                panel.field == LinksField::Text,
                                "merge-field",
                                300.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::Text;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-insert-field".to_string(),
                                "Insert field".to_string(),
                                "Insert this merge field at the caret, replacing the selection (Enter)"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_insert_field_click(None);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-find".to_string(),
                                "Find recipient".to_string(),
                                "Preview the first record containing this text"
                                    .to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_find_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let mut insert_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Insert:"));
                    if state.fields.is_empty() {
                        insert_row = insert_row.child(
                            div()
                                .text_color(rgb(palette::TEXT_DIM))
                                .child("select recipients to list their fields, or type a name above"),
                        );
                    }
                    for (index, field) in state.fields.iter().take(12).enumerate() {
                        let field = field.clone();
                        insert_row = insert_row.child(
                            entry(
                                format!("merge-field-row-{index}"),
                                format!("«{field}»"),
                                format!("Insert merge field {field} at the caret"),
                                true,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.merge_insert_field_click(Some(&field));
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    if state.fields.len() > 12 {
                        insert_row = insert_row.child(div().child(format!(
                            "+{} more fields — type the name above",
                            state.fields.len() - 12
                        )));
                    }
                    let write_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "merge-address".to_string(),
                                "Address block".to_string(),
                                "Insert the address block at the caret".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_address_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-greeting".to_string(),
                                "Greeting line".to_string(),
                                "Insert the greeting line at the caret".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_greeting_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-rule-next".to_string(),
                                "Next-record rule".to_string(),
                                "Fields after this use the next record".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_rule_click(MailMergeRule::Next);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-rule-mergerec".to_string(),
                                "Record number".to_string(),
                                "Insert the merge record number at the caret"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_rule_click(MailMergeRule::MergeRec);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let preview_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "merge-preview".to_string(),
                                if state.preview {
                                    "✓ Preview results".to_string()
                                } else {
                                    "Preview results".to_string()
                                },
                                "Show record values in the merge fields, or their names"
                                    .to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_preview_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-first".to_string(),
                                "First".to_string(),
                                "Preview the first record".to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_record_click(1);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-prev".to_string(),
                                "Previous".to_string(),
                                "Preview the previous record".to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.merge_record_click(
                                    state.record.saturating_sub(1).max(1),
                                );
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(div().child(if has_records {
                            format!("Record {} of {}", state.record, state.records)
                        } else {
                            "No records".to_string()
                        }))
                        .child(
                            entry(
                                "merge-next".to_string(),
                                "Next".to_string(),
                                "Preview the next record".to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.merge_record_click(state.record + 1);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-last".to_string(),
                                "Last".to_string(),
                                "Preview the last record".to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.merge_record_click(state.records);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let finish_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "merge-check".to_string(),
                                "Check for errors".to_string(),
                                "Check every merge field is in the recipient list"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_check_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-finish-all".to_string(),
                                "Finish all to file…".to_string(),
                                "Merge every record into a new .docx file; this template stands"
                                    .to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_finish_dialog(false, cx);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "merge-finish-current".to_string(),
                                "Finish current to file…".to_string(),
                                "Merge only the current record into a new .docx file"
                                    .to_string(),
                                has_records,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.merge_finish_dialog(true, cx);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(kind_row)
                        .child(sheets_row)
                        .child(fields_row)
                        .child(insert_row)
                        .child(write_row)
                        .child(preview_row)
                        .child(finish_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Insert replaces the selection; Enter inserts the named field. \
                             Kind, recipients, and preview live in this session only — \
                             reopening the template starts without them. Finish writes a \
                             new .docx and refuses fields the list cannot fill. E-mail, \
                             envelopes, labels, IF/SKIPIF/NEXTIF rules, and recipient \
                             filtering/sorting/editing are not wired yet.",
                        ))
                }
                LinksMode::Print => {
                    // Print (batch 30): range, custom
                    // pages field, parity, copies,
                    // collation, pages per sheet, paper,
                    // Print Markup, and Print to PDF.
                    // No printer is wired — the note
                    // says so instead of dressing a PDF
                    // up as a printout.
                    let state = panel.print_state;
                    let settings = panel.print_settings.clone();
                    let mut range_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Pages:"));
                    for range in PrintRange::ALL {
                        let active = settings.range == range;
                        let label = match range {
                            PrintRange::Selection if !state.has_selection => {
                                "Selection pages (caret page)".to_string()
                            }
                            _ => range.label().to_string(),
                        };
                        range_row = range_row.child(
                            entry(
                                format!(
                                    "print-range-{}",
                                    match range {
                                        PrintRange::All => "all",
                                        PrintRange::Current => "current",
                                        PrintRange::Selection => "selection",
                                        PrintRange::Custom => "custom",
                                    }
                                ),
                                if active {
                                    format!("✓ {label}")
                                } else {
                                    label.clone()
                                },
                                format!("Print: {label}"),
                                !active,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.print_range_click(range);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    let custom_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                "Custom pages (e.g. 1-3, 5)",
                                panel.field == LinksField::Text,
                                "print-pages",
                                300.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::Text;
                                    panel.print_settings.range = PrintRange::Custom;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "read only for Custom pages; Enter prints to PDF",
                        ));
                    let mut parity_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Print:"));
                    for parity in PrintParity::ALL {
                        let active = settings.parity == parity;
                        parity_row = parity_row.child(
                            entry(
                                format!(
                                    "print-parity-{}",
                                    match parity {
                                        PrintParity::All => "all",
                                        PrintParity::Odd => "odd",
                                        PrintParity::Even => "even",
                                    }
                                ),
                                if active {
                                    format!("✓ {}", parity.label())
                                } else {
                                    parity.label().to_string()
                                },
                                format!("Print {} pages", parity.label()),
                                !active,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.print_parity_click(parity);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    let copies_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Copies:"))
                        .child(
                            entry(
                                "print-copies-minus".to_string(),
                                "−".to_string(),
                                "One fewer copy (1–999)".to_string(),
                                settings.copies > 1,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.print_copies_click(-1);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(div().child(format!("{}", settings.copies)))
                        .child(
                            entry(
                                "print-copies-plus".to_string(),
                                "+".to_string(),
                                "One more copy (1–999)".to_string(),
                                settings.copies < 999,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.print_copies_click(1);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "print-collate".to_string(),
                                if settings.collate {
                                    "✓ Collated".to_string()
                                } else {
                                    "Collated".to_string()
                                },
                                "Collated: 1,2,3 1,2,3 — off: 1,1,2,2,3,3".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.print_collate_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let mut sheet_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Sheets:"));
                    for per_sheet in PagesPerSheet::ALL {
                        let active = settings.pages_per_sheet == per_sheet;
                        sheet_row = sheet_row.child(
                            entry(
                                format!(
                                    "print-sheet-{}",
                                    match per_sheet {
                                        PagesPerSheet::One => "one",
                                        PagesPerSheet::Two => "two",
                                        PagesPerSheet::Four => "four",
                                        PagesPerSheet::Six => "six",
                                        PagesPerSheet::Nine => "nine",
                                        PagesPerSheet::Sixteen => "sixteen",
                                        PagesPerSheet::Booklet => "booklet",
                                        PagesPerSheet::BookletReverse => "booklet-reverse",
                                    }
                                ),
                                if active {
                                    format!("✓ {}", per_sheet.label())
                                } else {
                                    per_sheet.label().to_string()
                                },
                                format!("Impose: {}", per_sheet.label()),
                                !active,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.print_per_sheet_click(per_sheet);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    let paper_label = match &settings.paper {
                        Some(paper) => format!("Paper: {paper}"),
                        None => "Paper: document size".to_string(),
                    };
                    let finish_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "print-paper".to_string(),
                                paper_label,
                                "Scale every page to this paper; click to cycle (document keeps its size)"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.print_paper_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "print-markup".to_string(),
                                if settings.markup {
                                    "✓ Print Markup".to_string()
                                } else {
                                    "Print Markup".to_string()
                                },
                                "Comments and tracked changes print; also the default for later exports"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.print_markup_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "print-to-pdf".to_string(),
                                "Print to PDF…".to_string(),
                                "Write the print job as a PDF file; the document stands as it was (Enter)"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.print_dialog(cx);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(range_row)
                        .child(custom_row)
                        .child(parity_row)
                        .child(copies_row)
                        .child(sheet_row)
                        .child(finish_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Print writes a PDF file — no printer, duplex, or tray is \
                             wired yet, and the PDF is not a save: the document, its \
                             path, and unsaved changes stand exactly as they were. \
                             Print Markup can repaginate the job (comments beside \
                             each page), so the heading counts this layout, and the \
                             status reports the pages the engine chose.",
                        ))
                }
                LinksMode::Fields => {
                    // Fields (batch 31): one-click kinds,
                    // the code field (prefilled from the
                    // selected field), update / walk /
                    // code-view / lock / unlink for the
                    // selection. Generated lists keep
                    // their own panels — the note says
                    // so, and the bridge refuses.
                    let state = &panel.fields_state;
                    let has_selected = !state.selected.is_empty();
                    let all_locked = has_selected
                        && state.selected.iter().all(|field| field.locked);
                    let mut insert_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Insert:"));
                    for kind in FieldKind::ALL {
                        insert_row = insert_row.child(
                            entry(
                                format!("fields-insert-{}", kind.instr().to_lowercase()),
                                kind.label().to_string(),
                                format!(
                                    "Insert a {{ {} }} field at the caret, replacing the selection",
                                    kind.instr()
                                ),
                                true,
                            )
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.field_insert_click(Some(kind));
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    }
                    let code_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.text,
                                "Field code (e.g. PAGE)",
                                panel.field == LinksField::Text,
                                "fields-code",
                                300.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::Text;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-insert-code".to_string(),
                                "Insert code".to_string(),
                                "Insert the typed field code at the caret".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_insert_click(None);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-set-code".to_string(),
                                "Set code".to_string(),
                                "Re-code the selected field and update its result (Enter)"
                                    .to_string(),
                                has_selected,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_set_code_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let action_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            entry(
                                "fields-previous".to_string(),
                                "Previous field".to_string(),
                                "Select the previous field (Alt+Shift+F1)".to_string(),
                                state.body_fields > 0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_go_click(false);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-next".to_string(),
                                "Next field".to_string(),
                                "Select the next field (Alt+F1)".to_string(),
                                state.body_fields > 0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_go_click(true);
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-update".to_string(),
                                "Update fields".to_string(),
                                "Update every field result (F9)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.update_fields_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-toggle-code".to_string(),
                                "Toggle code".to_string(),
                                "Show the selected field's code or result (Shift+F9)"
                                    .to_string(),
                                has_selected,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_toggle_code_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-codes".to_string(),
                                if state.field_codes {
                                    "✓ Field codes".to_string()
                                } else {
                                    "Field codes".to_string()
                                },
                                "Show every field's code instead of its result (Alt+F9)"
                                    .to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_codes_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-lock".to_string(),
                                if all_locked {
                                    "Unlock".to_string()
                                } else {
                                    "Lock".to_string()
                                },
                                if all_locked {
                                    "Unlock the selected fields so updates refresh them"
                                        .to_string()
                                } else {
                                    "Lock the selected fields so updates keep their results"
                                        .to_string()
                                },
                                has_selected,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_lock_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "fields-unlink".to_string(),
                                "Unlink".to_string(),
                                "Replace the selected fields with plain text (Undo restores)"
                                    .to_string(),
                                has_selected,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.field_unlink_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(insert_row)
                        .child(code_row)
                        .child(action_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Insert replaces the selection; Enter re-codes the \
                             selected field, or inserts the typed code when none \
                             is selected. A locked field keeps its result through \
                             Update fields. The table of contents, figures, index, \
                             bibliography, and authorities are fields with their \
                             own panels — this panel walks to and locks them, but \
                             will not re-code or unlink them. Form content \
                             controls (check boxes, drop-downs) are not wired yet.",
                        ))
                }
                LinksMode::Sources => {
                    // Source manager (batch 26): style
                    // choice, one row per source with Cite
                    // / Edit / Remove, the add/edit form,
                    // and the bibliography actions. A
                    // refresh the standing lists or a
                    // locked citation would make dishonest
                    // disables the controls that would run
                    // it — the heading says why — while
                    // adding a source and editing the form
                    // stay available.
                    let state = &panel.bib_state;
                    let refresh_blocked =
                        state.locked || state.unreachable || state.locked_citations > 0;
                    let total_citations: usize =
                        state.sources.iter().map(|s| s.citations).sum();
                    let mut style_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Style:"));
                    for (index, style) in CitationStyle::ALL.iter().enumerate() {
                        let style = *style;
                        let active = state.style == style;
                        style_row = style_row.child(
                            entry(
                                format!("sources-style-{index}"),
                                if active {
                                    format!("✓ {}", style.name())
                                } else {
                                    style.name().to_string()
                                },
                                format!(
                                    "Citation style {} — refresh citations and bibliography",
                                    style.name()
                                ),
                                !active && !refresh_blocked,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    s.citation_style_click(style);
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    const MAX_SOURCE_ROWS: usize = 10;
                    let mut list = div().flex().flex_col().gap_1();
                    if state.sources.is_empty() {
                        list = list.child(
                            div()
                                .text_color(rgb(palette::TEXT_DIM))
                                .child("No sources yet — add one below."),
                        );
                    }
                    for (index, source) in
                        state.sources.iter().take(MAX_SOURCE_ROWS).enumerate()
                    {
                        let duplicate = state
                            .sources
                            .iter()
                            .filter(|other| other.tag == source.tag)
                            .count()
                            > 1;
                        let who = if !source.corporate.trim().is_empty() {
                            source.corporate.trim().to_string()
                        } else if !source.author.trim().is_empty() {
                            source.author.trim().to_string()
                        } else {
                            source.title.trim().to_string()
                        };
                        let who: String = who.chars().take(48).collect();
                        let cited = if source.citations == 0 {
                            "not cited".to_string()
                        } else {
                            format!("cited ×{}", source.citations)
                        };
                        let label = format!(
                            "{} — {who} ({}) · {cited}{}",
                            source.tag,
                            if source.year.is_empty() {
                                "n.d."
                            } else {
                                source.year.as_str()
                            },
                            if duplicate { " · duplicate tag" } else { "" }
                        );
                        let cite_blocked = duplicate
                            || (state.present > 0 && refresh_blocked)
                            || (state.present == 0
                                && state.style.numbered()
                                && state.locked_citations > 0);
                        let remove_blocked = source.citations > 0
                            || (state.present > 0
                                && total_citations == 0
                                && refresh_blocked);
                        let tag = source.tag.clone();
                        let cite_tag = tag.clone();
                        let remove_tag = tag.clone();
                        list = list.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(div().child(label))
                                .child(
                                    entry(
                                        format!("sources-cite-{index}"),
                                        "Cite".to_string(),
                                        format!(
                                            "Insert a citation to {tag} at the caret, replacing the selection"
                                        ),
                                        !cite_blocked,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, window, cx| {
                                            s.source_cite_click(&cite_tag);
                                            window.focus(&s.links_focus, cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    entry(
                                        format!("sources-edit-{index}"),
                                        "Edit".to_string(),
                                        format!("Edit source {tag} in the form below"),
                                        !duplicate,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, window, cx| {
                                            s.source_edit_click(index);
                                            window.focus(&s.links_focus, cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    entry(
                                        format!("sources-remove-{index}"),
                                        "Remove".to_string(),
                                        if source.citations > 0 {
                                            format!(
                                                "Remove source {tag} — delete its citations first"
                                            )
                                        } else {
                                            format!("Remove source {tag}")
                                        },
                                        !remove_blocked,
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, window, cx| {
                                            s.source_remove_click(&remove_tag);
                                            window.focus(&s.links_focus, cx);
                                            cx.notify();
                                        },
                                    )),
                                ),
                        );
                    }
                    if state.sources.len() > MAX_SOURCE_ROWS {
                        list = list.child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            format!(
                                "… and {} more sources (first {MAX_SOURCE_ROWS} shown)",
                                state.sources.len() - MAX_SOURCE_ROWS
                            ),
                        ));
                    }
                    let editing_label = match &panel.src_editing {
                        Some(tag) => format!(
                            "Editing {tag} — fields not shown are kept as they stand"
                        ),
                        None => {
                            "New source — its tag is made from author and year".to_string()
                        }
                    };
                    let mut kind_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().child("Type:"));
                    if panel.src_kind.is_none()
                        && let Some(tag) = &panel.src_editing
                        && let Some(entry) =
                            state.sources.iter().find(|entry| &entry.tag == tag)
                    {
                        kind_row = kind_row.child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            format!("{} (kept unless a type is picked)", entry.kind),
                        ));
                    }
                    for (index, kind) in SourceKind::ALL.iter().enumerate() {
                        let kind = *kind;
                        let active = panel.src_kind == Some(kind);
                        kind_row = kind_row.child(
                            entry(
                                format!("sources-kind-{index}"),
                                if active {
                                    format!("✓ {}", kind.label())
                                } else {
                                    kind.label().to_string()
                                },
                                format!("Source type {}", kind.label()),
                                true,
                            )
                            .on_click(cx.listener(
                                move |s, _, window, cx| {
                                    if let Some(panel) = &mut s.links_panel {
                                        panel.src_kind = Some(kind);
                                    }
                                    window.focus(&s.links_focus, cx);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    let fields_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.src_author,
                                "Author (Last, First; …)",
                                panel.field == LinksField::SrcAuthor,
                                "sources-author-field",
                                240.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::SrcAuthor;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            field_el(
                                &panel.src_title,
                                "Title",
                                panel.field == LinksField::SrcTitle,
                                "sources-title-field",
                                240.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::SrcTitle;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            field_el(
                                &panel.src_year,
                                "Year",
                                panel.field == LinksField::SrcYear,
                                "sources-year-field",
                                80.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::SrcYear;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            field_el(
                                &panel.src_publisher,
                                "Publisher",
                                panel.field == LinksField::SrcPublisher,
                                "sources-publisher-field",
                                160.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::SrcPublisher;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            field_el(
                                &panel.src_journal,
                                "Journal",
                                panel.field == LinksField::SrcJournal,
                                "sources-journal-field",
                                160.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::SrcJournal;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            field_el(
                                &panel.src_url,
                                "URL",
                                panel.field == LinksField::SrcUrl,
                                "sources-url-field",
                                200.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::SrcUrl;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "sources-save".to_string(),
                                if panel.src_editing.is_some() {
                                    "Save source".to_string()
                                } else {
                                    "Add source".to_string()
                                },
                                "Save this source (Enter)".to_string(),
                                true,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.source_save_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "sources-new".to_string(),
                                "New source".to_string(),
                                "Clear the form for a new source".to_string(),
                                panel.src_editing.is_some(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.source_new_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    let bib_title_placeholder = match state.style {
                        CitationStyle::Mla => "Bibliography title (Works Cited)",
                        CitationStyle::Turabian => "Bibliography title (Bibliography)",
                        _ => "Bibliography title (References)",
                    };
                    let actions_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            field_el(
                                &panel.cite_pages,
                                "Citation pages",
                                panel.field == LinksField::CitePages,
                                "sources-pages-field",
                                130.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::CitePages;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            field_el(
                                &panel.bib_title,
                                bib_title_placeholder,
                                panel.field == LinksField::BibTitle,
                                "sources-bib-title-field",
                                270.0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(panel) = &mut s.links_panel {
                                    panel.field = LinksField::BibTitle;
                                }
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "sources-bib-insert".to_string(),
                                "Insert bibliography".to_string(),
                                "Insert a bibliography at the caret".to_string(),
                                !refresh_blocked,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.bibliography_insert_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            entry(
                                "sources-bib-update".to_string(),
                                "Update bibliography".to_string(),
                                "Rebuild bibliography entries and refresh citations"
                                    .to_string(),
                                !refresh_blocked && state.present > 0,
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.bibliography_update_click();
                                window.focus(&s.links_focus, cx);
                                cx.notify();
                            })),
                        );
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(style_row)
                        .child(list)
                        .child(div().text_color(rgb(palette::TEXT_HEADING)).child(editing_label))
                        .child(kind_row)
                        .child(fields_row)
                        .child(actions_row)
                        .child(div().text_color(rgb(palette::TEXT_DIM)).child(
                            "Cite replaces the selection, as in Word. Citing beside a \
                             bibliography updates it; Update fields does not rebuild \
                             it — use Update bibliography. A cited source cannot be \
                             removed until its citations are deleted.",
                        ))
                }
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(palette::PANEL_BG))
                .text_color(rgb(palette::TEXT))
                .track_focus(&self.links_focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                    // Panel keys never reach the document handler.
                    cx.stop_propagation();
                    s.links_panel_key(ev, window, cx);
                }))
                .child(
                    div()
                        .debug_selector(|| "links-heading".to_string())
                        .text_color(rgb(palette::TEXT_HEADING))
                        .child(links_heading(panel, stale)),
                )
                .child(body)
        });

        div()
            .id("wordcraft-root")
            .role(Role::Application)
            .aria_label(format!("Wordcraft GPUI — {doc_name}"))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette::APP_BG))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                s.on_key_down(ev, window, cx)
            }))
            // Mouse-up at the root: releasing over the toolbar
            // or banner ends the drag too, not only releasing
            // over the canvas (Dot PR #26 P2).
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _: &MouseUpEvent, _, _| s.on_mouse_up()),
            )
            .child(
                div()
                    .id("toolbar")
                    .role(Role::Toolbar)
                    .aria_label("Formatting toolbar — F6 to focus, Tab to move, Esc to return to document")
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(rgb(palette::TOOLBAR_BG))
                    // Mouse activation returns focus to the
                    // document (batch 15): clicking Bold then
                    // typing must keep editing, and a clicked
                    // control that disappears (warning row)
                    // must never orphan keyboard focus. Pure
                    // keyboard focus (F6/Tab) is unaffected —
                    // no mouse-up fires. Click handlers that
                    // move focus themselves (Find, menus) run
                    // after mouse-up and win.
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _: &MouseUpEvent, window, cx| {
                            window.focus(&s.focus, cx);
                        }),
                    )
                    .child(button("Open").on_click(cx.listener(|s, _, _, cx| s.open_dialog(cx))))
                    .child(button("Save").on_click(cx.listener(|s, _, _, cx| s.save(cx))))
                    .child(button("Save As").on_click(cx.listener(|s, _, _, cx| s.save_as_dialog(cx))))
                    .child(button("Export PDF").on_click(cx.listener(|s, _, _, cx| s.export_pdf_dialog(cx))))
                    .child(toggle("B", fmt.bold, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().toggle_bold(); cx.notify(); })))
                    .child(toggle("I", fmt.italic, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().toggle_italic(); cx.notify(); })))
                    .child(toggle("U", fmt.underline, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().toggle_underline(); cx.notify(); })))
                    .child(
                        div()
                            .id("FontFamily")
                            .debug_selector(|| "toolbar-FontFamily".to_string())
                            .aria_label(format!(
                                "Latin font family, currently {}",
                                font_family_label(&font)
                            ))
                            .aria_expanded(self.font_menu == Some(FontMenu::Family))
                            .tooltip(tooltip("Latin / complex-script font family".into()))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .w(px(176.0))
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .overflow_hidden()
                            .bg(if self.font_menu == Some(FontMenu::Family) { rgb(palette::CONTROL_ACTIVE_BG) } else { rgb(palette::CONTROL_BG) })
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child(format!("{} ▾", font_family_label(&font)))
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.toggle_font_menu(FontMenu::Family, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("EastAsianFontFamily")
                            .debug_selector(|| "toolbar-EastAsianFontFamily".to_string())
                            .aria_label(format!(
                                "East Asian font family, currently {}",
                                east_asian_family_label(&font)
                            ))
                            .aria_expanded(self.font_menu == Some(FontMenu::EastAsianFamily))
                            .tooltip(tooltip("East Asian font family".into()))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .w(px(176.0))
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .overflow_hidden()
                            .bg(if self.font_menu == Some(FontMenu::EastAsianFamily) { rgb(palette::CONTROL_ACTIVE_BG) } else { rgb(palette::CONTROL_BG) })
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child(format!("{} ▾", east_asian_family_label(&font)))
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.toggle_font_menu(FontMenu::EastAsianFamily, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("FontSize")
                            .debug_selector(|| "toolbar-FontSize".to_string())
                            .aria_label(format!(
                                "Font size, currently {} points",
                                font_size_button_label(&font)
                            ))
                            .aria_expanded(self.font_menu == Some(FontMenu::Size))
                            .tooltip(tooltip("Font size".into()))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .w_20()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .overflow_hidden()
                            .bg(if self.font_menu == Some(FontMenu::Size) { rgb(palette::CONTROL_ACTIVE_BG) } else { rgb(palette::CONTROL_BG) })
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child(format!("{} ▾", font_size_button_label(&font)))
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.toggle_font_menu(FontMenu::Size, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("FontShrink")
                            .debug_selector(|| "toolbar-FontShrink".to_string())
                            .aria_label(control_spec("A−").0)
                            .aria_keyshortcuts("Ctrl+Shift+,")
                            .tooltip(tooltip(control_spec("A−").1))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(palette::CONTROL_BG))
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child("A−")
                            .on_click(cx.listener(|s, _, window, cx| {
                                let result = s.doc.borrow_mut().shrink_font();
                                s.apply_font(result, false);
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("FontGrow")
                            .debug_selector(|| "toolbar-FontGrow".to_string())
                            .aria_label(control_spec("A+").0)
                            .aria_keyshortcuts("Ctrl+Shift+.")
                            .tooltip(tooltip(control_spec("A+").1))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(palette::CONTROL_BG))
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child("A+")
                            .on_click(cx.listener(|s, _, window, cx| {
                                let result = s.doc.borrow_mut().grow_font();
                                s.apply_font(result, false);
                                window.focus(&s.focus, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("FontColor")
                            .debug_selector(|| "toolbar-FontColor".to_string())
                            .aria_label("Font color")
                            .aria_expanded(self.font_menu == Some(FontMenu::Color))
                            .tooltip(tooltip("Font color".into()))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if self.font_menu == Some(FontMenu::Color) { rgb(palette::CONTROL_ACTIVE_BG) } else { rgb(palette::CONTROL_BG) })
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child("A")
                                    .child(
                                        div().w_4().h_1().bg(match font.color {
                                            Some(FontColor::Rgb(value)) => rgb(value),
                                            Some(FontColor::Auto) => rgb(0xffffff),
                                            // Mixed: no color to claim.
                                            None => rgb(0x777777),
                                        }),
                                    ),
                            )
                            .child("▾")
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.toggle_font_menu(FontMenu::Color, window, cx);
                            })),
                    )
                    .child(toggle("Left", align == Alignment::Left, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_alignment(Alignment::Left); cx.notify(); })))
                    .child(toggle("Center", align == Alignment::Center, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_alignment(Alignment::Center); cx.notify(); })))
                    .child(toggle("Right", align == Alignment::Right, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_alignment(Alignment::Right); cx.notify(); })))
                    .child(toggle("Justify", align == Alignment::Justify, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_alignment(Alignment::Justify); cx.notify(); })))
                    .child(toggle("Normal", para_style == ParaStyle::Normal, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_para_style(ParaStyle::Normal); cx.notify(); })))
                    .child(toggle("H1", para_style == ParaStyle::Heading1, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_para_style(ParaStyle::Heading1); cx.notify(); })))
                    .child(toggle("H2", para_style == ParaStyle::Heading2, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_para_style(ParaStyle::Heading2); cx.notify(); })))
                    .child(toggle("H3", para_style == ParaStyle::Heading3, true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().set_para_style(ParaStyle::Heading3); cx.notify(); })))
                    .child(toggle("Bullets", list_kind == Some(ListKind::Bullet), true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().toggle_list(ListKind::Bullet); cx.notify(); })))
                    .child(toggle("Numbered", list_kind == Some(ListKind::Numbered), true).on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().toggle_list(ListKind::Numbered); cx.notify(); })))
                    .child(button("Indent").on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().indent(); cx.notify(); })))
                    .child(button("Outdent").on_click(cx.listener(|s, _, _, cx| { let _ = s.doc.borrow_mut().outdent(); cx.notify(); })))
                    .child(toggle("Table", self.table_menu, true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_table_menu(window, cx);
                    })))
                    .child(button("Image").on_click(cx.listener(|s, _, _, cx| {
                        s.insert_image_dialog(cx);
                    })))
                    .child(toggle("Picture", self.picture_panel.is_some(), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_picture_panel(window, cx);
                    })))
                    .child(toggle("Header", hf_kind == Some(HeaderFooterKind::Header), true).on_click(cx.listener(|s, _, window, cx| {
                        s.edit_header_footer_click(HeaderFooterKind::Header, window, cx);
                    })))
                    .child(toggle("Footer", hf_kind == Some(HeaderFooterKind::Footer), true).on_click(cx.listener(|s, _, window, cx| {
                        s.edit_header_footer_click(HeaderFooterKind::Footer, window, cx);
                    })))
                    .child(toggle("Close H/F", false, hf_kind.is_some()).on_click(cx.listener(|s, _, window, cx| {
                        if s.doc.borrow().header_footer_kind().is_some() {
                            s.close_header_footer_click(window, cx);
                        }
                    })))
                    .child(toggle("Page setup", self.page_setup_panel.is_some(), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_page_setup_panel(window, cx);
                    })))
                    .child(button("Footnote").on_click(cx.listener(|s, _, window, cx| {
                        s.insert_note_click(NoteKind::Footnote, window, cx);
                    })))
                    .child(button("Endnote").on_click(cx.listener(|s, _, window, cx| {
                        s.insert_note_click(NoteKind::Endnote, window, cx);
                    })))
                    .child(toggle("Back to body", false, note_kind.is_some()).on_click(cx.listener(|s, _, window, cx| {
                        if s.doc.borrow().note_kind_at_caret().is_some() {
                            s.return_to_body_click(window, cx);
                        }
                    })))
                    .child(toggle("Comments", self.comments_panel.is_some(), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_comments_panel(window, cx);
                    })))
                    .child(toggle("Track changes", track_enabled, true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_track_changes_click(window, cx);
                    })))
                    .child(toggle("Changes", self.changes_panel.is_some(), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_changes_panel(window, cx);
                    })))
                    .child(toggle("Link", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Link), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Link, window, cx);
                    })))
                    .child(toggle("Bookmark", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Bookmark), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Bookmark, window, cx);
                    })))
                    .child(toggle("TOC", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Toc), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Toc, window, cx);
                    })))
                    .child(toggle("Caption", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Caption), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Caption, window, cx);
                    })))
                    .child(toggle("Cross-ref", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Xref), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Xref, window, cx);
                    })))
                    .child(toggle("Figures", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Figures), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Figures, window, cx);
                    })))
                    .child(toggle("Index", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Index), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Index, window, cx);
                    })))
                    .child(toggle("Sources", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Sources), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Sources, window, cx);
                    })))
                    .child(toggle("Authorities", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Authorities), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Authorities, window, cx);
                    })))
                    .child(toggle("Equation", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Equations), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Equations, window, cx);
                    })))
                    .child(toggle("Merge", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::MailMerge), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::MailMerge, window, cx);
                    })))
                    .child(toggle("Print", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Print), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Print, window, cx);
                    })))
                    .child(toggle("Fields", self.links_panel.as_ref().is_some_and(|p| p.mode == LinksMode::Fields), true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_links_panel(LinksMode::Fields, window, cx);
                    })))
                    .child(toggle("Undo", false, can_undo).on_click(cx.listener(|s, _, _, cx| {
                        if undo_redo_click(&mut s.doc.borrow_mut(), false) {
                            cx.notify();
                        }
                    })))
                    .child(toggle("Redo", false, can_redo).on_click(cx.listener(|s, _, _, cx| {
                        if undo_redo_click(&mut s.doc.borrow_mut(), true) {
                            cx.notify();
                        }
                    })))
                    .child(toggle("Spellcheck", proofing.enabled, true).on_click(cx.listener(|s, _, _, cx| {
                        let current = s.doc.borrow().spellcheck_enabled();
                        match s.doc.borrow_mut().set_spellcheck(!current) {
                            Ok(_) => {}
                            Err(e) => s.status = e,
                        }
                        cx.notify();
                    })))
                    .child(
                        div()
                            .id("Language")
                            .debug_selector(|| "toolbar-Language".to_string())
                            .aria_label(format!(
                                "Proofing language, currently {}",
                                proofing_language_label(&proofing)
                            ))
                            .aria_expanded(self.proofing_menu)
                            .tooltip(tooltip(control_spec("Language").1))
                            .role(Role::Button)
                            .focusable()
                            .tab_stop(true)
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .focus_visible(|s| s.border_color(rgb(palette::FOCUS_RING)))
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .overflow_hidden()
                            .bg(if self.proofing_menu { rgb(palette::CONTROL_ACTIVE_BG) } else { rgb(palette::CONTROL_BG) })
                            .text_color(rgb(palette::TEXT))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(palette::CONTROL_HOVER_BG)))
                            .child(format!("{} ▾", proofing_language_label(&proofing)))
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.toggle_proofing_menu(window, cx);
                            })),
                    )
                    .child(toggle("Suggestions", self.suggestions_menu, true).on_click(cx.listener(|s, _, window, cx| {
                        s.toggle_suggestions_menu(window, cx);
                    })))
                    .child(toggle("Find", self.find_bar.is_some(), true).on_click(cx.listener(|s, _, window, cx| {
                        if s.find_bar.is_some() {
                            s.close_find_bar(window, cx);
                        } else {
                            s.open_find_bar(false, window, cx);
                        }
                    })))
                    .child(button("−").on_click(cx.listener(|s, _, _, cx| {
                        let current = s.effective_zoom();
                        s.fit = false;
                        s.zoom = ZOOM_STEPS
                            .iter()
                            .rev()
                            .find(|z| **z < current - 0.01)
                            .copied()
                            .unwrap_or(0.5);
                        cx.notify();
                    })))
                    .child(
                        div()
                            .id("zoom-label")
                            .role(Role::Status)
                            .aria_label(format!("Zoom {zoom_label}"))
                            .text_color(rgb(palette::TEXT))
                            .child(zoom_label.clone()),
                    )
                    .child(button("+").on_click(cx.listener(|s, _, _, cx| {
                        let current = s.effective_zoom();
                        s.fit = false;
                        s.zoom = ZOOM_STEPS
                            .iter()
                            .find(|z| **z > current + 0.01)
                            .copied()
                            .unwrap_or(2.0);
                        cx.notify();
                    })))
                    .child(button("Fit width").on_click(cx.listener(|s, _, _, cx| {
                        s.fit = true;
                        cx.notify();
                    })))
                    .child(
                        div()
                            .text_color(rgb(palette::ALPHA_BADGE))
                            .child("ALPHA"),
                    ),
            )
            .child(
                div()
                    .id("alpha-banner")
                    .role(Role::Note)
                    .aria_label(banner.clone())
                    .px_3()
                    .py_1()
                    .bg(rgb(palette::BANNER_BG))
                    .text_color(rgb(palette::BANNER_TEXT))
                    .child(banner),
            )
            .children(self.pending_lossy.as_ref().map(|pending| {
                div()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _: &MouseUpEvent, window, cx| {
                            window.focus(&s.focus, cx);
                        }),
                    )
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .bg(rgb(palette::ALERT_BG))
                    .text_color(rgb(palette::ALERT_TEXT))
                    .child(div().w_full().child(pending.warning()))
                    .child(button(pending.confirm_label()).on_click(cx.listener(
                        |s, _, window, cx| {
                            s.confirm_pending_lossy();
                            window.focus(&s.focus, cx);
                            cx.notify();
                        },
                    )))
                    .child(button("Cancel lossy write").on_click(cx.listener(
                        |s, _, window, cx| {
                            s.cancel_pending_lossy();
                            window.focus(&s.focus, cx);
                            cx.notify();
                        },
                    )))
            }))
            .children(font_menu_row)
            .children(table_menu_row)
            .children(proofing_menu_row)
            .children(suggestions_menu_row)
            .children(picture_panel_row)
            .children(page_setup_panel_row)
            .children(comments_panel_row)
            .children(changes_panel_row)
            .children(links_panel_row)
            .children(find_bar_row)
            .children(self.recovery.offer_paths().into_iter().map(|recovery| {
                let recover_path = recovery.clone();
                let discard_path = recovery.clone();
                div()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _: &MouseUpEvent, window, cx| {
                            window.focus(&s.focus, cx);
                        }),
                    )
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .bg(rgb(palette::ALERT_BG))
                    .text_color(rgb(palette::ALERT_TEXT))
                    .child(format!(
                        "Recovery copy found ({}) — recovered content is unsaved until you Save.",
                        recovery.display()
                    ))
                    .child(button("Recover").on_click(cx.listener(move |s, _, _, cx| {
                        // Recover replaces the active document:
                        // with unsaved edits present, first click
                        // arms confirmation for this exact action,
                        // document, and revision; second proceeds.
                        // Arming Open or Close never authorizes it.
                        let allowed = {
                            let doc = s.doc.borrow();
                            discard_allowed(&doc, &s.confirm_discard, DiscardAction::Recover(recover_path.clone()))
                        };
                        if !allowed {
                            s.status = "Unsaved edits — click Recover again to replace them with the recovery copy".into();
                            cx.notify();
                            return;
                        }
                        match s.recover_candidate(&recover_path) {
                            Ok(()) => {
                                s.status = "Recovered autosave — Ctrl+S to save".into();
                                s.painter.borrow_mut().clear_slots(cx);
                            }
                            Err(e) => s.status = format!("Recovery failed: {e}"),
                        }
                        cx.notify();
                    })))
                    .child(button("Discard recovery").on_click(cx.listener(move |s, _, _, cx| {
                        s.discard_candidate(&discard_path);
                        cx.notify();
                    })))
            }))
            .child(
                div()
                    .id("document-canvas")
                    .role(Role::Document)
                    .aria_label(format!(
                        "Document {doc_name}, page {} of {doc_pages}",
                        (first_visible + 1).min(doc_pages)
                    ))
                    .aria_description(format!("Caret paragraph: {caret_paragraph}"))
                    .flex_1()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, ev: &MouseDownEvent, window, cx| {
                            s.on_mouse_down(ev, window, cx)
                        }),
                    )
                    .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, window, cx| {
                        s.on_mouse_move(ev, window, cx)
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _: &MouseUpEvent, _, _| s.on_mouse_up()),
                    )
                    .on_scroll(cx.listener(
                        move |s, ev: &ScrollEvent, _, cx| {
                            s.scroll_y -= f32::from(ev.delta.pixel_delta(px(20.0)).y);
                            cx.notify();
                        },
                    ))
                    .child(
                        gpui::canvas(
                            move |_, _, _| {},
                            move |bounds, _, window, cx| {
                                viewport.set((
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                ));
                                canvas_bounds.set(Some(bounds));
                                window.handle_input(
                                    &focus,
                                    ElementInputHandler::new(bounds, entity.clone()),
                                    cx,
                                );
                                let mut painter = painter.borrow_mut();
                                painter.flush_drops(cx);
                                for (page, off, scene) in &scenes {
                                    let (pw, ph) = page_sizes[*page];
                                    let x = bounds.origin.x
                                        + px(((f32::from(bounds.size.width)
                                            - pw * zoom)
                                            / 2.0)
                                            .max(16.0));
                                    let y = bounds.origin.y + px(off - scroll_y);
                                    // Paper + shadow.
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(x + px(3.0), y + px(3.0)),
                                            size: size(px(pw * zoom), px(ph * zoom)),
                                        },
                                        rgb(0x111111),
                                    ));
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(x, y),
                                            size: size(px(pw * zoom), px(ph * zoom)),
                                        },
                                        rgb(0xffffff),
                                    ));
                                    // Find highlights under the
                                    // glyphs: every match yellow,
                                    // the current match orange.
                                    // When the selection IS the
                                    // current match, the orange
                                    // replaces the blue selection
                                    // overlay for that range.
                                    for (find_page, r, current) in &find_rects {
                                        if find_page == page {
                                            window.paint_quad(fill(
                                                Bounds {
                                                    origin: point(
                                                        x + px(r.x * zoom),
                                                        y + px(r.y * zoom),
                                                    ),
                                                    size: size(
                                                        px(r.w * zoom),
                                                        px(r.h * zoom),
                                                    ),
                                                },
                                                if *current {
                                                    rgba(0xff9100aa)
                                                } else {
                                                    rgba(0xffd54f66)
                                                },
                                            ));
                                        }
                                    }
                                    if !find_current_active {
                                        for (sel_page, r) in &selection_rects {
                                            if sel_page == page {
                                                window.paint_quad(fill(
                                                    Bounds {
                                                        origin: point(
                                                            x + px(r.x * zoom),
                                                            y + px(r.y * zoom),
                                                        ),
                                                        size: size(
                                                            px(r.w * zoom),
                                                            px(r.h * zoom),
                                                        ),
                                                    },
                                                    rgba(0x2f6fed55),
                                                ));
                                            }
                                        }
                                    }
                                    let page_no = *page;
                                    let doc = doc.clone();
                                    let mut slot_source =
                                        move |slot: &wc_bridge::page_scene::RasterSlot,
                                              scale: f32|
                                              -> Option<SlotRaster> {
                                            let rect = slot.rect?;
                                            doc.borrow()
                                                .slot_raster(page_no, rect, scale)
                                                .map(|(width, height, bgra)| SlotRaster {
                                                    width,
                                                    height,
                                                    bgra,
                                                })
                                        };
                                    let stats = painter.paint_scene(
                                        window,
                                        cx,
                                        scene,
                                        PaintTarget {
                                            page: *page,
                                            origin: point(x, y),
                                            scale: zoom,
                                        },
                                        &mut slot_source,
                                    );
                                    if caret_visible
                                        && let Some((caret_page, r)) = &caret_rect
                                        && caret_page == page
                                    {
                                        window.paint_quad(fill(
                                            Bounds {
                                                origin: point(
                                                    x + px(r.x * zoom),
                                                    y + px(r.y * zoom),
                                                ),
                                                size: size(
                                                    px((r.w * zoom).max(2.0)),
                                                    px(r.h * zoom),
                                                ),
                                            },
                                            rgb(0x1a73e8),
                                        ));
                                    }
                                    println!(
                                        "paint page={} glyphs={} errors={} fills={} lines={} slots={} placeholder={}",
                                        page,
                                        stats.glyphs,
                                        stats.glyph_errors,
                                        stats.fills,
                                        stats.lines,
                                        stats.slots_painted,
                                        stats.slots_placeholder
                                    );
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .id("status-bar")
                    .role(Role::Status)
                    .aria_label(status.clone())
                    .px_3()
                    .py_1()
                    .bg(rgb(palette::TOOLBAR_BG))
                    .text_color(rgb(palette::TEXT_DIM))
                    .child(status),
            )
    }
}

impl Shell {
    fn page_origin(&self, page: usize) -> Option<Point<Pixels>> {
        let bounds = self.canvas_bounds.get()?;
        let zoom = self.effective_zoom();
        let (offsets, _, _) = self.page_offsets(zoom);
        let (pw, _) = self.doc.borrow().page_size(page);
        Some(point(
            bounds.origin.x + px(((f32::from(bounds.size.width) - pw * zoom) / 2.0).max(16.0)),
            bounds.origin.y + px(offsets.get(page)? - self.scroll_y),
        ))
    }
}

impl EntityInputHandler for Shell {
    /// Composition deferred (#11): returning false disables
    /// platform IME, so no composition ever starts and no
    /// synthetic commit is generated. Ordinary typing arrives
    /// as physical `key_char` in `on_key_down`.
    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        IME_COMPOSITION_SUPPORTED
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.doc.borrow().paragraph_text();
        let start = byte_for_utf16(&text, range.start);
        let end = byte_for_utf16(&text, range.end).max(start);
        *adjusted_range = Some(utf16_for_byte(&text, start)..utf16_for_byte(&text, end));
        Some(text[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let para = self.doc.borrow().paragraph_text();
        let (anchor, focus) = self.doc.borrow().paragraph_selection_bytes();
        let (a, f) = (
            utf16_for_byte(&para, anchor.min(para.len())),
            utf16_for_byte(&para, focus.min(para.len())),
        );
        Some(UTF16Selection {
            range: a.min(f)..a.max(f),
            reversed: anchor > focus,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        // No composition state exists (#11 deferred).
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        deferred_unmark_text(&mut self.doc.borrow_mut());
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        // Composition commit entry point: deferred (#11), total
        // no-op even if a platform delivers one despite IME
        // being disabled. Ordinary typing uses `on_key_down`.
        deferred_composition_commit(&mut self.doc.borrow_mut(), range, text);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        // Marked text is never stored or painted (#11 deferred).
        deferred_mark_text(
            &mut self.doc.borrow_mut(),
            range,
            new_text,
            new_selected_range,
        );
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let para = self.doc.borrow().paragraph_text();
        let zoom = self.effective_zoom();
        let start = byte_for_utf16(&para, range_utf16.start);
        let end = byte_for_utf16(&para, range_utf16.end).max(start);
        let (page, r) = self.doc.borrow().paragraph_range_rect(start, end)?;
        let origin = self.page_origin(page)?;
        Some(Bounds {
            origin: point(origin.x + px(r.x * zoom), origin.y + px(r.y * zoom)),
            size: size(px((r.w * zoom).max(2.0)), px(r.h * zoom)),
        })
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (page, x, y) = self.page_point(point)?;
        // Read-only probe: selection and page hint must not move.
        character_index_at(&self.doc.borrow(), page, x, y)
    }
}

pub fn run(path: Option<PathBuf>) {
    // Fixture-only screenshot harness (Dot PR #26 P2):
    // scripted edits require WC_SHOT + a demo flag explicitly
    // on (`=0` is off) and no supplied document. With a
    // supplied document the harness is disabled outright —
    // it can never edit the user's file.
    let fixture = demo_fixture(
        path.is_some(),
        env_flag_named("WC_SHOT"),
        env_flag_named("WC_DEMO_EDIT"),
        env_flag_named("WC_DEMO_BATCH9"),
        env_flag_named("WC_DEMO_BATCH10"),
        env_flag_named("WC_DEMO_BATCH11"),
        env_flag_named("WC_DEMO_BATCH12"),
        env_flag_named("WC_DEMO_BATCH13"),
        env_flag_named("WC_DEMO_BATCH14"),
        env_flag_named("WC_DEMO_BATCH15"),
        env_flag_named("WC_DEMO_BATCH17"),
        env_flag_named("WC_DEMO_BATCH18"),
        env_flag_named("WC_DEMO_BATCH19"),
        env_flag_named("WC_DEMO_BATCH20"),
        env_flag_named("WC_DEMO_BATCH21"),
        env_flag_named("WC_DEMO_BATCH22"),
        env_flag_named("WC_DEMO_BATCH23"),
        env_flag_named("WC_DEMO_BATCH24"),
        env_flag_named("WC_DEMO_BATCH25"),
        env_flag_named("WC_DEMO_BATCH26"),
        env_flag_named("WC_DEMO_BATCH27"),
        env_flag_named("WC_DEMO_BATCH28"),
        env_flag_named("WC_DEMO_BATCH29"),
        env_flag_named("WC_DEMO_BATCH30"),
        env_flag_named("WC_DEMO_BATCH31"),
    );
    if fixture.is_none()
        && (env_flag_named("WC_DEMO_EDIT")
            || env_flag_named("WC_DEMO_BATCH9")
            || env_flag_named("WC_DEMO_BATCH10")
            || env_flag_named("WC_DEMO_BATCH11")
            || env_flag_named("WC_DEMO_BATCH12")
            || env_flag_named("WC_DEMO_BATCH13")
            || env_flag_named("WC_DEMO_BATCH14")
            || env_flag_named("WC_DEMO_BATCH15")
            || env_flag_named("WC_DEMO_BATCH17")
            || env_flag_named("WC_DEMO_BATCH18")
            || env_flag_named("WC_DEMO_BATCH19")
            || env_flag_named("WC_DEMO_BATCH20")
            || env_flag_named("WC_DEMO_BATCH21")
            || env_flag_named("WC_DEMO_BATCH22")
            || env_flag_named("WC_DEMO_BATCH23")
            || env_flag_named("WC_DEMO_BATCH24")
            || env_flag_named("WC_DEMO_BATCH25")
            || env_flag_named("WC_DEMO_BATCH26")
            || env_flag_named("WC_DEMO_BATCH27")
            || env_flag_named("WC_DEMO_BATCH28")
            || env_flag_named("WC_DEMO_BATCH29")
            || env_flag_named("WC_DEMO_BATCH30")
            || env_flag_named("WC_DEMO_BATCH31"))
    {
        eprintln!(
            "demo harness disabled: scripted edits need WC_SHOT=1 and no document argument (fixture only)"
        );
    }
    let mut doc = match &path {
        Some(p) => DocumentView::open_path(p).unwrap_or_else(|e| {
            eprintln!("open {} failed: {e}; falling back to sample", p.display());
            DocumentView::sample()
        }),
        None => DocumentView::sample(),
    };
    let (doc_name, doc_pages, doc_words) = (doc.name.clone(), doc.page_count(), doc.word_count());
    println!("wordcraft-gpui alpha: {doc_name} pages={doc_pages} words={doc_words}");
    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(980.0), px(860.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|cx| Shell::new_with_dictionary(doc, fixture, custom_dictionary_path(), cx))
            },
        )
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_pages_expands_one_each_side() {
        let offsets = vec![0.0, 800.0, 1600.0, 2400.0];
        let heights = vec![792.0; 4];
        assert_eq!(visible_pages(&offsets, &heights, 0.0, 700.0), vec![0, 1]);
        assert_eq!(
            visible_pages(&offsets, &heights, 850.0, 700.0),
            vec![0, 1, 2]
        );
        assert_eq!(visible_pages(&offsets, &heights, 2500.0, 700.0), vec![2, 3]);
    }

    #[test]
    fn fit_width_clamped() {
        assert!((fit_width_zoom(660.0, 612.0) - 1.0).abs() < 0.01);
        assert_eq!(fit_width_zoom(200.0, 612.0), 0.5);
        assert_eq!(fit_width_zoom(5000.0, 612.0), 2.0);
    }
    fn doc_at_start() -> DocumentView {
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        doc
    }

    fn type_key(doc: &mut DocumentView, key: &str, key_char: Option<&str>) {
        if let Some(text) = ordinary_key_text(key, key_char, false, false, false, false) {
            insert_plain_text(doc, None, &text).unwrap();
        }
    }

    // ChatGPT High acceptance checklist (PR #19, option B):
    // no timing/text-match/held heuristic remains (composition
    // is disabled at the boundary); the tests below cover the
    // behavioral items.

    #[test]
    fn composition_disabled_at_input_boundary() {
        const { assert!(!IME_COMPOSITION_SUPPORTED) };
    }

    #[test]
    fn ordinary_typing_inserts_each_character_exactly_once() {
        let mut doc = doc_at_start();
        for ch in ["h", "i", " ", "a"] {
            type_key(&mut doc, ch, Some(ch));
        }
        // Engine autocapitalizes the first letter.
        assert!(doc.paragraph_text().starts_with("Hi a"));
        assert!(doc.dirty());
    }

    #[test]
    fn rapid_repeat_rollover_and_modifier_releases() {
        let mut doc = doc_at_start();
        // Rollover: Down a, Down b (releases in any order are
        // not input events here) inserts in arrival order.
        type_key(&mut doc, "a", Some("a"));
        type_key(&mut doc, "b", Some("b"));
        // Key repeat: every event inserts, no KeyUp needed.
        for _ in 0..5 {
            type_key(&mut doc, "x", Some("x"));
        }
        // Shift reflected in key_char; releasing Shift first
        // discards nothing.
        type_key(&mut doc, "a", Some("A"));
        assert!(doc.paragraph_text().starts_with("abxxxxxA"));
        // Command chords and navigation keys insert nothing.
        assert_eq!(
            ordinary_key_text("a", Some("a"), true, false, false, false),
            None
        );
        assert_eq!(
            ordinary_key_text("a", Some("a"), false, true, false, false),
            None
        );
        assert_eq!(
            ordinary_key_text("a", Some("a"), false, false, true, false),
            None
        );
        // AltGr character input is ordinary typing.
        assert_eq!(
            ordinary_key_text("e", Some("é"), false, false, true, true),
            Some("é".to_string())
        );
        for key in ["left", "enter", "tab", "backspace", "escape"] {
            assert_eq!(
                ordinary_key_text(key, Some("x"), false, false, false, false),
                None
            );
        }
        assert_eq!(
            ordinary_key_text("f1", None, false, false, false, false),
            None
        );
    }

    #[test]
    fn unicode_direct_input_and_explicit_range() {
        let mut doc = doc_at_start();
        assert!(insert_plain_text(&mut doc, None, "日本😀é").unwrap());
        assert!(doc.paragraph_text().starts_with("日本😀é"));
        // Explicit UTF-16 range replaces exactly that span
        // (日=1, 本=1, 😀=2 units).
        assert!(insert_plain_text(&mut doc, Some(0..4), "AB").unwrap());
        assert!(doc.paragraph_text().starts_with("ABé"));
        // Empty text over a range deletes it; empty at a caret
        // with no selection is a no-op.
        assert!(insert_plain_text(&mut doc, Some(0..2), "").unwrap());
        assert!(doc.paragraph_text().starts_with('é'));
        doc.nav("caret.home", false).unwrap();
        assert!(!insert_plain_text(&mut doc, None, "").unwrap());
    }

    #[test]
    fn composition_callbacks_cannot_mutate_document() {
        let mut doc = doc_at_start();
        let before = doc.paragraph_text();
        // Mark (any text/range), unmark, and commit (any
        // text/range, including empty-range delete) are no-ops.
        assert!(!deferred_mark_text(&mut doc, None, "かな", Some(0..2)));
        assert!(!deferred_mark_text(&mut doc, Some(0..3), "a", None));
        assert!(!deferred_unmark_text(&mut doc));
        assert!(!deferred_composition_commit(&mut doc, None, "かな"));
        assert!(!deferred_composition_commit(&mut doc, Some(0..3), "x"));
        assert!(!deferred_composition_commit(&mut doc, Some(0..3), ""));
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        // Ordinary typing still works immediately after.
        type_key(&mut doc, "z", Some("z"));
        assert!(doc.paragraph_text().starts_with('z'));
    }

    #[test]
    fn doc_switch_focus_and_caret_move_stale_composition_noop() {
        // Composition attempted in A, document switches to B:
        // every later composition callback is a no-op in B, and
        // ordinary typing in B is unaffected.
        let mut doc_a = doc_at_start();
        assert!(!deferred_mark_text(&mut doc_a, None, "かな", Some(0..2)));
        let mut doc_b = doc_at_start();
        let before_b = doc_b.paragraph_text();
        assert!(!deferred_composition_commit(&mut doc_b, None, "かな"));
        assert!(!deferred_composition_commit(&mut doc_b, Some(0..2), ""));
        assert!(!deferred_unmark_text(&mut doc_b));
        assert_eq!(doc_b.paragraph_text(), before_b);
        assert!(!doc_b.dirty());
        type_key(&mut doc_b, "q", Some("q"));
        assert!(doc_b.paragraph_text().starts_with('q'));

        // Caret/paragraph move and focus loss/gain (no state to
        // lose) likewise leave composition callbacks inert.
        let mut doc = doc_at_start();
        assert!(!deferred_mark_text(&mut doc, None, "a", Some(0..1)));
        doc.nav("caret.paraDown", false).unwrap();
        doc.nav("caret.paraDown", false).unwrap();
        let before = doc.paragraph_text();
        assert!(!deferred_composition_commit(&mut doc, None, "a"));
        assert!(!deferred_unmark_text(&mut doc));
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        type_key(&mut doc, "b", Some("b"));
        assert!(doc.paragraph_text().contains('b'));
    }

    #[test]
    fn plain_clipboard_preserved() {
        let mut doc = doc_at_start();
        doc.nav("caret.end", true).unwrap();
        let copied = doc.copy_plain().unwrap();
        assert!(!copied.is_empty());
        doc.nav("caret.home", false).unwrap();
        doc.paste_plain("Pasted: ").unwrap();
        assert!(doc.paragraph_text().starts_with("Pasted: "));
    }

    fn caret_rect_x(doc: &DocumentView) -> f32 {
        doc.caret_rect().map(|(_, r)| r.x + 1.0).unwrap_or(0.0)
    }

    #[test]
    fn character_index_rejects_other_paragraph() {
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        let (page, caret) = doc.caret_rect().unwrap();
        // Point at the caret: index in the caret paragraph.
        let idx = character_index_at(&doc, page, caret.x + 1.0, caret.y + caret.h / 2.0);
        assert_eq!(idx, Some(0));
        // Point far below (another paragraph): no index.
        let (pw, _) = doc.page_size(0);
        assert_eq!(character_index_at(&doc, 0, pw / 2.0, 400.0), None);
        // Probing preserves selection, caret, and page hint.
        doc.nav("caret.end", true).unwrap();
        let selection = doc.paragraph_selection_bytes();
        let caret = doc.caret_rect().map(|(p, r)| (p, r.x, r.y));
        let hint = doc.page_hint();
        let _ = character_index_at(&doc, 0, pw / 2.0, 400.0);
        let _ = character_index_at(&doc, page, caret_rect_x(&doc), 10.0);
        assert_eq!(doc.paragraph_selection_bytes(), selection);
        assert_eq!(doc.caret_rect().map(|(p, r)| (p, r.x, r.y)), caret);
        assert_eq!(doc.page_hint(), hint);
    }

    #[test]
    fn disabled_undo_redo_click_is_noninteractive() {
        // Dot PR #20 P2 regression: disabled toolbar Undo/Redo
        // clicks run nothing and leave revision/dirty untouched;
        // enabled clicks act exactly once.
        let mut doc = doc_at_start();
        assert!(!doc.can_undo() && !doc.can_redo() && !doc.dirty());
        let rev = doc.revision();
        assert!(!undo_redo_click(&mut doc, false));
        assert!(!undo_redo_click(&mut doc, true));
        assert_eq!(doc.revision(), rev);
        assert!(!doc.dirty());

        type_key(&mut doc, "x", Some("x"));
        assert!(doc.can_undo() && !doc.can_redo());
        let rev = doc.revision();
        assert!(!undo_redo_click(&mut doc, true));
        assert_eq!(doc.revision(), rev);
        assert!(undo_redo_click(&mut doc, false));
        assert!(doc.can_redo());
        assert!(undo_redo_click(&mut doc, true));
        assert!(!doc.can_redo());
    }

    #[test]
    fn utf16_byte_roundtrip() {
        let s = "a\u{1f600}b\u{65e5}";
        assert_eq!(utf16_len(s), 5);
        assert_eq!(byte_for_utf16(s, 0), 0);
        assert_eq!(byte_for_utf16(s, 1), 1);
        assert_eq!(byte_for_utf16(s, 3), 5);
        assert_eq!(byte_for_utf16(s, 99), s.len());
        assert_eq!(utf16_for_byte(s, 5), 3);
    }

    #[test]
    fn save_and_save_as_do_not_panic_and_clear_recovery() {
        // Dot PR #21 P1: Ok arm must not borrow the RefCell
        // while the RefMut from save() is still alive.
        let dir = std::env::temp_dir().join(format!("wc-shell-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.docx");
        let b = dir.join("b.docx");
        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        // Save As path.
        let saved = save_active(&doc, Some(&a)).unwrap();
        assert_eq!(saved, a);
        assert!(!doc.borrow().dirty());
        // Edit + recovery copy present, then plain Save.
        {
            let mut d = doc.borrow_mut();
            d.nav("caret.docStart", false).unwrap();
            d.insert_text("Edit ").unwrap();
            d.autosave_recovery().unwrap();
        }
        assert!(doc.borrow().recovery_path().exists());
        let saved = save_active(&doc, None).unwrap();
        assert_eq!(saved, a);
        assert!(!doc.borrow().dirty(), "status Saved state: clean");
        assert!(
            !doc.borrow().recovery_path().exists(),
            "recovery cleaned after save"
        );
        // Save As again to a new target.
        doc.borrow_mut().insert_text("More ").unwrap();
        assert_eq!(save_active(&doc, Some(&b)).unwrap(), b);
        assert!(!doc.borrow().dirty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn close_guard_reads_active_document() {
        // Dot PR #21 P1: open B from clean A, edit B, close must
        // be refused even though A (captured at install) is clean.
        let confirm: DiscardConfirm = Rc::new(RefCell::new(None));
        let a = Rc::new(RefCell::new(DocumentView::sample()));
        let active = Rc::new(RefCell::new(a.clone()));
        assert!(close_allowed(&active, &confirm), "clean A closes");

        let mut b_doc = DocumentView::sample();
        b_doc.nav("caret.docStart", false).unwrap();
        b_doc.insert_text("Unsaved B ").unwrap();
        let b = Rc::new(RefCell::new(b_doc));
        *active.borrow_mut() = b.clone();
        assert!(!close_allowed(&active, &confirm), "dirty B refused");
        assert!(close_allowed(&active, &confirm), "second attempt discards");

        // Confirmation is bound to (document, revision): a new
        // edit after arming re-arms the guard.
        b.borrow_mut().insert_text("newer ").unwrap();
        assert!(!close_allowed(&active, &confirm), "new revision refused");
        // Arming for B never authorizes discarding dirty C.
        let mut c_doc = DocumentView::sample();
        c_doc.nav("caret.docStart", false).unwrap();
        c_doc.insert_text("Unsaved C ").unwrap();
        *active.borrow_mut() = Rc::new(RefCell::new(c_doc));
        assert!(!close_allowed(&active, &confirm), "dirty C refused");
    }

    #[test]
    fn autosave_never_overwrites_pending_recovery_offer() {
        // Dot PR #21 P1: while an offer pends, autosave writes
        // the session path; the offered copy stays untouched.
        let offered = PathBuf::from("/tmp/doc.wc-recovery.docx");
        let session = session_recovery_path_n(&offered, 1);
        assert_ne!(session, offered);
        assert_eq!(autosave_target(Some(&session)), Some(session));
        assert_eq!(
            autosave_target(None),
            None,
            "no reserved slot: refuse, never the shared main path"
        );
    }

    #[test]
    fn discard_confirmation_is_bound_to_action() {
        // Dot PR #21 round 2 P1: arming one action must never
        // authorize another. Open -> Close and Close -> Recover
        // each need their own second attempt.
        let confirm: DiscardConfirm = Rc::new(RefCell::new(None));
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        doc.insert_text("Unsaved ").unwrap();

        // First Open arms Open only; Close is still refused
        // (and re-arms as Close), Recover likewise.
        assert!(!discard_allowed(&doc, &confirm, DiscardAction::Open));
        assert!(
            !discard_allowed(&doc, &confirm, DiscardAction::Close),
            "Open arming must not authorize Close"
        );
        let candidate = PathBuf::from("/tmp/doc.wc-recovery.docx");
        assert!(
            !discard_allowed(&doc, &confirm, DiscardAction::Recover(candidate.clone())),
            "Close arming must not authorize Recover"
        );
        // Second attempt at the same action proceeds.
        assert!(discard_allowed(
            &doc,
            &confirm,
            DiscardAction::Recover(candidate)
        ));
        // …but that does not authorize Open or Close either.
        assert!(!discard_allowed(&doc, &confirm, DiscardAction::Open));
        assert!(discard_allowed(&doc, &confirm, DiscardAction::Open));
        assert!(!discard_allowed(&doc, &confirm, DiscardAction::Close));
        assert!(discard_allowed(&doc, &confirm, DiscardAction::Close));
    }

    /// Dot PR #34 P3 confirm interaction: confirmations bind
    /// to the content revision, not the paint generation.
    /// Toggling spellcheck (paint-only) between arming and
    /// confirming must neither disarm a discard confirmation
    /// nor stale a lossy-save warning — the content the user
    /// was warned about is unchanged. A real edit after
    /// arming still re-arms both.
    #[test]
    fn spellcheck_toggle_does_not_disarm_confirmations() {
        let confirm: DiscardConfirm = Rc::new(RefCell::new(None));
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        doc.insert_text("Unsaved ").unwrap();
        assert!(doc.dirty() && doc.spellcheck_enabled());

        // Arm Close, toggle spellcheck off, confirm: the
        // second attempt still discards.
        assert!(!discard_allowed(&doc, &confirm, DiscardAction::Close));
        let paint = doc.paint_generation();
        assert!(!doc.set_spellcheck(false).unwrap());
        assert!(doc.paint_generation() > paint, "paint moved");
        assert!(
            discard_allowed(&doc, &confirm, DiscardAction::Close),
            "paint-only toggle must not disarm the discard confirmation"
        );

        // Same for an armed lossy-save warning, toggling back on.
        let pending = PendingLossy::arm(&doc, PathBuf::from("notes.md"), DocFormat::Markdown);
        assert!(doc.set_spellcheck(true).unwrap());
        assert!(
            pending.is_current(&doc),
            "paint-only toggle must not stale the lossy warning"
        );

        // A real edit re-arms both: content changed after the
        // warning, so neither confirmation covers it.
        doc.insert_text("newer ").unwrap();
        assert!(!pending.is_current(&doc), "edit stales the lossy warning");
        assert!(
            !discard_allowed(&doc, &confirm, DiscardAction::Close),
            "edit re-arms the discard confirmation"
        );
        assert!(discard_allowed(&doc, &confirm, DiscardAction::Close));
    }

    #[test]
    fn second_crash_offers_both_recovery_candidates() {
        // Dot PR #21 round 2 P2: main recovery + previous
        // session autosave both exist after a second crash.
        // Both are candidates, and the next autosave target is
        // a fresh path that overwrites neither.
        let dir = std::env::temp_dir().join(format!("wc-two-crash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let recovery = recovery_path_for_test(&doc_path);
        let session = session_recovery_path_n(&recovery, 1);
        std::fs::write(&recovery, b"first crash").unwrap();
        std::fs::write(&session, b"second crash").unwrap();

        let candidates = recovery_candidates(&recovery);
        assert_eq!(candidates, vec![recovery.clone(), session.clone()]);
        let fresh = fresh_session_path(&recovery).unwrap();
        assert!(
            !candidates.contains(&fresh),
            "autosave target overwrites no candidate"
        );
        assert_eq!(fresh, session_recovery_path_n(&recovery, 2));
        // Deciding one candidate leaves the other offered.
        std::fs::remove_file(&recovery).unwrap();
        assert_eq!(recovery_candidates(&recovery), vec![session]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_confirmation_is_bound_to_candidate() {
        // Dot PR #21 round 3 P2: dirty doc, click Recover on
        // candidate 1 (arms), then candidate 2 must NOT proceed
        // on its first click; only 2 -> 2 does.
        let confirm: DiscardConfirm = Rc::new(RefCell::new(None));
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        doc.insert_text("Unsaved ").unwrap();
        let cand1 = PathBuf::from("/tmp/doc.wc-recovery.docx");
        let cand2 = PathBuf::from("/tmp/doc.wc-session-recovery.docx");
        assert!(!discard_allowed(
            &doc,
            &confirm,
            DiscardAction::Recover(cand1)
        ));
        assert!(
            !discard_allowed(&doc, &confirm, DiscardAction::Recover(cand2.clone())),
            "candidate 1 arming must not authorize candidate 2"
        );
        assert!(
            discard_allowed(&doc, &confirm, DiscardAction::Recover(cand2)),
            "second click on candidate 2 proceeds"
        );
    }

    #[test]
    fn session_recovery_slots_full_refuses_autosave() {
        // Dot PR #21 round 3 P2: discovery and allocation share
        // 1..=64; with every slot undecided there is no fresh
        // path and autosave refuses instead of overwriting.
        let dir = std::env::temp_dir().join(format!("wc-slots-full-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let recovery = recovery_path_for_test(&dir.join("doc.docx"));
        std::fs::write(&recovery, b"main").unwrap();
        for n in 1..=MAX_SESSION_RECOVERY {
            std::fs::write(session_recovery_path_n(&recovery, n), b"candidate").unwrap();
        }
        let candidates = recovery_candidates(&recovery);
        assert_eq!(candidates.len(), 1 + MAX_SESSION_RECOVERY as usize);
        assert!(
            candidates.contains(&session_recovery_path_n(&recovery, 17)),
            "session17 is offered, not lost"
        );
        assert!(
            candidates.contains(&session_recovery_path_n(&recovery, MAX_SESSION_RECOVERY)),
            "last slot is offered"
        );
        assert_eq!(fresh_session_path(&recovery), None, "no slot to write");
        assert_eq!(
            autosave_target(None),
            None,
            "autosave refuses while offers pend with no free slot"
        );
        // Freeing one slot makes exactly that slot allocatable.
        let freed = session_recovery_path_n(&recovery, 17);
        std::fs::remove_file(&freed).unwrap();
        assert_eq!(fresh_session_path(&recovery), Some(freed));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_as_then_timer_autosave_preserves_target_recovery() {
        // Dot PR #21 round 4 P1: open A (its own offer
        // pending), Save As onto B which has an undecided
        // recovery copy, edit, timer autosave, then Save.
        // B's recovery bytes must survive both writes, and
        // A/B offers keep separate origins.
        let dir = std::env::temp_dir().join(format!("wc-saveas-target-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.docx");
        let b = dir.join("b.docx");
        let a_recovery = recovery_path_for_test(&a);
        let b_recovery = recovery_path_for_test(&b);
        std::fs::write(&b, b"saved B").unwrap();
        std::fs::write(&b_recovery, b"B crash edits").unwrap();

        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc, Some(&a)).unwrap();
        std::fs::write(&a_recovery, b"A crash edits").unwrap();
        let mut state = RecoveryState::new(&mut doc.borrow_mut());
        assert_eq!(state.offer_paths(), vec![a_recovery.clone()]);

        doc.borrow_mut().insert_text("Edit ").unwrap();
        save_active(&doc, Some(&b)).unwrap();
        state.after_save(&mut doc.borrow_mut());
        // Both candidates offered, origins kept separate.
        let origins: Vec<_> = state
            .offers
            .iter()
            .map(|o| (o.path.clone(), o.original.clone()))
            .collect();
        assert!(origins.contains(&(a_recovery.clone(), Some(a.clone()))));
        assert!(origins.contains(&(b_recovery.clone(), Some(b.clone()))));

        // Timer autosave after another edit: writes the
        // session slot, never B's (or A's) recovery copy.
        doc.borrow_mut().insert_text("More ").unwrap();
        let target = state.autosave_target(&mut doc.borrow_mut()).unwrap();
        assert_ne!(target, b_recovery);
        assert_ne!(target, a_recovery);
        doc.borrow_mut().autosave_recovery_to(&target).unwrap();
        assert_eq!(std::fs::read(&b_recovery).unwrap(), b"B crash edits");
        assert_eq!(std::fs::read(&a_recovery).unwrap(), b"A crash edits");

        // Explicit Save afterwards still must not delete the
        // undecided B (or A) recovery copy.
        save_active(&doc, None).unwrap();
        state.after_save(&mut doc.borrow_mut());
        assert_eq!(std::fs::read(&b_recovery).unwrap(), b"B crash edits");
        assert_eq!(std::fs::read(&a_recovery).unwrap(), b"A crash edits");
        assert!(state.offer_paths().contains(&b_recovery));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn discard_freed_slot_reallocates_autosave_session() {
        // Dot PR #21 round 4 P2: all 64 session slots full at
        // Open (autosave paused); Discard one while other
        // offers remain, and the timer must write into the
        // freed slot instead of staying paused.
        let dir = std::env::temp_dir().join(format!("wc-discard-slot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"main candidate").unwrap();
        for n in 1..=MAX_SESSION_RECOVERY {
            std::fs::write(session_recovery_path_n(&recovery, n), b"candidate").unwrap();
        }
        let mut state = RecoveryState::new(&mut doc.borrow_mut());
        assert_eq!(state.session, None, "slots full: autosave paused");
        assert_eq!(state.autosave_target(&mut doc.borrow_mut()), None);

        let freed = session_recovery_path_n(&recovery, 17);
        state.discard(&mut doc.borrow_mut(), &freed).unwrap();
        assert!(!state.offers.is_empty(), "other offers remain");
        assert_eq!(state.session.as_deref(), Some(freed.as_path()));

        // Timer autosave now lands in the freed slot; every
        // remaining candidate keeps its bytes.
        doc.borrow_mut().insert_text("Edit ").unwrap();
        let target = state.autosave_target(&mut doc.borrow_mut()).unwrap();
        assert_eq!(target, freed);
        doc.borrow_mut().autosave_recovery_to(&target).unwrap();
        assert!(target.exists());
        assert_eq!(std::fs::read(&recovery).unwrap(), b"main candidate");
        assert_eq!(
            std::fs::read(session_recovery_path_n(&recovery, 18)).unwrap(),
            b"candidate"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_untitled_candidate_keeps_no_path() {
        // Dot PR #21 round 5 P1: untitled offer (original
        // None) -> Save As B -> Recover untitled -> Ctrl+S
        // used to write over B because origin fell back to the
        // active path. Origin must stay None, so Save opens
        // the Save As dialog and B's bytes never change.
        let dir = std::env::temp_dir().join(format!("wc-untitled-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let b = dir.join("b.docx");
        let untitled_recovery = dir.join("untitled.wc-recovery.docx");
        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        // Recovery-pattern names are rejected as save targets;
        // fixture copies a saved docx into place instead.
        let seed = dir.join("seed.docx");
        save_active(&doc, Some(&seed)).unwrap();
        std::fs::copy(&seed, &untitled_recovery).unwrap();
        std::fs::write(&b, b"saved B").unwrap();
        // Active document is now B (Save As), offer is untitled.
        save_active(&doc, Some(&b)).unwrap();
        let b_bytes = std::fs::read(&b).unwrap();
        let offers = [RecoveryOffer {
            path: untitled_recovery.clone(),
            original: None,
            identity: file_identity(&untitled_recovery),
        }];
        let offer = offers.iter().find(|o| o.path == untitled_recovery).unwrap();
        assert_eq!(offer.original, None);
        let recovered =
            DocumentView::open_recovery(&untitled_recovery, offer.original.as_deref()).unwrap();
        assert_eq!(recovered.path(), None, "Save must open Save As dialog");
        assert_eq!(std::fs::read(&b).unwrap(), b_bytes);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn two_instances_reserve_different_session_slots() {
        // Dot PR #21 round 5 P2: two instances, same document,
        // same empty slot before either timer writes. Atomic
        // reservation gives them different slots, and cleanup
        // never deletes a slot file this session did not write.
        let dir = std::env::temp_dir().join(format!("wc-two-inst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"main candidate").unwrap();
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        let mut doc2 = DocumentView::open_path(&doc_path).unwrap();
        let mut state2 = RecoveryState::new(&mut doc2);
        let slot1 = state1.session.clone().unwrap();
        let slot2 = state2.session.clone().unwrap();
        assert_ne!(slot1, slot2, "instances must not share a slot");

        // A file appearing at slot1 that this session never
        // wrote (the other instance's autosave) survives
        // after_save cleanup byte-identical.
        std::fs::write(&slot1, b"other instance autosave").unwrap();
        state1.after_save(&mut doc1.borrow_mut());
        assert_eq!(std::fs::read(&slot1).unwrap(), b"other instance autosave");
        // Reservation lock released (marker file stays by
        // design): slot1's file exists so it is a candidate
        // now, but its lock no longer blocks allocation.
        state2.release_session(Some(&mut doc2));
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn failed_promotion_keeps_autosave_and_reservation() {
        // Dot PR #21 round 6 P1: discarding the last offer
        // promotes the session autosave to the main recovery
        // copy; when that rename fails, cleanup used to delete
        // the only autosave copy. File, reservation, and an
        // error must all survive.
        let dir = std::env::temp_dir().join(format!("wc-promote-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        // Main recovery path is a directory: it is offered as
        // a candidate, Discard cannot remove it, and the
        // promotion rename onto it must fail.
        std::fs::create_dir_all(&recovery).unwrap();
        let mut state = RecoveryState::new(&mut doc.borrow_mut());
        assert_eq!(state.offer_paths(), vec![recovery.clone()]);
        let slot = state.session.clone().unwrap();
        doc.borrow_mut().insert_text("Edit ").unwrap();
        let target = state.autosave_target(&mut doc.borrow_mut()).unwrap();
        assert_eq!(target, slot);
        doc.borrow_mut().autosave_recovery_to(&target).unwrap();
        state.note_autosave_written(&target);
        let bytes = std::fs::read(&slot).unwrap();

        let err = state.discard(&mut doc.borrow_mut(), &recovery).unwrap_err();
        assert!(err.contains("promotion failed"), "error surfaced: {err}");
        assert_eq!(
            std::fs::read(&slot).unwrap(),
            bytes,
            "autosave byte-identical"
        );
        assert_eq!(state.session.as_deref(), Some(slot.as_path()));
        assert!(state.session_written);
        // Reservation still held: another state cannot take
        // this slot (its file exists and lock is held).
        let mut doc2 = DocumentView::open_path(&doc_path).unwrap();
        let state2 = RecoveryState::new(&mut doc2);
        assert_ne!(state2.session.as_deref(), Some(slot.as_path()));
        drop(state2);
        drop(state);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn drop_releases_reservation_without_deleting_data() {
        // Dot PR #21 round 6 P2: Open replaces RecoveryState
        // wholesale; the old reservation leaked (no Drop), so
        // reopening with pending offers exhausted slots. Drop
        // releases only the lock: an unwritten slot is
        // reservable again, a written file stays as data.
        let dir = std::env::temp_dir().join(format!("wc-drop-reserve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"main candidate").unwrap();

        let state = RecoveryState::new(&mut doc.borrow_mut());
        let slot = state.session.clone().unwrap();
        // Simulate Open replacing the state before any write.
        drop(state);
        let mut doc2 = DocumentView::open_path(&doc_path).unwrap();
        let state2 = RecoveryState::new(&mut doc2);
        assert_eq!(
            state2.session.as_deref(),
            Some(slot.as_path()),
            "unwritten slot reservable again after drop"
        );
        // Written data survives drop and becomes a candidate.
        std::fs::write(&slot, b"session autosave").unwrap();
        drop(state2);
        assert_eq!(std::fs::read(&slot).unwrap(), b"session autosave");
        let mut doc3 = DocumentView::open_path(&doc_path).unwrap();
        let state3 = RecoveryState::new(&mut doc3);
        assert!(state3.offer_paths().contains(&slot));
        assert_ne!(state3.session.as_deref(), Some(slot.as_path()));
        drop(state3);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn two_instances_without_offers_never_share_autosave_target() {
        // Dot PR #21 round 6 P2: no offers pending, two
        // instances both targeted the main recovery path
        // before either wrote; one Save deleted the other's
        // autosave. Targets must differ from the start.
        let dir = std::env::temp_dir().join(format!("wc-two-no-offer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert!(state1.offers.is_empty() && state2.offers.is_empty());

        // Targets are decided before either instance writes.
        let target1 = state1.autosave_target(&mut doc1.borrow_mut()).unwrap();
        let target2 = state2.autosave_target(&mut doc2.borrow_mut()).unwrap();
        assert_ne!(target1, target2);
        assert_ne!(target1, recovery);
        assert_ne!(target2, recovery);

        doc1.borrow_mut().insert_text("One ").unwrap();
        doc1.borrow_mut().autosave_recovery_to(&target1).unwrap();
        state1.note_autosave_written(&target1);
        doc2.borrow_mut().insert_text("Two ").unwrap();
        doc2.borrow_mut().autosave_recovery_to(&target2).unwrap();
        state2.note_autosave_written(&target2);
        let bytes2 = std::fs::read(&target2).unwrap();

        // Instance 1 saves explicitly: its own autosave is
        // cleaned up, instance 2's copy stays byte-identical.
        save_active(&doc1, None).unwrap();
        state1.after_save(&mut doc1.borrow_mut());
        assert_eq!(std::fs::read(&target2).unwrap(), bytes2);
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn promotion_transfers_ownership_before_slot_reuse() {
        // Dot PR #21 round 7 P1: A promotes slot1 -> main on
        // Discard, lock released, B takes slot1 and writes;
        // A's later Save used to delete B's autosave because
        // slot1 stayed in A's own-recovery set.
        let dir = std::env::temp_dir().join(format!("wc-promote-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"main candidate").unwrap();
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        let slot = state1.session.clone().unwrap();
        doc1.borrow_mut().insert_text("One ").unwrap();
        let target = state1.autosave_target(&mut doc1.borrow_mut()).unwrap();
        assert_eq!(target, slot);
        doc1.borrow_mut().autosave_recovery_to(&target).unwrap();
        state1.note_autosave_written(&target);

        // Discard last offer: promotion slot -> main.
        state1.discard(&mut doc1.borrow_mut(), &recovery).unwrap();
        assert!(recovery.exists(), "promoted main copy exists");
        assert!(!slot.exists(), "slot moved to main");
        assert!(!doc1.borrow().is_own_recovery(&slot));
        assert!(doc1.borrow().is_own_recovery(&recovery));

        // B takes the freed slot1 and writes its autosave.
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert_eq!(state2.session.as_deref(), Some(slot.as_path()));
        doc2.borrow_mut().insert_text("Two ").unwrap();
        let target2 = state2.autosave_target(&mut doc2.borrow_mut()).unwrap();
        doc2.borrow_mut().autosave_recovery_to(&target2).unwrap();
        state2.note_autosave_written(&target2);
        let bytes2 = std::fs::read(&slot).unwrap();

        // A saves explicitly: B's slot1 autosave byte-identical.
        save_active(&doc1, None).unwrap();
        state1.after_save(&mut doc1.borrow_mut());
        assert_eq!(std::fs::read(&slot).unwrap(), bytes2);
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn locked_slot_is_not_offered_or_discarded() {
        // Dot PR #21 round 7 P1: B opens after A autosaved
        // into locked slot1; existence-only discovery offered
        // it and B's Discard deleted A's active autosave.
        let dir = std::env::temp_dir().join(format!("wc-locked-slot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        let slot = state1.session.clone().unwrap();
        doc1.borrow_mut().insert_text("One ").unwrap();
        let target = state1.autosave_target(&mut doc1.borrow_mut()).unwrap();
        doc1.borrow_mut().autosave_recovery_to(&target).unwrap();
        state1.note_autosave_written(&target);
        let bytes = std::fs::read(&slot).unwrap();

        // B opens: A's locked slot is not a candidate.
        assert!(!recovery_candidates(&recovery).contains(&slot));
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert!(!state2.offer_paths().contains(&slot));
        assert_ne!(state2.session.as_deref(), Some(slot.as_path()));

        // Even a forced Discard/Recover validation refuses.
        assert!(candidate_active_elsewhere(&slot, state2.session.as_deref()));
        let err = state2.discard(&mut doc2.borrow_mut(), &slot).unwrap_err();
        assert!(err.contains("active autosave"), "error surfaced: {err}");
        assert_eq!(std::fs::read(&slot).unwrap(), bytes);
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_transfers_ownership_off_candidate_slot() {
        // Dot PR #21 round 8 P1: A recovers slot1 into slot2
        // and deletes slot1, but slot1 stayed in A's
        // own-recovery set; B then took slot1, autosaved, and
        // A's Save deleted B's copy.
        let dir = std::env::temp_dir().join(format!("wc-rec-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        let slot1 = session_recovery_path_n(&recovery, 1);
        std::fs::copy(&doc_path, &slot1).unwrap();
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        assert!(state1.offer_paths().contains(&slot1));
        let slot2 = state1.session.clone().unwrap();
        assert_ne!(slot2, slot1);

        // A recovers slot1; content autosaves to slot2.
        let recovered = Rc::new(RefCell::new(
            DocumentView::open_recovery(&slot1, Some(&doc_path)).unwrap(),
        ));
        finish_recover_autosave(&recovered, &mut state1, &slot1, &slot2).unwrap();
        assert!(!slot1.exists(), "candidate consumed");
        assert!(!recovered.borrow().is_own_recovery(&slot1));
        assert!(recovered.borrow().is_own_recovery(&slot2));

        // B takes freed slot1 and autosaves there.
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert_eq!(state2.session.as_deref(), Some(slot1.as_path()));
        doc2.borrow_mut().insert_text("Two ").unwrap();
        let target2 = state2.autosave_target(&mut doc2.borrow_mut()).unwrap();
        doc2.borrow_mut().autosave_recovery_to(&target2).unwrap();
        state2.note_autosave_written(&target2);
        let bytes2 = std::fs::read(&slot1).unwrap();

        // A saves explicitly: B's slot1 autosave byte-identical.
        save_active(&recovered, None).unwrap();
        state1.after_save(&mut recovered.borrow_mut());
        assert_eq!(std::fs::read(&slot1).unwrap(), bytes2);
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stale_discard_does_not_delete_new_promotion() {
        // Dot PR #21 round 8 P1: A and B both offered the same
        // main copy. A discards it and promotes its autosave
        // onto main; B's stale Discard must not delete A's
        // newly promoted copy.
        let dir = std::env::temp_dir().join(format!("wc-stale-disc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"old main candidate").unwrap();
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert!(state1.offer_paths().contains(&recovery));
        assert!(state2.offer_paths().contains(&recovery));

        // A autosaves, then discards main: promotion to main.
        doc1.borrow_mut().insert_text("One ").unwrap();
        let target1 = state1.autosave_target(&mut doc1.borrow_mut()).unwrap();
        doc1.borrow_mut().autosave_recovery_to(&target1).unwrap();
        state1.note_autosave_written(&target1);
        state1.discard(&mut doc1.borrow_mut(), &recovery).unwrap();
        let promoted = std::fs::read(&recovery).unwrap();
        assert_ne!(promoted, b"old main candidate");

        // B's stale Discard refuses; promoted copy intact and
        // re-offered under its new identity for a fresh call.
        let err = state2
            .discard(&mut doc2.borrow_mut(), &recovery)
            .unwrap_err();
        assert!(err.contains("changed since it was offered"), "{err}");
        assert_eq!(std::fs::read(&recovery).unwrap(), promoted);
        assert!(state2.offer_paths().contains(&recovery));
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_autosave_failure_keeps_candidate_no_panic() {
        // Dot PR #21 round 8 P2: matching on the RefMut
        // temporary kept it alive into the Err arm, which
        // borrowed again and panicked when the recover
        // autosave write failed. Candidate must stay offered.
        let dir = std::env::temp_dir().join(format!("wc-rec-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::copy(&doc_path, &recovery).unwrap();
        let candidate_bytes = std::fs::read(&recovery).unwrap();
        let mut state = RecoveryState::new(&mut doc1.borrow_mut());
        assert!(state.offer_paths().contains(&recovery));

        let recovered = Rc::new(RefCell::new(
            DocumentView::open_recovery(&recovery, Some(&doc_path)).unwrap(),
        ));
        // Target is a directory: the atomic write must fail.
        let blocked = dir.join("blocked.docx");
        std::fs::create_dir_all(&blocked).unwrap();
        let err = finish_recover_autosave(&recovered, &mut state, &recovery, &blocked).unwrap_err();
        assert!(err.contains("candidate kept"), "{err}");
        assert!(state.offer_paths().contains(&recovery));
        assert_eq!(std::fs::read(&recovery).unwrap(), candidate_bytes);
        assert!(!recovered.borrow().is_own_recovery(&recovery));
        drop(state);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_cleanup_keeps_other_instances_promotion() {
        // Dot PR #21 round 9 P1: A promotes its autosave to
        // main; B is offered that main copy, edits, discards
        // it (identity matches) and promotes its own autosave
        // onto main. A's Save cleanup owned the main *path*
        // and deleted B's promotion. Ownership is now the
        // exact file version, checked under the lock.
        let dir = std::env::temp_dir().join(format!("wc-save-prom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"old main candidate").unwrap();
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        doc1.borrow_mut().insert_text("One ").unwrap();
        let target1 = state1.autosave_target(&mut doc1.borrow_mut()).unwrap();
        doc1.borrow_mut().autosave_recovery_to(&target1).unwrap();
        state1.note_autosave_written(&target1);
        state1.discard(&mut doc1.borrow_mut(), &recovery).unwrap();
        assert!(doc1.borrow().is_own_recovery(&recovery));

        // B opens, is offered A's promotion, edits, discards
        // it and promotes its own autosave onto main.
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert!(state2.offer_paths().contains(&recovery));
        doc2.borrow_mut().insert_text("Two ").unwrap();
        let target2 = state2.autosave_target(&mut doc2.borrow_mut()).unwrap();
        doc2.borrow_mut().autosave_recovery_to(&target2).unwrap();
        state2.note_autosave_written(&target2);
        state2.discard(&mut doc2.borrow_mut(), &recovery).unwrap();
        let promoted_b = std::fs::read(&recovery).unwrap();

        // A saves explicitly: B's promotion byte-identical,
        // and A is offered it as a fresh candidate instead.
        save_active(&doc1, None).unwrap();
        state1.after_save(&mut doc1.borrow_mut());
        assert_eq!(std::fs::read(&recovery).unwrap(), promoted_b);
        assert!(state1.offer_paths().contains(&recovery));
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn operation_lock_failure_stops_discard() {
        // Dot PR #21 round 9 P2: lock_recovery_operation
        // returned None on failure and Discard/Recover
        // mutated unlocked. A .reserve marker that is a
        // directory must stop the operation, candidate and
        // offer intact.
        let dir = std::env::temp_dir().join(format!("wc-lock-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"candidate bytes").unwrap();
        std::fs::create_dir_all(session_reserve_path(&recovery)).unwrap();
        assert!(lock_recovery_operation(&recovery).is_err());
        let mut state = RecoveryState::new(&mut doc1.borrow_mut());
        assert!(state.offer_paths().contains(&recovery));
        let err = state
            .discard(&mut doc1.borrow_mut(), &recovery)
            .unwrap_err();
        assert!(err.contains("cannot lock"), "{err}");
        assert_eq!(std::fs::read(&recovery).unwrap(), b"candidate bytes");
        assert!(state.offer_paths().contains(&recovery));
        drop(state);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stale_offer_never_deletes_new_instances_autosave() {
        // Dot PR #21 round 10 P1: A and B are both offered
        // slot1; A discards it without promotion. B's stale
        // Discard was refused but kept the offer with
        // identity None; C then reused slot1, autosaved and
        // crashed (lock released), and B's next Discard
        // skipped the identity check (None) and deleted C's
        // copy. Now: the vanished offer is revoked, a
        // reappeared file is a fresh offer, and Discard
        // requires both identities present and equal — B's
        // stale click keeps C's bytes, only a fresh decision
        // on the re-offered copy may delete it.
        let dir = std::env::temp_dir().join(format!("wc-stale-slot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc1 = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc1, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        let slot1 = session_recovery_path_n(&recovery, 1);
        std::fs::write(&slot1, b"old slot1 candidate").unwrap();
        let mut state1 = RecoveryState::new(&mut doc1.borrow_mut());
        let doc2 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state2 = RecoveryState::new(&mut doc2.borrow_mut());
        assert!(state1.offer_paths().contains(&slot1));
        assert!(state2.offer_paths().contains(&slot1));

        // A discards slot1, no autosave to promote.
        state1.discard(&mut doc1.borrow_mut(), &slot1).unwrap();
        assert!(!slot1.exists());

        // B's stale Discard refuses and the offer is revoked
        // (file gone), not retained with identity None.
        let err = state2.discard(&mut doc2.borrow_mut(), &slot1).unwrap_err();
        assert!(err.contains("changed since it was offered"), "{err}");
        assert!(!state2.offer_paths().contains(&slot1));

        // C reuses slot1, autosaves, crashes: lock released,
        // file remains as an undecided candidate.
        let doc3 = Rc::new(RefCell::new(DocumentView::open_path(&doc_path).unwrap()));
        let mut state3 = RecoveryState::new(&mut doc3.borrow_mut());
        doc3.borrow_mut().insert_text("Cee ").unwrap();
        let target3 = state3.autosave_target(&mut doc3.borrow_mut()).unwrap();
        assert_eq!(target3, slot1);
        doc3.borrow_mut().autosave_recovery_to(&target3).unwrap();
        state3.note_autosave_written(&target3);
        let bytes_c = std::fs::read(&slot1).unwrap();
        drop(state3);

        // B's stale Discard must not delete C's copy; it is
        // re-offered fresh for a new decision.
        let err = state2.discard(&mut doc2.borrow_mut(), &slot1).unwrap_err();
        assert!(err.contains("changed since it was offered"), "{err}");
        assert_eq!(std::fs::read(&slot1).unwrap(), bytes_c);
        assert!(state2.offer_paths().contains(&slot1));

        // Fresh decision on the re-offered copy works.
        state2.discard(&mut doc2.borrow_mut(), &slot1).unwrap();
        assert!(!slot1.exists());
        drop(state1);
        drop(state2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn discard_of_own_newly_reserved_slot_refuses_without_deadlock() {
        // Dot PR #21 round 11 P2: all 64 slots full, so B
        // has no session slot. A deletes slot1; B's stale
        // Discard of slot1 refreshes first, which reserves
        // the freed slot1 for B itself, and the operation
        // lock then blocked forever on the marker B already
        // held as its reservation — UI deadlock. Discard must
        // refuse the now-own slot with an error (this test
        // completing at all is the no-deadlock proof), the
        // stale offer revoked, other candidates intact, and
        // B's autosave able to use the slot.
        let dir = std::env::temp_dir().join(format!("wc-discard-own-slot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc_path = dir.join("doc.docx");
        let doc = Rc::new(RefCell::new(DocumentView::sample()));
        save_active(&doc, Some(&doc_path)).unwrap();
        let recovery = recovery_path_for_test(&doc_path);
        std::fs::write(&recovery, b"main candidate").unwrap();
        for n in 1..=MAX_SESSION_RECOVERY {
            std::fs::write(session_recovery_path_n(&recovery, n), b"candidate").unwrap();
        }
        let mut state = RecoveryState::new(&mut doc.borrow_mut());
        assert_eq!(state.session, None, "slots full: no session slot");
        let slot1 = session_recovery_path_n(&recovery, 1);
        assert!(state.offer_paths().contains(&slot1));

        // A discards slot1 (no promotion): the file vanishes.
        std::fs::remove_file(&slot1).unwrap();

        // B's stale Discard: refresh reserves slot1 for B,
        // then Discard must refuse its own slot, not hang.
        let err = state.discard(&mut doc.borrow_mut(), &slot1).unwrap_err();
        assert!(
            err.contains("this session's autosave slot"),
            "error surfaced: {err}"
        );
        assert_eq!(state.session.as_deref(), Some(slot1.as_path()));
        assert!(!state.offer_paths().contains(&slot1));
        assert_eq!(std::fs::read(&recovery).unwrap(), b"main candidate");
        assert_eq!(
            std::fs::read(session_recovery_path_n(&recovery, 2)).unwrap(),
            b"candidate"
        );

        // The slot is B's autosave target now and works.
        doc.borrow_mut().insert_text("Edit ").unwrap();
        let target = state.autosave_target(&mut doc.borrow_mut()).unwrap();
        assert_eq!(target, slot1);
        doc.borrow_mut().autosave_recovery_to(&target).unwrap();
        assert!(slot1.exists());
        drop(state);
        std::fs::remove_dir_all(&dir).ok();
    }

    fn recovery_path_for_test(doc: &Path) -> PathBuf {
        doc.with_extension("wc-recovery.docx")
    }

    // Dot PR #26 P2/P3: scripted demo edits are fixture-only,
    // and only a recognized on-value enables the harness.
    #[test]
    fn env_flag_only_recognized_on_values_enable() {
        use std::ffi::OsStr;
        for off in [
            None,
            Some(""),
            Some("0"),
            Some("false"),
            Some("NO"),
            Some(" off "),
            // Unrecognized values are off too, not "anything
            // non-off is on" (P3).
            Some("2"),
            Some("enabled"),
            Some("banana"),
            Some("1.0"),
            Some("-1"),
        ] {
            assert!(!env_flag(off.map(OsStr::new)), "{off:?} must be off");
        }
        for on in ["1", "true", "yes", "on", " TRUE ", "Yes", "ON"] {
            assert!(env_flag(Some(OsStr::new(on))), "{on:?} must be on");
        }
    }

    #[test]
    fn demo_fixture_requires_shot_and_no_supplied_document() {
        // Supplied document: never, whatever the flags say.
        assert_eq!(
            demo_fixture(
                true, true, true, true, true, true, true, true, true, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false
            ),
            None
        );
        // No screenshot mode: demo flags alone do nothing.
        assert_eq!(
            demo_fixture(
                false, false, true, true, true, true, true, true, true, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false
            ),
            None
        );
        // Screenshot mode without a demo flag: no scripted edit.
        assert_eq!(
            demo_fixture(
                false, true, false, false, false, false, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            None
        );
        // Fixture + WC_SHOT + demo flag: harness armed.
        assert_eq!(
            demo_fixture(
                false, true, false, true, false, false, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            Some(DemoFixture {
                edit: false,
                batch9: true,
                batch10: false,
                batch11: false,
                batch12: false,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            })
        );
        assert_eq!(
            demo_fixture(
                false, true, true, false, false, false, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            Some(DemoFixture {
                edit: true,
                batch9: false,
                batch10: false,
                batch11: false,
                batch12: false,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            })
        );
        assert_eq!(
            demo_fixture(
                false, true, false, false, true, false, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            Some(DemoFixture {
                edit: false,
                batch9: false,
                batch10: true,
                batch11: false,
                batch12: false,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            })
        );
        assert_eq!(
            demo_fixture(
                false, true, false, false, false, true, false, false, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            Some(DemoFixture {
                edit: false,
                batch9: false,
                batch10: false,
                batch11: true,
                batch12: false,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            })
        );
        assert_eq!(
            demo_fixture(
                false, true, false, false, false, false, false, true, false, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            Some(DemoFixture {
                edit: false,
                batch9: false,
                batch10: false,
                batch11: false,
                batch12: false,
                batch13: true,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            })
        );
    }

    #[test]
    fn find_text_field_editing() {
        let mut f = TextField::new("studio".into());
        f.select_all();
        f.insert("cat");
        assert_eq!(f.text, "cat", "typing replaces the selection");
        assert_eq!(f.cursor, 3);
        f.insert("s");
        assert_eq!(f.text, "cats");
        f.backspace();
        assert_eq!(f.text, "cat");
        f.move_left(false);
        f.delete();
        assert_eq!(f.text, "ca", "delete removes at cursor");
        f.move_cursor(0, true);
        assert_eq!(f.selected_text(), "ca", "shift-home selects");
        f.insert("do\ng");
        assert_eq!(f.text, "dog", "newlines stripped, selection replaced");
        // Unicode cursor movement is char-boundary safe.
        let mut u = TextField::new("café".into());
        u.backspace();
        assert_eq!(u.text, "caf");
        u.move_left(false);
        u.insert("é");
        assert_eq!(u.text, "caéf");
    }

    #[test]
    fn find_count_label_states() {
        let st = |count, current| FindStatus {
            count,
            current,
            total: count,
        };
        assert_eq!(find_count_label("", st(0, None)), "");
        assert_eq!(find_count_label("x", st(0, None)), "No results");
        assert_eq!(find_count_label("x", st(5, Some(2))), "3 of 5");
        assert_eq!(find_count_label("x", st(1, None)), "1 result");
        assert_eq!(find_count_label("x", st(4, None)), "4 results");
        // Dot PR #28 P2: matches outside the body (header/
        // footer/notes) must be explicit before Replace All,
        // including when the body itself has none.
        let wide = |count, current, total| FindStatus {
            count,
            current,
            total,
        };
        assert_eq!(
            find_count_label("x", wide(2, Some(0), 5)),
            "1 of 2 in body · Replace All scope: 5 total (+3 outside body)"
        );
        assert_eq!(
            find_count_label("x", wide(0, None, 2)),
            "No results in body · Replace All scope: 2 total (+2 outside body)"
        );
        assert_eq!(
            find_count_label("x", wide(1, None, 3)),
            "1 result in body · Replace All scope: 3 total (+2 outside body)"
        );
    }

    #[test]
    fn apply_demo_fixture_edits_only_the_fixture_state() {
        let mut doc = DocumentView::sample();
        apply_demo_fixture(
            &mut doc,
            DemoFixture {
                edit: false,
                batch9: true,
                batch10: false,
                batch11: false,
                batch12: false,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            },
        );
        assert_eq!(doc.alignment(), Alignment::Center);
        assert!(doc.has_selection(), "word selection for screenshot");
        assert!(!doc.drag_active(), "harness leaves no armed gesture");
        assert!(
            !doc.selected_text().trim().is_empty(),
            "batch9 script selects a word, got {:?}",
            doc.selected_text()
        );
    }

    #[test]
    fn apply_demo_fixture_batch10_heading_and_lists() {
        let mut doc = DocumentView::sample();
        apply_demo_fixture(
            &mut doc,
            DemoFixture {
                edit: false,
                batch9: false,
                batch10: true,
                batch11: false,
                batch12: false,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            },
        );
        // Caret left in the indented numbered item: toolbar
        // Numbered active, no style button active.
        assert_eq!(doc.list_kind(), Some(ListKind::Numbered));
        assert_eq!(doc.list_level(), Some(1));
        assert_eq!(doc.para_style(), ParaStyle::Other);
        assert!(!doc.drag_active(), "harness leaves no armed gesture");
        // Title paragraph became Heading 1; intro is a bullet.
        doc.nav("caret.docStart", false).unwrap();
        assert_eq!(doc.para_style(), ParaStyle::Heading1);
        doc.nav("caret.paraDown", false).unwrap();
        doc.nav("caret.paraDown", false).unwrap();
        assert_eq!(doc.list_kind(), Some(ListKind::Bullet));
        assert_eq!(doc.list_level(), Some(0));
    }

    #[test]
    fn font_toolbar_labels_mixed_honest() {
        assert_eq!(font_size_label(12.0), "12");
        assert_eq!(font_size_label(10.5), "10.5");
        let uniform = FontState {
            family: Some("Georgia".into()),
            east_asian_family: Some("SimSun".into()),
            east_asian_named: true,
            size: Some(16.0),
            color: Some(FontColor::Rgb(0xC00000)),
        };
        assert_eq!(font_family_label(&uniform), "Latin: Georgia");
        assert_eq!(east_asian_family_label(&uniform), "EA: SimSun");
        assert_eq!(font_size_button_label(&uniform), "16");
        // Mixed (None) never borrows the first run's value,
        // and the East Asian null is mixed-or-unset, not
        // plain "Mixed".
        assert_eq!(font_family_label(&FontState::default()), "Latin: Mixed");
        assert_eq!(
            east_asian_family_label(&FontState::default()),
            "EA: Mixed/unset"
        );
        assert_eq!(font_size_button_label(&FontState::default()), "Mixed");
        // An unresolved East Asian theme slot drawn in the
        // Latin family is a fallback, not a named EA choice.
        let fallback = FontState {
            east_asian_family: Some("Georgia".into()),
            east_asian_named: false,
            ..uniform.clone()
        };
        assert_eq!(east_asian_family_label(&fallback), "EA: Georgia (fallback)");
    }

    #[test]
    fn apply_demo_fixture_batch12_font_selection() {
        let mut doc = DocumentView::sample();
        apply_demo_fixture(
            &mut doc,
            DemoFixture {
                edit: false,
                batch9: false,
                batch10: false,
                batch11: false,
                batch12: true,
                batch13: false,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            },
        );
        assert!(doc.has_selection(), "intro selected for screenshot");
        assert_eq!(
            doc.font_state(),
            FontState {
                family: Some("Georgia".into()),
                east_asian_family: Some("SimSun".into()),
                east_asian_named: true,
                size: Some(16.0),
                color: Some(FontColor::Rgb(0xC00000)),
            }
        );
        let families = doc.font_families();
        assert!(
            families.document.iter().any(|f| f == "Georgia"),
            "Georgia is a Latin document font after the fixture"
        );
        assert!(
            families.document_east_asian.iter().any(|f| f == "SimSun"),
            "SimSun is an East Asian document font after the fixture"
        );
        assert!(
            !families.document.iter().any(|f| f == "SimSun"),
            "SimSun is not presented as a Latin document font"
        );
    }

    /// Batch 12: font dropdowns/palette/stepper through real
    /// GPUI dispatch — toolbar clicks open each menu, menu
    /// clicks apply through the bridge and close, Esc closes
    /// without applying, Ctrl+Shift+. steps the size.
    #[gpui::test]
    fn gpui_dispatch_font_menus(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        // Focus the document and select all, as a user would.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_keystrokes("ctrl-a");

        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let font_state = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| shell.doc.borrow_mut().font_state())
        };
        let menu =
            |cx: &mut gpui::VisualTestContext| view.read_with(cx, |shell, _| shell.font_menu);

        // Latin family dropdown (Dot PR #29 P3): pick a
        // *different* family than the sample's own, assert
        // the change actually lands, then undo it — picking
        // the already-active family would prove nothing.
        let before = font_state(cx);
        let family = before.family.clone().expect("uniform sample family");
        click(cx, "toolbar-FontFamily");
        assert_eq!(menu(cx), Some(FontMenu::Family));
        let other = view.read_with(cx, |shell, _| {
            shell
                .font_families
                .available
                .first()
                .expect("available families listed")
                .clone()
        });
        assert_ne!(other, family, "available list excludes document fonts");
        let other_row: &'static str = Box::leak(format!("font-family-{other}").into_boxed_str());
        click(cx, other_row);
        assert_eq!(menu(cx), None, "applying a family closes the menu");
        assert_eq!(
            font_state(cx).family.as_deref(),
            Some(other.as_str()),
            "Latin family changed to the picked family"
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(
            font_state(cx).family.as_deref(),
            Some(family.as_str()),
            "undo restores the sample family"
        );
        assert_eq!(
            font_state(cx).east_asian_family,
            before.east_asian_family,
            "undo also restores the East Asian slot"
        );

        // East Asian dropdown: picking there sets only the
        // East Asian slot; the Latin family is untouched,
        // and undo restores the previous East Asian state.
        click(cx, "toolbar-EastAsianFontFamily");
        assert_eq!(menu(cx), Some(FontMenu::EastAsianFamily));
        let ea_other = view.read_with(cx, |shell, _| {
            shell
                .font_families
                .available_east_asian
                .first()
                .expect("East Asian available families listed")
                .clone()
        });
        let ea_row: &'static str =
            Box::leak(format!("font-east-asian-family-{ea_other}").into_boxed_str());
        click(cx, ea_row);
        assert_eq!(menu(cx), None, "applying an EA family closes the menu");
        let st = font_state(cx);
        assert_eq!(
            st.east_asian_family.as_deref(),
            Some(ea_other.as_str()),
            "East Asian family changed to the picked family"
        );
        assert!(st.east_asian_named);
        assert_eq!(
            st.family.as_deref(),
            Some(family.as_str()),
            "Latin family untouched by the EA pick"
        );
        cx.simulate_keystrokes("ctrl-z");
        let st = font_state(cx);
        assert_eq!(
            st.east_asian_family, before.east_asian_family,
            "undo restores the previous East Asian state"
        );
        assert_eq!(st.family.as_deref(), Some(family.as_str()));

        // Opposite-slot clicked row (Dot PR #29 P3): an
        // installed family the document uses in one slot
        // only must still be offered — and clickable — in
        // the other slot's menu (per-menu dedupe), in both
        // directions. The bridge list test proves the
        // lists; this proves the painted row dispatches.
        //
        // East Asian only -> clicked in the Latin menu.
        click(cx, "toolbar-EastAsianFontFamily");
        let ea_only = view.read_with(cx, |shell, _| {
            shell
                .font_families
                .available_east_asian
                .first()
                .expect("East Asian available families listed")
                .clone()
        });
        let ea_only_row: &'static str =
            Box::leak(format!("font-east-asian-family-{ea_only}").into_boxed_str());
        click(cx, ea_only_row);
        assert_eq!(
            font_state(cx).east_asian_family.as_deref(),
            Some(ea_only.as_str()),
            "East Asian slot set to the picked family"
        );
        assert_eq!(font_state(cx).family.as_deref(), Some(family.as_str()));
        click(cx, "toolbar-FontFamily");
        assert_eq!(menu(cx), Some(FontMenu::Family));
        let (in_latin_available, in_latin_document) = view.read_with(cx, |shell, _| {
            (
                shell
                    .font_families
                    .available
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&ea_only)),
                shell
                    .font_families
                    .document
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&ea_only)),
            )
        });
        assert!(
            in_latin_available && !in_latin_document,
            "East Asian-only family offered in the Latin menu's All fonts"
        );
        let ea_only_latin_row: &'static str =
            Box::leak(format!("font-family-{ea_only}").into_boxed_str());
        click(cx, ea_only_latin_row);
        assert_eq!(menu(cx), None, "opposite-slot pick closes the menu");
        assert_eq!(
            font_state(cx).family.as_deref(),
            Some(ea_only.as_str()),
            "clicked opposite-slot row sets the Latin family"
        );
        assert_eq!(
            font_state(cx).east_asian_family.as_deref(),
            Some(ea_only.as_str()),
            "East Asian slot keeps the family"
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(font_state(cx).family.as_deref(), Some(family.as_str()));
        assert_eq!(
            font_state(cx).east_asian_family.as_deref(),
            Some(ea_only.as_str()),
            "undoing the Latin pick leaves the East Asian slot"
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(
            font_state(cx).east_asian_family,
            before.east_asian_family,
            "undoing the East Asian pick restores it"
        );

        // Latin only -> clicked in the East Asian menu.
        // The candidate must be a family whose Latin pick
        // does not also set the East Asian slot (Word's
        // rule for installed East Asian faces would put it
        // in both slots, leaving no opposite row to click)
        // and must sit near the top of both menus so its
        // row is painted clickable on any font set: probe
        // the first few available families on a scratch
        // sample document.
        click(cx, "toolbar-FontFamily");
        let latin_only = view.read_with(cx, |shell, _| {
            let families = &shell.font_families;
            let mut probe = DocumentView::sample();
            probe.select_all().unwrap();
            let probe_before = probe.font_state().east_asian_family;
            let mut chosen = None;
            for candidate in families.available.iter().take(8) {
                if !families
                    .available_east_asian
                    .iter()
                    .take(8)
                    .any(|f| f.eq_ignore_ascii_case(candidate))
                {
                    continue;
                }
                if probe.set_font_family(candidate).is_err() {
                    continue;
                }
                let latin_only = probe.font_state().east_asian_family == probe_before;
                let _ = probe.undo();
                if latin_only {
                    chosen = Some(candidate.clone());
                    break;
                }
            }
            chosen.expect("an available Latin-only family near the top of both menus")
        });
        let latin_only_row: &'static str =
            Box::leak(format!("font-family-{latin_only}").into_boxed_str());
        click(cx, latin_only_row);
        assert_eq!(
            font_state(cx).family.as_deref(),
            Some(latin_only.as_str()),
            "Latin slot set to the picked family"
        );
        click(cx, "toolbar-EastAsianFontFamily");
        assert_eq!(menu(cx), Some(FontMenu::EastAsianFamily));
        let (in_ea_available, in_ea_document) = view.read_with(cx, |shell, _| {
            (
                shell
                    .font_families
                    .available_east_asian
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&latin_only)),
                shell
                    .font_families
                    .document_east_asian
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&latin_only)),
            )
        });
        assert!(
            in_ea_available && !in_ea_document,
            "Latin-only family offered in the East Asian menu's All fonts"
        );
        let latin_only_ea_row: &'static str =
            Box::leak(format!("font-east-asian-family-{latin_only}").into_boxed_str());
        click(cx, latin_only_ea_row);
        assert_eq!(menu(cx), None, "opposite-slot pick closes the menu");
        let st = font_state(cx);
        assert_eq!(
            st.east_asian_family.as_deref(),
            Some(latin_only.as_str()),
            "clicked opposite-slot row sets the East Asian family"
        );
        assert!(st.east_asian_named);
        assert_eq!(
            st.family.as_deref(),
            Some(latin_only.as_str()),
            "Latin slot keeps the family"
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(
            font_state(cx).east_asian_family,
            before.east_asian_family,
            "undoing the East Asian pick restores it"
        );
        assert_eq!(
            font_state(cx).family.as_deref(),
            Some(latin_only.as_str()),
            "undoing the East Asian pick leaves the Latin slot"
        );
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(font_state(cx).family.as_deref(), Some(family.as_str()));

        // Size dropdown: pick 18.
        click(cx, "toolbar-FontSize");
        assert_eq!(menu(cx), Some(FontMenu::Size));
        click(cx, "font-size-18");
        assert_eq!(menu(cx), None);
        assert_eq!(font_state(cx).size, Some(18.0));

        // Stepper buttons: A+ steps 18 -> 20, A− back to 18.
        click(cx, "toolbar-FontGrow");
        assert_eq!(font_state(cx).size, Some(20.0), "A+ stepper");
        click(cx, "toolbar-FontShrink");
        assert_eq!(font_state(cx).size, Some(18.0), "A− stepper");

        // Color palette: Dark red, then Auto back.
        click(cx, "toolbar-FontColor");
        assert_eq!(menu(cx), Some(FontMenu::Color));
        click(cx, "font-color-Dark red");
        assert_eq!(menu(cx), None);
        assert_eq!(font_state(cx).color, Some(FontColor::Rgb(0xC00000)));
        click(cx, "toolbar-FontColor");
        click(cx, "font-color-Auto");
        assert_eq!(font_state(cx).color, Some(FontColor::Auto));

        // Esc closes an open menu without applying anything.
        click(cx, "toolbar-FontSize");
        assert_eq!(menu(cx), Some(FontMenu::Size));
        cx.simulate_keystrokes("escape");
        assert_eq!(menu(cx), None, "Esc closes the font menu");
        assert_eq!(font_state(cx).size, Some(18.0), "Esc applied nothing");

        // Keyboard stepper: Ctrl+Shift+. grows 18 -> 20.
        cx.simulate_keystrokes("ctrl-shift-.");
        assert_eq!(font_state(cx).size, Some(20.0), "ctrl-shift-. grows");
        cx.simulate_keystrokes("ctrl-shift-,");
        assert_eq!(font_state(cx).size, Some(18.0), "ctrl-shift-, shrinks");
    }

    #[test]
    fn table_panel_labels_honest() {
        assert_eq!(
            table_state_label(Some(TableState {
                rows: 3,
                cols: 4,
                row: 1,
                col: 2,
                col_span: 1
            })),
            "Table 3 rows \u{00d7} 4 columns \u{2014} cell row 2, column 3"
        );
        // Dot PR #30 P3: a merged cell is labelled by its
        // grid-column range, not a single column.
        assert_eq!(
            table_state_label(Some(TableState {
                rows: 2,
                cols: 3,
                row: 0,
                col: 0,
                col_span: 2
            })),
            "Table 2 rows \u{00d7} 3 columns \u{2014} cell row 1, columns 1\u{2013}2"
        );
        assert_eq!(
            table_state_label(None),
            "Caret is not in a table \u{2014} row/column controls disabled"
        );
        assert_eq!(
            table_picker_label(Some((2, 3))),
            "Insert table: 2 rows \u{00d7} 3 columns"
        );
        assert_eq!(table_picker_label(None), "Insert table: hover, then click");
    }

    #[test]
    fn apply_demo_fixture_batch13_table_column_selected() {
        let mut doc = DocumentView::sample();
        apply_demo_fixture(
            &mut doc,
            DemoFixture {
                edit: false,
                batch9: false,
                batch10: false,
                batch11: false,
                batch12: false,
                batch13: true,
                batch14: false,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            },
        );
        assert_eq!(
            doc.table_state(),
            Some(TableState {
                rows: 3,
                cols: 4,
                row: 2,
                col: 1,
                col_span: 1
            }),
            "fixture leaves the Qty column selected (focus in its last cell)"
        );
        let selected = doc.selected_text();
        for cell in ["Qty", "12", "4"] {
            assert!(selected.contains(cell), "column selected: {selected:?}");
        }
        assert!(
            !selected.contains("Item") && !selected.contains("Total"),
            "only the Qty column: {selected:?}"
        );
        assert_eq!(doc.selection_rects().len(), 3, "one shaded rect per cell");
    }

    /// Batch 13: table panel through real GPUI dispatch —
    /// toolbar Table opens the panel, disabled controls do
    /// nothing outside a table, the picker inserts the
    /// clicked size, typing + Tab/Shift+Tab navigate cells,
    /// panel buttons add/delete rows and columns and select
    /// a column, Esc closes without applying.
    #[gpui::test]
    fn gpui_dispatch_table_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());

        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let table_state = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| shell.doc.borrow().table_state())
        };
        let panel_open =
            |cx: &mut gpui::VisualTestContext| view.read_with(cx, |shell, _| shell.table_menu);

        // Open the panel; caret is in plain text, so the
        // row/column controls are disabled and clicking one
        // changes nothing.
        click(cx, "toolbar-Table");
        assert!(panel_open(cx), "Table button opens the panel");
        assert_eq!(table_state(cx), None, "caret not in a table yet");
        let rev = view.read_with(cx, |shell, _| shell.doc.borrow().revision());
        click(cx, "toolbar-Row Below");
        assert_eq!(table_state(cx), None, "disabled Row Below does nothing");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().revision()),
            rev,
            "disabled control bumps no revision"
        );
        assert!(panel_open(cx), "panel stays open");

        // Picker: click the 2 rows x 3 columns cell.
        click(cx, "table-picker-2x3");
        assert!(!panel_open(cx), "inserting closes the panel");
        assert_eq!(
            table_state(cx),
            Some(TableState {
                rows: 2,
                cols: 3,
                row: 0,
                col: 0,
                col_span: 1
            }),
            "picker inserted 2x3, caret in first cell"
        );

        // Type in the first cell, Tab to the next (content
        // selected), type there, Shift+Tab back.
        cx.simulate_keystrokes("a 1");
        cx.simulate_keystrokes("tab");
        assert_eq!(
            table_state(cx).map(|t| (t.row, t.col)),
            Some((0, 1)),
            "Tab next cell"
        );
        cx.simulate_keystrokes("a 2");
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(
            table_state(cx).map(|t| (t.row, t.col)),
            Some((0, 0)),
            "Shift+Tab previous cell"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            "a1",
            "first cell text intact"
        );

        // Panel controls: add a row below and a column
        // right, select the column, delete the column,
        // delete a row — panel stays open throughout.
        click(cx, "toolbar-Table");
        assert!(panel_open(cx));
        click(cx, "toolbar-Row Below");
        assert_eq!(table_state(cx).map(|t| t.rows), Some(3), "Row Below adds");
        assert!(panel_open(cx), "panel stays open after Row Below");
        click(cx, "toolbar-Column Right");
        assert_eq!(
            table_state(cx).map(|t| t.cols),
            Some(4),
            "Column Right adds"
        );
        click(cx, "toolbar-Select Column");
        let selected = view.read_with(cx, |shell, _| shell.doc.borrow().selected_text());
        assert!(
            !selected.contains("a1") && !selected.contains("a2"),
            "inserted empty column selected: {selected:?}"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().selection_rects().len()),
            3,
            "selected column shades one rect per row"
        );
        click(cx, "toolbar-Delete Column");
        assert_eq!(
            table_state(cx).map(|t| t.cols),
            Some(3),
            "Delete Column removes it"
        );
        click(cx, "toolbar-Delete Row");
        assert_eq!(
            table_state(cx).map(|t| t.rows),
            Some(2),
            "Delete Row removes a row"
        );

        // Undo restores the deleted row; Esc closes the
        // panel without applying anything.
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(
            table_state(cx).map(|t| t.rows),
            Some(3),
            "undo restores the row"
        );
        cx.simulate_keystrokes("escape");
        assert!(!panel_open(cx), "Esc closes the table panel");
        assert_eq!(table_state(cx).map(|t| (t.rows, t.cols)), Some((3, 3)));
    }

    /// Dot PR #30 P2: in a multi-page document, Tab /
    /// Shift+Tab cell navigation and table panel actions
    /// (picker insert, Row Below, Select Column) scroll
    /// the caret into the viewport instead of leaving it
    /// pages away at the old scroll position. Pure
    /// navigation/selection still records nothing: no
    /// revision bump, no dirty change, undo/redo intact.
    #[gpui::test]
    fn gpui_table_actions_scroll_caret_into_viewport_multipage(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().page_count()) > 1,
            "sample is multi-page"
        );

        // Focus the document, put the caret at the very
        // end (a later page), and scroll back to page 1:
        // the caret is now far outside the viewport.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_click(press, gpui::Modifiers::default());
        view.update(cx, |shell, _| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            shell.scroll_y = 0.0;
        });
        cx.run_until_parked();

        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        // (caret page, caret inside viewport, scroll_y)
        let caret_view = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| {
                let (page, r) = shell.doc.borrow().caret_rect().expect("caret");
                let zoom = shell.effective_zoom();
                let (offsets, _, _) = shell.page_offsets(zoom);
                let y = offsets[page] + r.y * zoom;
                (
                    page,
                    y >= shell.scroll_y && y <= shell.scroll_y + shell.viewport.get().1,
                    shell.scroll_y,
                )
            })
        };
        let table_state = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| shell.doc.borrow().table_state())
        };
        // History/dirty snapshot pure actions must preserve.
        let history = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| {
                let doc = shell.doc.borrow();
                (doc.revision(), doc.dirty(), doc.can_undo(), doc.can_redo())
            })
        };
        let scroll_to_top = |cx: &mut gpui::VisualTestContext| {
            view.update(cx, |shell, _| shell.scroll_y = 0.0);
            cx.run_until_parked();
            let (_, in_viewport, _) = caret_view(cx);
            assert!(!in_viewport, "setup: caret starts outside the viewport");
        };

        let (page, in_viewport, _) = caret_view(cx);
        assert!(page > 0, "doc end is on a later page: {page}");
        assert!(!in_viewport, "caret off-screen at scroll 0");

        // Picker insert at the far caret scrolls to it.
        click(cx, "toolbar-Table");
        click(cx, "table-picker-2x3");
        assert_eq!(
            table_state(cx).map(|t| (t.rows, t.cols, t.row, t.col)),
            Some((2, 3, 0, 0)),
            "picker inserted at doc end"
        );
        let (_, in_viewport, scroll) = caret_view(cx);
        assert!(
            in_viewport && scroll > 0.0,
            "insert scrolled caret into view"
        );

        // Tab from page-1 scroll: next cell, viewport
        // follows, and navigation records nothing.
        scroll_to_top(cx);
        let before = history(cx);
        cx.simulate_keystrokes("tab");
        assert_eq!(
            table_state(cx).map(|t| (t.row, t.col)),
            Some((0, 1)),
            "Tab next cell"
        );
        let (_, in_viewport, scroll) = caret_view(cx);
        assert!(in_viewport && scroll > 0.0, "Tab scrolled caret into view");
        assert_eq!(history(cx), before, "Tab: no revision/dirty/undo change");

        // Shift+Tab likewise, back to the first cell.
        scroll_to_top(cx);
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(
            table_state(cx).map(|t| (t.row, t.col)),
            Some((0, 0)),
            "Shift+Tab previous cell"
        );
        let (_, in_viewport, scroll) = caret_view(cx);
        assert!(
            in_viewport && scroll > 0.0,
            "Shift+Tab scrolled caret into view"
        );
        assert_eq!(
            history(cx),
            before,
            "Shift+Tab: no revision/dirty/undo change"
        );

        // Panel structure action from page-1 scroll.
        click(cx, "toolbar-Table");
        scroll_to_top(cx);
        click(cx, "toolbar-Row Below");
        assert_eq!(table_state(cx).map(|t| t.rows), Some(3), "Row Below adds");
        let (_, in_viewport, scroll) = caret_view(cx);
        assert!(
            in_viewport && scroll > 0.0,
            "Row Below scrolled caret into view"
        );

        // Panel selection action: pure, so history/dirty
        // preserved, and the selection focus is visible.
        scroll_to_top(cx);
        let before = history(cx);
        click(cx, "toolbar-Select Column");
        let (_, in_viewport, scroll) = caret_view(cx);
        assert!(
            in_viewport && scroll > 0.0,
            "Select Column scrolled focus into view"
        );
        assert_eq!(
            history(cx),
            before,
            "Select Column: no revision/dirty/undo change"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().selection_rects().len()),
            3,
            "selected column shades one rect per row"
        );
    }

    /// Dot PR #26 P3: binding-level smoke through real GPUI
    /// dispatch — mouse press/drag/release on the canvas,
    /// keyboard typing + alignment shortcut, and toolbar
    /// button clicks — asserting shell/bridge state after
    /// each dispatched event, not direct handler calls.
    #[gpui::test]
    fn gpui_dispatch_mouse_keyboard_toolbar(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();

        // A point inside the first line of text, from the
        // shell's own page geometry after the first draw.
        let (press, drag) = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            let y = origin.y + px(r.y + r.h / 2.0);
            (
                point(origin.x + px(r.x + 30.0), y),
                point(origin.x + px(r.x + 230.0), y),
            )
        });

        // Mouse: press + drag selects; release clears the
        // gesture so later motion cannot extend it.
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_move(drag, Some(MouseButton::Left), gpui::Modifiers::default());
        let (selecting, selected) = view.read_with(cx, |shell, _| {
            (shell.selecting, shell.doc.borrow().selected_text())
        });
        assert!(selecting, "drag gesture armed after press");
        assert!(!selected.is_empty(), "drag selected text: {selected:?}");
        cx.simulate_mouse_up(drag, MouseButton::Left, gpui::Modifiers::default());
        let (selecting, drag_active) = view.read_with(cx, |shell, _| {
            (shell.selecting, shell.doc.borrow().drag_active())
        });
        assert!(!selecting && !drag_active, "mouse-up clears gesture");
        cx.simulate_mouse_move(press, Some(MouseButton::Left), gpui::Modifiers::default());
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().selected_text()),
            selected,
            "motion after mouse-up must not change selection"
        );

        // Double-click (click_count=2 through dispatch) selects
        // a word; typing while the button is still held
        // cancels the gesture (P2) and replaces the word once.
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: press,
            modifiers: gpui::Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        let (selecting, word, para_before, span) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (
                shell.selecting,
                doc.selected_text(),
                doc.paragraph_text(),
                doc.paragraph_selection_bytes(),
            )
        });
        assert!(
            selecting && !word.trim().is_empty(),
            "word selected: {word:?}"
        );
        // Exact replacement expectation (Dot PR #26 P3): the
        // typed char replaces exactly the selected span of
        // exactly this paragraph — nothing else moves. A
        // substring check would pass on a wrong-span or
        // duplicated replacement.
        let (span_start, span_end) = (span.0.min(span.1), span.0.max(span.1));
        assert_eq!(
            &para_before[span_start..span_end],
            word.as_str(),
            "selected span is the word in its paragraph"
        );
        let expected = format!(
            "{}x{}",
            &para_before[..span_start],
            &para_before[span_end..]
        );
        cx.simulate_keystrokes("x");
        let (selecting, has_selection, para, caret) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (
                shell.selecting,
                doc.has_selection(),
                doc.paragraph_text(),
                doc.paragraph_selection_bytes(),
            )
        });
        assert!(!selecting, "editing key cancels held drag");
        assert!(!has_selection, "typed char replaced the word");
        assert_eq!(para, expected, "exact word replacement");
        assert_eq!(
            caret,
            (span_start + 1, span_start + 1),
            "caret lands right after the typed char"
        );
        cx.simulate_mouse_move(drag, Some(MouseButton::Left), gpui::Modifiers::default());
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().has_selection()),
            "no stale selection after edit-during-drag"
        );
        cx.simulate_mouse_up(drag, MouseButton::Left, gpui::Modifiers::default());

        // Keyboard: Ctrl+E centers via the shell key binding.
        cx.simulate_keystrokes("ctrl-e");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().alignment()),
            Alignment::Center,
            "ctrl-e dispatch"
        );

        // Toolbar: real clicks on the Right and B buttons.
        let right = cx
            .debug_bounds("toolbar-Right")
            .expect("Right button painted");
        cx.simulate_click(right.center(), gpui::Modifiers::default());
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().alignment()),
            Alignment::Right,
            "toolbar Right click dispatch"
        );
        let bold = cx.debug_bounds("toolbar-B").expect("B button painted");
        cx.simulate_click(bold.center(), gpui::Modifiers::default());
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow_mut().format_state().bold),
            "toolbar B click dispatch"
        );

        // Batch 10 toolbar: H1, then Bullets + Indent +
        // Numbered conversion, then Normal (clears the list).
        let click_toolbar = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} button painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        };
        click_toolbar(cx, "toolbar-H1");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().para_style()),
            ParaStyle::Heading1,
            "toolbar H1 click dispatch"
        );
        click_toolbar(cx, "toolbar-Bullets");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().list_kind()),
            Some(ListKind::Bullet),
            "toolbar Bullets click dispatch"
        );
        click_toolbar(cx, "toolbar-Indent");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().list_level()),
            Some(1),
            "toolbar Indent click dispatch"
        );
        click_toolbar(cx, "toolbar-Numbered");
        let (kind, level) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (doc.list_kind(), doc.list_level())
        });
        assert_eq!(
            (kind, level),
            (Some(ListKind::Numbered), Some(1)),
            "toolbar Numbered converts at same level"
        );
        click_toolbar(cx, "toolbar-Outdent");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().list_level()),
            Some(0),
            "toolbar Outdent click dispatch"
        );
        click_toolbar(cx, "toolbar-Normal");
        let (style, kind) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (doc.para_style(), doc.list_kind())
        });
        assert_eq!(
            (style, kind),
            (ParaStyle::Normal, None),
            "toolbar Normal clears list"
        );

        // Batch 10 keyboard: Ctrl+Alt+2 heading, Ctrl+Shift+L
        // bullets, Ctrl+M indent, Ctrl+Shift+M outdent,
        // Ctrl+Shift+N back to Normal.
        cx.simulate_keystrokes("ctrl-alt-2");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().para_style()),
            ParaStyle::Heading2,
            "ctrl-alt-2 dispatch"
        );
        cx.simulate_keystrokes("ctrl-shift-l");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().list_kind()),
            Some(ListKind::Bullet),
            "ctrl-shift-l dispatch"
        );
        cx.simulate_keystrokes("ctrl-m");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().list_level()),
            Some(1),
            "ctrl-m dispatch"
        );
        cx.simulate_keystrokes("ctrl-shift-m");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().list_level()),
            Some(0),
            "ctrl-shift-m dispatch"
        );
        cx.simulate_keystrokes("ctrl-shift-n");
        let (style, kind) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (doc.para_style(), doc.list_kind())
        });
        assert_eq!(
            (style, kind),
            (ParaStyle::Normal, None),
            "ctrl-shift-n dispatch"
        );
    }

    /// Dot PR #27 P3: Tab / Shift+Tab / Enter list dispatch
    /// through real GPUI key events — Tab at the item start
    /// demotes, Tab inside the item types a tab character,
    /// Shift+Tab promotes, and Enter on an empty item walks
    /// it out of the list. Setup (the plain intro paragraph
    /// into a bullet list, caret home — not the Title, whose
    /// next style is Normal and would end the list on Enter)
    /// is direct bridge state; every key under test is
    /// dispatched.
    #[gpui::test]
    fn gpui_dispatch_tab_shift_tab_enter_list(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        // The shell takes keyboard focus on mouse-down, so
        // click the canvas first (as a user would) or the
        // dispatched keys go nowhere.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        view.update(cx, |shell, _| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.nav("caret.paraDown", false).unwrap();
            doc.nav("caret.paraDown", false).unwrap();
            doc.toggle_list(ListKind::Bullet).unwrap();
            doc.nav("caret.home", false).unwrap();
        });
        let state = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| {
                let doc = shell.doc.borrow();
                (
                    doc.list_kind(),
                    doc.list_level(),
                    doc.paragraph_text(),
                    doc.paragraph_selection_bytes(),
                )
            })
        };
        let (kind, level, text, caret) = state(cx);
        assert_eq!(
            (kind, level, caret),
            (Some(ListKind::Bullet), Some(0), (0, 0)),
            "setup: bullet item, caret at start"
        );
        assert!(
            !text.is_empty() && !text.contains('\t'),
            "setup text: {text:?}"
        );

        // Tab at the item start demotes; no tab character.
        cx.simulate_keystrokes("tab");
        let (kind, level, after, caret) = state(cx);
        assert_eq!(
            (kind, level, caret),
            (Some(ListKind::Bullet), Some(1), (0, 0)),
            "tab at item start demotes"
        );
        assert_eq!(after, text, "tab at start types nothing");

        // Tab inside the item types a tab character at the
        // caret; the level does not move.
        cx.simulate_keystrokes("right");
        cx.simulate_keystrokes("right");
        assert_eq!(state(cx).3, (2, 2), "caret inside the item");
        cx.simulate_keystrokes("tab");
        let (kind, level, after, caret) = state(cx);
        assert_eq!(
            (kind, level, caret),
            (Some(ListKind::Bullet), Some(1), (3, 3)),
            "tab inside item keeps the level"
        );
        assert_eq!(
            after,
            format!("{}\t{}", &text[..2], &text[2..]),
            "tab inside item inserts exactly one tab character"
        );
        let text = after;

        // Shift+Tab promotes from inside the item; the text
        // (tab character included) is untouched.
        cx.simulate_keystrokes("shift-tab");
        let (kind, level, after, _) = state(cx);
        assert_eq!(
            (kind, level),
            (Some(ListKind::Bullet), Some(0)),
            "shift-tab promotes"
        );
        assert_eq!(after, text, "shift-tab types nothing");

        // Enter at the item end continues the list with an
        // empty item; Enter on that empty item exits it.
        view.update(cx, |shell, _| {
            // Caret to the paragraph end (caret.end is only
            // the line end in this wrapped paragraph).
            let mut doc = shell.doc.borrow_mut();
            let len = doc.paragraph_text().len();
            doc.set_paragraph_selection_bytes(len, len);
        });
        cx.simulate_keystrokes("enter");
        let (kind, level, after, caret) = state(cx);
        assert_eq!(
            (kind, level, caret),
            (Some(ListKind::Bullet), Some(0), (0, 0)),
            "enter continues the list"
        );
        assert_eq!(after, "", "continued item is empty");
        cx.simulate_keystrokes("enter");
        let (kind, level, after, _) = state(cx);
        assert_eq!((kind, level), (None, None), "enter on empty item exits");
        assert_eq!(after, "", "exited paragraph is empty");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().para_style()),
            ParaStyle::Normal,
            "exited paragraph is Normal"
        );

        // Shift+Tab outside a list does nothing at all.
        cx.simulate_keystrokes("shift-tab");
        let (kind, level, after, _) = state(cx);
        assert_eq!((kind, level), (None, None), "shift-tab outside list");
        assert_eq!(after, "", "shift-tab outside list types nothing");
    }

    /// Batch 11: find bar through real GPUI dispatch —
    /// Ctrl+F opens, typing goes to the query field (never
    /// the document), Enter/Shift+Enter and Prev/Next step,
    /// Aa toggles match case, Ctrl+H + Tab + Replace/All
    /// edit through the engine, Ctrl+Z in the bar undoes
    /// Replace All, Esc closes and restores focus/selection.
    #[gpui::test]
    fn gpui_dispatch_find_replace_bar(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();

        // Click into the page so the document holds focus.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_click(press, gpui::Modifiers::default());

        let bar_state = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| {
                shell.find_bar.as_ref().map(|bar| {
                    (
                        bar.query.text.clone(),
                        bar.replacement.text.clone(),
                        bar.replace_mode,
                        bar.match_case,
                        bar.status,
                        bar.message.clone(),
                    )
                })
            })
        };

        // Ctrl+F opens the bar; typing fills the query and
        // highlights/selects matches without editing the doc.
        cx.simulate_keystrokes("ctrl-f");
        assert!(bar_state(cx).is_some(), "ctrl-f opens find bar");
        assert!(
            cx.debug_bounds("find-query").is_some(),
            "query field painted"
        );
        cx.simulate_keystrokes("s t u d i o");
        let (query, _, replace_mode, match_case, status, _) = bar_state(cx).expect("bar open");
        assert_eq!(query, "studio");
        assert!(!replace_mode && !match_case);
        assert!(status.count > 1, "studio matches: {status:?}");
        let current = status.current.expect("a current match");
        let (selected, dirty) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (doc.selected_text(), doc.dirty())
        });
        assert!(
            selected.eq_ignore_ascii_case("studio"),
            "match selected: {selected:?}"
        );
        assert!(!dirty, "typing in the bar never edits the document");

        // Enter steps forward, Shift+Enter back.
        cx.simulate_keystrokes("enter");
        assert_eq!(
            bar_state(cx).unwrap().4.current,
            Some((current + 1) % status.count),
            "enter = next"
        );
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(
            bar_state(cx).unwrap().4.current,
            Some(current),
            "shift-enter = prev"
        );

        // Prev/Next buttons dispatch too.
        let next = cx.debug_bounds("find-Next").expect("Next painted");
        cx.simulate_click(next.center(), gpui::Modifiers::default());
        assert_eq!(
            bar_state(cx).unwrap().4.current,
            Some((current + 1) % status.count),
            "Next button"
        );
        let prev = cx.debug_bounds("find-Prev").expect("Prev painted");
        cx.simulate_click(prev.center(), gpui::Modifiers::default());
        assert_eq!(
            bar_state(cx).unwrap().4.current,
            Some(current),
            "Prev button"
        );

        // Aa toggles match case: only exact "studio" matches.
        let aa = cx.debug_bounds("find-Aa").expect("Aa painted");
        cx.simulate_click(aa.center(), gpui::Modifiers::default());
        let (_, _, _, match_case, status, _) = bar_state(cx).unwrap();
        assert!(match_case, "Aa on");
        assert!(status.count >= 1, "lowercase studio exists: {status:?}");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().selected_text()),
            "studio",
            "match-case selects exact case only"
        );
        let aa = cx.debug_bounds("find-Aa").expect("Aa painted");
        cx.simulate_click(aa.center(), gpui::Modifiers::default());
        assert!(!bar_state(cx).unwrap().3, "Aa off again");

        // Ctrl+H switches to replace mode; Tab moves to the
        // replacement field; typing fills it, not the doc.
        cx.simulate_keystrokes("ctrl-h");
        assert!(bar_state(cx).unwrap().2, "ctrl-h replace mode");
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("a t e l i e r");
        assert_eq!(bar_state(cx).unwrap().1, "atelier");
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().dirty()),
            "replacement typing does not edit"
        );

        // Replace button replaces the current match.
        let replace = cx.debug_bounds("find-Replace").expect("Replace painted");
        cx.simulate_click(replace.center(), gpui::Modifiers::default());
        let (_, _, _, _, _, message) = bar_state(cx).unwrap();
        assert_eq!(message.as_deref(), Some("Replaced 1"));
        assert!(view.read_with(cx, |shell, _| shell.doc.borrow().dirty()));

        // Replace All clears every remaining match.
        let all = cx.debug_bounds("find-All").expect("All painted");
        cx.simulate_click(all.center(), gpui::Modifiers::default());
        let (_, _, _, _, status, message) = bar_state(cx).unwrap();
        assert_eq!(status.count, 0, "no studio left: {status:?}");
        assert!(
            message
                .as_deref()
                .is_some_and(|m| m.starts_with("Replaced ")),
            "replace-all message: {message:?}"
        );

        // Ctrl+Z with the bar open undoes Replace All as one
        // step; the count refreshes.
        cx.simulate_keystrokes("ctrl-z");
        assert!(
            bar_state(cx).unwrap().4.count > 1,
            "undo replace-all restores matches"
        );
        cx.simulate_keystrokes("ctrl-shift-z");
        assert_eq!(bar_state(cx).unwrap().4.count, 0, "redo replace-all");
        cx.simulate_keystrokes("ctrl-z");
        assert!(bar_state(cx).unwrap().4.count > 1, "undo again");

        // Esc closes the bar, clears highlights, and typing
        // goes back to the document.
        cx.simulate_keystrokes("escape");
        assert!(bar_state(cx).is_none(), "esc closes bar");
        assert!(
            view.read_with(cx, |shell, _| shell
                .doc
                .borrow()
                .find_match_rects()
                .is_empty()),
            "highlights cleared on close"
        );

        // Selection prefill + Esc restore: select the title
        // line, Ctrl+F prefills it as the query, Esc returns
        // the exact selection.
        view.update(cx, |shell, _| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.nav("caret.end", true).unwrap();
        });
        let title = view.read_with(cx, |shell, _| shell.doc.borrow().selected_text());
        assert!(!title.is_empty());
        cx.simulate_keystrokes("ctrl-f");
        assert_eq!(bar_state(cx).unwrap().0, title, "selection prefills query");
        cx.simulate_keystrokes("escape");
        assert!(bar_state(cx).is_none());
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().selected_text()),
            title,
            "esc restores the pre-open selection"
        );
    }

    /// Dot PR #28 P3: find jumps pages away; Esc restores
    /// the pre-open selection AND scrolls the viewport back
    /// so the restored caret is actually visible.
    #[gpui::test]
    fn gpui_find_esc_restores_viewport_across_pages(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().page_count()) > 1,
            "sample is multi-page"
        );

        // Focus the document with the caret at the start.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_click(press, gpui::Modifiers::default());
        view.update(cx, |shell, _| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            shell.scroll_y = 0.0;
        });

        // Open find and step to the last match, pages away
        // ("the" matches throughout, including the last page).
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_keystrokes("t h e");
        let count = view.read_with(cx, |shell, _| {
            shell.find_bar.as_ref().expect("bar open").status.count
        });
        assert!(count > 1, "the matches: {count}");
        for _ in 1..count {
            cx.simulate_keystrokes("enter");
        }
        let (scroll_before, caret_page_before) = view.read_with(cx, |shell, _| {
            (
                shell.scroll_y,
                shell.doc.borrow().caret_rect().expect("caret").0,
            )
        });
        assert!(
            caret_page_before > 0,
            "last match is on a later page: {caret_page_before}"
        );
        assert!(scroll_before > 0.0, "viewport followed the match");

        // Esc: bar closes, selection returns to doc start,
        // and the viewport scrolls back to show it.
        cx.simulate_keystrokes("escape");
        let (bar_open, scroll_after, caret_in_viewport, selected, para) =
            view.read_with(cx, |shell, _| {
                let doc = shell.doc.borrow();
                let (page, r) = doc.caret_rect().expect("caret");
                let zoom = shell.effective_zoom();
                let (offsets, _, _) = shell.page_offsets(zoom);
                let y = offsets[page] + r.y * zoom;
                let in_viewport =
                    y >= shell.scroll_y && y <= shell.scroll_y + shell.viewport.get().1;
                (
                    shell.find_bar.is_some(),
                    shell.scroll_y,
                    in_viewport,
                    doc.selected_text(),
                    doc.paragraph_text(),
                )
            });
        assert!(!bar_open, "esc closes bar");
        assert!(
            scroll_after < scroll_before,
            "esc scrolls back: {scroll_before} -> {scroll_after}"
        );
        assert!(caret_in_viewport, "restored caret inside the viewport");
        assert!(
            selected.is_empty(),
            "caret restored, no stale match selection"
        );
        assert!(
            para.contains("Studio Handbook"),
            "selection back at document start: {para:?}"
        );
    }

    /// Batch 14 fixture: lossy Markdown confirmation armed
    /// over the sample, nothing written.
    #[test]
    fn batch14_fixture_arms_lossy_confirmation() {
        assert_eq!(
            demo_fixture(
                false, true, false, false, false, false, false, false, true, false, false, false,
                false, false, false, false, false, false, false, false, false, false, false, false,
                false
            ),
            Some(DemoFixture {
                edit: false,
                batch9: false,
                batch10: false,
                batch11: false,
                batch12: false,
                batch13: false,
                batch14: true,
                batch15: false,
                batch17: false,
                batch18: false,
                batch19: false,
                batch20: false,
                batch21: false,
                batch22: false,
                batch23: false,
                batch24: false,
                batch25: false,
                batch26: false,
                batch27: false,
                batch28: false,
                batch29: false,
                batch30: false,
                batch31: false,
            })
        );
    }

    /// Batch 14 through real GPUI dispatch: Save As routing
    /// arms the lossy row for .md (nothing written), Cancel
    /// writes nothing, re-arm + the painted confirm button
    /// writes the Markdown and switches the working format;
    /// a stale confirmation (edit after arming) writes
    /// nothing and re-arms; PDF export confirms through the
    /// same row and leaves the document dirty on its .md
    /// path; unsupported Save As targets are refused.
    #[gpui::test]
    fn gpui_dispatch_interop_lossy_confirmation(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("wc-shell-interop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("notes.md");
        let pdf = dir.join("notes.pdf");
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("toolbar-Export PDF").is_some(),
            "Export PDF button painted"
        );
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        // Save As .md arms the warning; nothing is written.
        view.update(cx, |shell, cx| {
            shell.request_save_as(md.clone());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!md.exists(), "armed markdown not written yet");
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "warning row armed"
        );
        // Cancel writes nothing and disarms.
        click(cx, "toolbar-Cancel lossy write");
        assert!(!md.exists(), "cancelled markdown not written");
        assert!(view.read_with(cx, |shell, _| shell.pending_lossy.is_none()));

        // Re-arm, then edit: the confirmation is stale, so
        // clicking confirm writes nothing and re-arms.
        view.update(cx, |shell, cx| {
            shell.request_save_as(md.clone());
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("Edited. ").unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Save Markdown anyway");
        assert!(!md.exists(), "stale confirmation writes nothing");
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "stale confirmation re-armed for the new state"
        );

        // Confirming the fresh warning writes and switches.
        click(cx, "toolbar-Save Markdown anyway");
        assert!(md.exists(), "confirmed markdown written");
        let (format, dirty, pending) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (doc.format(), doc.dirty(), shell.pending_lossy.is_some())
        });
        assert_eq!(format, Some(DocFormat::Markdown));
        assert!(!dirty && !pending, "saved clean, row closed");

        // Edit again, export PDF through the same row: the
        // document stays dirty on its Markdown path.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().insert_text("More. ").unwrap();
            shell.request_export_pdf(pdf.clone());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!pdf.exists(), "armed PDF not written yet");
        click(cx, "toolbar-Export PDF anyway");
        assert!(
            std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"),
            "confirmed PDF written"
        );
        let (format, dirty) = view.read_with(cx, |shell, _| {
            let doc = shell.doc.borrow();
            (doc.format(), doc.dirty())
        });
        assert_eq!(format, Some(DocFormat::Markdown), "export keeps .md path");
        assert!(dirty, "export does not save the document");

        // Unsupported Save As target: refused, no row, no file.
        let txt = dir.join("notes.txt");
        view.update(cx, |shell, _| shell.request_save_as(txt.clone()));
        assert!(!txt.exists());
        assert!(view.read_with(cx, |shell, _| shell.pending_lossy.is_none()));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Dot PR #31 P1 through real GPUI dispatch: reopen a
    /// Markdown file, add underline + color (which .md
    /// cannot represent), autosave the recovery copy, then
    /// Ctrl+S. Before explicit consent the .md file is
    /// byte-identical, the document stays dirty, and the
    /// recovery copy is intact — Cancel changes none of
    /// that. Confirming writes lossily and only then clears
    /// recovery; the next edit's Ctrl+S arms the warning
    /// again (consent is per revision, never carried).
    #[gpui::test]
    fn gpui_dispatch_markdown_ctrl_s_lossy_confirm_per_revision(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("wc-shell-md-ctrl-s-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("notes.md");
        std::fs::write(&md, "Hello plain.\n").unwrap();
        let doc = DocumentView::open_path(&md).unwrap();
        assert_eq!(doc.format(), Some(DocFormat::Markdown));
        assert!(!doc.dirty(), "reopened markdown is clean");
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(doc, None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        // Focus the document canvas, as a user would.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();

        // Lossy edit + timer-style autosave of the recovery
        // copy, exactly as the shell's autosave tick does.
        let recovery = view.update(cx, |shell, cx| {
            {
                let mut doc = shell.doc.borrow_mut();
                doc.nav("caret.docStart", false).unwrap();
                doc.select_paragraph().unwrap();
                doc.toggle_underline().unwrap();
                doc.set_font_color(FontColor::Rgb(0xC00000)).unwrap();
                assert!(doc.format_state().underline, "underline edit present");
                assert_eq!(
                    doc.font_state().color,
                    Some(FontColor::Rgb(0xC00000)),
                    "color edit present"
                );
                assert!(doc.dirty(), "lossy edit dirties the .md document");
            }
            let target = shell
                .recovery
                .autosave_target(&mut shell.doc.borrow_mut())
                .expect("session recovery slot");
            shell
                .doc
                .borrow_mut()
                .autosave_recovery_to(&target)
                .unwrap();
            shell.recovery.note_autosave_written(&target);
            cx.notify();
            target
        });
        cx.run_until_parked();
        let md_before = std::fs::read(&md).unwrap();
        let recovery_before = std::fs::read(&recovery).unwrap();
        assert!(!recovery_before.is_empty(), "recovery copy written");

        // Ctrl+S arms the warning and writes nothing:
        // file identical, still dirty, recovery intact.
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "Ctrl+S on .md arms the lossy confirmation"
        );
        assert_eq!(std::fs::read(&md).unwrap(), md_before, "md untouched");
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().dirty()),
            "still dirty before consent"
        );
        assert_eq!(
            std::fs::read(&recovery).unwrap(),
            recovery_before,
            "recovery not cleared before consent"
        );

        // Cancel: still nothing written, dirty, recovery kept.
        click(cx, "toolbar-Cancel lossy write");
        assert!(view.read_with(cx, |shell, _| shell.pending_lossy.is_none()));
        assert_eq!(
            std::fs::read(&md).unwrap(),
            md_before,
            "cancel writes nothing"
        );
        assert!(view.read_with(cx, |shell, _| shell.doc.borrow().dirty()));
        assert_eq!(std::fs::read(&recovery).unwrap(), recovery_before);

        // Ctrl+S again + explicit confirm: now the lossy
        // write happens and recovery is cleared after it.
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        click(cx, "toolbar-Save Markdown anyway");
        let saved = std::fs::read_to_string(&md).unwrap();
        assert!(saved.contains("Hello plain."), "text saved: {saved}");
        assert!(
            !saved.contains("C00000") && !saved.contains("<u>"),
            "underline/color dropped only after consent: {saved}"
        );
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().dirty()),
            "clean after confirmed save"
        );
        assert!(!recovery.exists(), "recovery cleared after consent + write");

        // Per revision: a new edit needs fresh consent —
        // the previous confirmation does not cover it.
        let recovery = view.update(cx, |shell, cx| {
            {
                let mut doc = shell.doc.borrow_mut();
                doc.nav("caret.docStart", false).unwrap();
                doc.insert_text("Again. ").unwrap();
                assert!(doc.dirty());
            }
            let target = shell
                .recovery
                .autosave_target(&mut shell.doc.borrow_mut())
                .expect("session recovery slot");
            shell
                .doc
                .borrow_mut()
                .autosave_recovery_to(&target)
                .unwrap();
            shell.recovery.note_autosave_written(&target);
            cx.notify();
            target
        });
        cx.run_until_parked();
        let md_before = std::fs::read(&md).unwrap();
        let recovery_before = std::fs::read(&recovery).unwrap();
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "next revision's Ctrl+S arms the warning again"
        );
        assert_eq!(std::fs::read(&md).unwrap(), md_before, "md untouched again");
        assert!(view.read_with(cx, |shell, _| shell.doc.borrow().dirty()));
        assert_eq!(
            std::fs::read(&recovery).unwrap(),
            recovery_before,
            "recovery intact before the second consent"
        );
        click(cx, "toolbar-Save Markdown anyway");
        assert!(
            std::fs::read_to_string(&md).unwrap().contains("Again."),
            "second confirmed save writes the new edit"
        );
        assert!(!view.read_with(cx, |shell, _| shell.doc.borrow().dirty()));
        assert!(!recovery.exists(), "recovery cleared after second consent");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Dot PR #32 P3 through real GPUI dispatch: the
    /// Markdown lossy warning must arm from every Save
    /// entry point, not only Ctrl+S with the document
    /// focused. The toolbar Save button click and Ctrl+S
    /// while a toolbar control holds focus (batch 15
    /// allowlist) both arm the confirmation row and write
    /// nothing — file byte-identical, document dirty,
    /// recovery intact — until the explicit confirm click.
    #[gpui::test]
    fn gpui_dispatch_markdown_toolbar_save_lossy_warning(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("wc-shell-md-toolbar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("notes.md");
        std::fs::write(&md, "Hello plain.\n").unwrap();
        let doc = DocumentView::open_path(&md).unwrap();
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(doc, None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        // Focus the document canvas, as a user would.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();

        // Lossy edit (underline, which .md cannot hold) plus
        // a timer-style autosave of the recovery copy.
        let recovery = view.update(cx, |shell, cx| {
            {
                let mut doc = shell.doc.borrow_mut();
                doc.nav("caret.docStart", false).unwrap();
                doc.select_paragraph().unwrap();
                doc.toggle_underline().unwrap();
                assert!(doc.dirty(), "lossy edit dirties the .md document");
            }
            let target = shell
                .recovery
                .autosave_target(&mut shell.doc.borrow_mut())
                .expect("session recovery slot");
            shell
                .doc
                .borrow_mut()
                .autosave_recovery_to(&target)
                .unwrap();
            shell.recovery.note_autosave_written(&target);
            cx.notify();
            target
        });
        cx.run_until_parked();
        let md_before = std::fs::read(&md).unwrap();
        let recovery_before = std::fs::read(&recovery).unwrap();
        let assert_unwritten = |cx: &mut gpui::VisualTestContext, what: &str| {
            assert!(
                view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
                "{what}: lossy warning armed"
            );
            assert_eq!(
                std::fs::read(&md).unwrap(),
                md_before,
                "{what}: md untouched"
            );
            assert!(
                view.read_with(cx, |shell, _| shell.doc.borrow().dirty()),
                "{what}: still dirty before consent"
            );
            assert_eq!(
                std::fs::read(&recovery).unwrap(),
                recovery_before,
                "{what}: recovery not cleared before consent"
            );
        };

        // Entry point 1: the toolbar Save button itself.
        click(cx, "toolbar-Save");
        assert_unwritten(cx, "toolbar Save click");
        click(cx, "toolbar-Cancel lossy write");
        assert!(view.read_with(cx, |shell, _| shell.pending_lossy.is_none()));
        assert_eq!(
            std::fs::read(&md).unwrap(),
            md_before,
            "cancel writes nothing"
        );

        // Entry point 2: Ctrl+S while a toolbar control
        // holds keyboard focus (F6). The batch 15 allowlist
        // lets Save fall through; it must land in the same
        // lossy confirmation, never a silent write and
        // never swallowed.
        cx.simulate_keystrokes("f6");
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert_unwritten(cx, "toolbar-focused Ctrl+S");

        // Explicit confirm writes lossily and only then
        // clears the recovery copy.
        click(cx, "toolbar-Save Markdown anyway");
        let saved = std::fs::read_to_string(&md).unwrap();
        assert!(saved.contains("Hello plain."), "text saved: {saved}");
        assert!(
            !saved.contains("<u>"),
            "underline dropped after consent: {saved}"
        );
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().dirty()),
            "clean after confirmed save"
        );
        assert!(!recovery.exists(), "recovery cleared after consent + write");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Batch 15: every chrome text/background pair meets
    /// WCAG AA (>= 4.5:1). The two pairs the audit found
    /// failing (disabled, placeholder) are pinned at their
    /// fixed values by this test.
    #[test]
    fn palette_contrast_meets_wcag_aa() {
        use palette::*;
        let pairs = [
            ("toolbar text", TEXT, CONTROL_BG),
            ("toolbar hover", TEXT, CONTROL_HOVER_BG),
            ("active toggle", TEXT, CONTROL_ACTIVE_BG),
            ("disabled", TEXT_DISABLED, CONTROL_BG),
            ("panel heading", TEXT_HEADING, PANEL_BG),
            ("panel text", TEXT, PANEL_BG),
            ("banner", BANNER_TEXT, BANNER_BG),
            ("alert row", ALERT_TEXT, ALERT_BG),
            ("status bar", TEXT_DIM, TOOLBAR_BG),
            ("alpha badge", ALPHA_BADGE, TOOLBAR_BG),
            ("find field", FIELD_TEXT, FIELD_BG),
            ("find placeholder", PLACEHOLDER, FIELD_BG),
            ("tooltip", TEXT, APP_BG),
            ("focus ring on toolbar", FOCUS_RING, TOOLBAR_BG),
            ("focus ring on panel", FOCUS_RING, PANEL_BG),
        ];
        for (name, fg, bg) in pairs {
            let ratio = contrast_ratio(fg, bg);
            assert!(ratio >= 4.5, "{name}: {ratio:.2}:1 < 4.5:1");
        }
        // The pre-batch-15 failing values really did fail.
        assert!(contrast_ratio(0x777777, CONTROL_BG) < 4.5);
        assert!(contrast_ratio(0x999999, FIELD_BG) < 4.5);
    }

    /// Batch 15: glyph-only controls have real accessible
    /// names, tooltips carry shortcuts, and unknown labels
    /// fall back to themselves (never empty).
    #[test]
    fn control_spec_names_glyph_controls() {
        assert_eq!(control_spec("B").0, "Bold");
        assert_eq!(control_spec("I").0, "Italic");
        assert_eq!(control_spec("U").0, "Underline");
        assert_eq!(control_spec("A−").0, "Decrease font size");
        assert_eq!(control_spec("−").0, "Zoom out");
        assert_eq!(control_spec("+").0, "Zoom in");
        assert_eq!(control_spec("Aa").0, "Match case");
        assert_eq!(control_spec("H1").0, "Heading 1");
        let (_, tip, shortcut) = control_spec("Save");
        assert!(tip.contains("Ctrl+S"), "{tip}");
        assert_eq!(shortcut, Some("Ctrl+S"));
        let (name, tip, shortcut) = control_spec("Save Markdown anyway");
        assert_eq!(name, "Save Markdown anyway");
        assert_eq!(tip, "Save Markdown anyway");
        assert_eq!(shortcut, None);
    }

    #[test]
    fn batch15_fixture_arms_toolbar_focus() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, true, false, false,
            false, false, false, false, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch15 fixture");
        assert!(fixture.batch15);
    }

    #[test]
    fn proofing_language_label_states() {
        let state = |language: Option<&str>, no_proof: bool| ProofingState {
            enabled: true,
            language: language.map(str::to_string),
            no_proof,
        };
        assert_eq!(
            proofing_language_label(&state(Some("en-GB"), false)),
            "Lang: en-GB"
        );
        assert_eq!(
            proofing_language_label(&state(None, false)),
            "Lang: Mixed/unset"
        );
        // Do-not-check wins over the tag: nothing is
        // proofed, whatever language the runs carry.
        assert_eq!(
            proofing_language_label(&state(Some("en-GB"), true)),
            "Lang: no proof"
        );
        assert_eq!(control_spec("Spellcheck").0, "Check spelling as you type");
        assert_eq!(control_spec("Language").0, "Proofing language");
    }

    #[test]
    fn batch17_fixture_arms_proofing_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, true, false,
            false, false, false, false, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch17 fixture");
        assert!(fixture.batch17);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        assert!(
            doc.paragraph_text().starts_with("Teh quik brown fox"),
            "misspelled sentence scripted: {:?}",
            doc.paragraph_text()
        );
        let proofing = doc.proofing_state();
        assert!(proofing.enabled, "spellcheck on in fixture");
        assert_eq!(proofing.language.as_deref(), Some("en-US"));
        assert!(!proofing.no_proof);
    }

    /// Batch 17 through real GPUI dispatch: the Spellcheck
    /// toolbar toggle flips squiggles without dirtying,
    /// the Language button opens the panel, picking en-GB
    /// applies it and closes the panel, Do not check sets
    /// no-proof, and Esc closes a reopened panel.
    #[gpui::test]
    fn gpui_dispatch_spellcheck_and_language_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();

        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let enabled = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| shell.doc.borrow().spellcheck_enabled())
        };
        let panel_open =
            |cx: &mut gpui::VisualTestContext| view.read_with(cx, |shell, _| shell.proofing_menu);

        assert!(enabled(cx), "spellcheck on by default");
        let dirty_before = view.read_with(cx, |shell, _| shell.doc.borrow().dirty());
        click(cx, "toolbar-Spellcheck");
        assert!(!enabled(cx), "toggle turns squiggles off");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().dirty()),
            dirty_before,
            "toggle does not dirty"
        );
        click(cx, "toolbar-Spellcheck");
        assert!(enabled(cx), "toggle turns squiggles back on");

        click(cx, "toolbar-Language");
        assert!(panel_open(cx), "Language button opens the panel");
        click(cx, "proofing-language-en-GB");
        assert!(!panel_open(cx), "picking a language closes the panel");
        assert_eq!(
            view.read_with(cx, |shell, _| shell
                .doc
                .borrow_mut()
                .proofing_state()
                .language),
            Some("en-GB".to_string()),
            "en-GB applied to the selection/word at caret"
        );

        click(cx, "toolbar-Language");
        assert!(panel_open(cx));
        click(cx, "proofing-no-proof");
        assert!(!panel_open(cx), "do-not-check closes the panel");
        assert!(
            view.read_with(cx, |shell, _| shell
                .doc
                .borrow_mut()
                .proofing_state()
                .no_proof),
            "no-proof applied"
        );

        click(cx, "toolbar-Language");
        assert!(panel_open(cx));
        cx.simulate_keystrokes("escape");
        assert!(!panel_open(cx), "Esc closes the proofing panel");
    }

    /// Batch 15 keyboard focus through real GPUI dispatch:
    /// F6 enters the toolbar, Tab moves to Bold, Enter
    /// activates it, typing while a control holds focus
    /// never reaches the document, Esc returns focus to the
    /// page, and Ctrl+= / Ctrl+- / Ctrl+0 drive zoom.
    #[gpui::test]
    fn gpui_dispatch_keyboard_focus_and_zoom(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        // Focus the document canvas, as a user would.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        let text_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        let bold_before = view.read_with(cx, |shell, _| shell.doc.borrow_mut().format_state().bold);

        // F6 -> first toolbar control (Open); Tab x4 -> Bold.
        // GPUI registers the focused element's Enter/Space
        // activation handler at paint time and fires it on
        // key-UP; simulate_keystrokes sends only key-down, so
        // flush a draw after focus moves and dispatch the
        // key-up explicitly, as a real platform would.
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        };
        cx.simulate_keystrokes("f6");
        draw(cx);
        for _ in 0..4 {
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        // Typing while Bold holds focus must not edit.
        cx.simulate_keystrokes("xyz");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            text_before,
            "toolbar focus swallows typing"
        );
        // Enter activates the focused Bold toggle (key-down
        // records, key-up fires the synthesized click).
        cx.simulate_keystrokes("enter");
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                }),
                cx,
            );
        });
        cx.run_until_parked();
        assert_ne!(
            view.read_with(cx, |shell, _| shell.doc.borrow_mut().format_state().bold),
            bold_before,
            "Enter on focused Bold toggles bold"
        );
        // Shift+Tab moves back; Esc returns to the document,
        // and typing edits again.
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_keystrokes("q");
        cx.run_until_parked();
        assert_ne!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            text_before,
            "Esc returns focus to the document"
        );

        // Zoom keys: Ctrl+= steps up, Ctrl+- steps down,
        // Ctrl+0 fits width.
        let zoom0 = view.read_with(cx, |shell, _| shell.zoom);
        cx.simulate_keystrokes("ctrl-=");
        cx.run_until_parked();
        let zoom1 = view.read_with(cx, |shell, _| shell.zoom);
        assert!(zoom1 > zoom0, "Ctrl+= zooms in: {zoom0} -> {zoom1}");
        cx.simulate_keystrokes("ctrl--");
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |shell, _| shell.zoom), zoom0);
        cx.simulate_keystrokes("ctrl-0");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.fit),
            "Ctrl+0 fits width"
        );
    }

    /// Dot PR #32 P2: while a toolbar control holds focus,
    /// editing chords must not leak into the document. With
    /// a live selection, a dirty undoable edit, and a
    /// clipboard sentinel arranged so any leak is visible,
    /// Ctrl+X/V/C/Z/B each leave selection, clipboard, text,
    /// revision, dirty, and undo/redo exactly as they were;
    /// the allowlisted global chords (zoom, Find) still act.
    #[gpui::test]
    fn gpui_dispatch_toolbar_focus_blocks_editing_chords(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        // Focus the document canvas, as a user would.
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        // Arrange: dirty undoable edit + selection over it.
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("Edited. ").unwrap();
            doc.set_paragraph_selection_bytes(0, 6);
            drop(doc);
            cx.notify();
        });
        cx.write_to_clipboard(ClipboardItem::new_string("PASTE-SENTINEL".into()));
        cx.run_until_parked();

        let snapshot = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| {
                let doc = shell.doc.borrow();
                (
                    doc.paragraph_text(),
                    doc.selected_text(),
                    doc.paragraph_selection_bytes(),
                    doc.revision(),
                    doc.dirty(),
                    doc.can_undo(),
                    doc.can_redo(),
                )
            })
        };
        let before = snapshot(cx);
        assert_eq!(before.1, "Edited", "selection arranged");
        assert!(before.4 && before.5, "dirty + undoable arranged");

        // F6 into the toolbar, flush a draw so focus lands.
        cx.simulate_keystrokes("f6");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();

        for chord in ["ctrl-x", "ctrl-v", "ctrl-c", "ctrl-z", "ctrl-b"] {
            cx.simulate_keystrokes(chord);
            cx.run_until_parked();
            assert_eq!(
                snapshot(cx),
                before,
                "{chord} from toolbar focus must not edit the document"
            );
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text().map(|t| t.to_string()))
                    .as_deref(),
                Some("PASTE-SENTINEL"),
                "{chord} from toolbar focus must not touch the clipboard"
            );
        }

        // Allowlist still acts from the toolbar: zoom, Find.
        let zoom0 = view.read_with(cx, |shell, _| shell.zoom);
        cx.simulate_keystrokes("ctrl-=");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.zoom) > zoom0,
            "Ctrl+= zoom still works from toolbar focus"
        );
        assert_eq!(snapshot(cx), before, "zoom is not an edit");
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.find_bar.is_some()),
            "Ctrl+F still opens Find from toolbar focus"
        );
        assert_eq!(snapshot(cx), before, "opening Find is not an edit");
    }

    /// Dot PR #31 P3: a confirmed Markdown write that FAILS
    /// (target directory does not exist) must not record
    /// consent, must not clear recovery, must not switch the
    /// working path/format, and must leave the document
    /// dirty — a later successful write still needs its own
    /// explicit confirmation.
    #[gpui::test]
    fn gpui_dispatch_failed_markdown_write_keeps_consent_unrecorded(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("wc-shell-md-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("notes.md");
        std::fs::write(&md, "Hello plain.\n").unwrap();
        let doc = DocumentView::open_path(&md).unwrap();
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(doc, None, cx));
        cx.run_until_parked();
        // Dirty edit + autosaved recovery copy.
        let recovery = view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            shell.doc.borrow_mut().insert_text("Edited. ").unwrap();
            let target = shell
                .recovery
                .autosave_target(&mut shell.doc.borrow_mut())
                .expect("session recovery slot");
            shell
                .doc
                .borrow_mut()
                .autosave_recovery_to(&target)
                .unwrap();
            shell.recovery.note_autosave_written(&target);
            cx.notify();
            target
        });
        cx.run_until_parked();
        let md_before = std::fs::read(&md).unwrap();
        let recovery_before = std::fs::read(&recovery).unwrap();

        // Save As into a nonexistent directory: arm + confirm
        // -> the write fails.
        let bad = dir.join("no-such-dir").join("notes.md");
        view.update(cx, |shell, cx| {
            shell.request_save_as(bad.clone());
            assert!(shell.pending_lossy.is_some(), "warning armed");
            shell.confirm_pending_lossy();
            cx.notify();
        });
        cx.run_until_parked();
        let (status, confirmed, pending, dirty, path) = view.read_with(cx, |shell, _| {
            (
                shell.status.clone(),
                shell.markdown_confirmed.clone(),
                shell.pending_lossy.is_some(),
                shell.doc.borrow().dirty(),
                shell.doc.borrow().path().map(|p| p.to_path_buf()),
            )
        });
        assert!(status.starts_with("Save failed"), "status: {status}");
        assert!(confirmed.is_none(), "failed write records no consent");
        assert!(!pending, "confirmation consumed by the attempt");
        assert!(dirty, "still dirty after failed write");
        assert_eq!(
            path.as_deref(),
            Some(md.as_path()),
            "working path unchanged"
        );
        assert!(!bad.exists(), "nothing written to the bad target");
        assert_eq!(std::fs::read(&md).unwrap(), md_before, "original untouched");
        assert_eq!(
            std::fs::read(&recovery).unwrap(),
            recovery_before,
            "recovery intact after failed write"
        );

        // Ctrl+S still needs fresh consent (none was recorded
        // by the failed attempt), and confirming it succeeds.
        view.update(cx, |shell, cx| {
            shell.save(cx);
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "Ctrl+S re-arms: failed write granted no consent"
        );
        view.update(cx, |shell, cx| {
            shell.confirm_pending_lossy();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            std::fs::read_to_string(&md).unwrap().contains("Edited."),
            "confirmed retry writes"
        );
        assert!(!view.read_with(cx, |shell, _| shell.doc.borrow().dirty()));
        assert!(!recovery.exists(), "recovery cleared only after success");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn batch18_fixture_arms_suggestions_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, true,
            false, false, false, false, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch18 fixture");
        assert!(fixture.batch18);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        assert!(
            doc.paragraph_text().starts_with("Teh quik brown fox"),
            "misspelled sentence scripted: {:?}",
            doc.paragraph_text()
        );
        let issue = doc.proofing_issue().unwrap().expect("caret on quik");
        assert_eq!(issue.text, "quik");
        assert!(!issue.suggestions.is_empty());
        let scan = doc.unsupported_elements();
        assert!(
            scan.counts
                .iter()
                .any(|(label, n)| label == "images" && *n >= 1),
            "fixture picture inserted: {scan:?}"
        );
        assert_eq!(control_spec("Suggestions").2, Some("Shift+F10"));
        assert_eq!(control_spec("Image").0, "Insert picture");
        assert_eq!(
            suggestions_heading(None),
            "No spelling or grammar issue at the caret — click a squiggled word, or press F7"
        );
    }

    /// Batch 18 through real GPUI dispatch: Suggestions
    /// panel applies a suggestion, F7 finds the next
    /// issue, Ignore All is paint-only, and Add to
    /// Dictionary persists to the wired dictionary file.
    /// Unique nonsense words: ignore/dictionary state is
    /// process-global in the engine.
    #[gpui::test]
    fn gpui_dispatch_suggestions_apply_ignore_add(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("wc-shell-sugg-{}", std::process::id()));
        let dict = dir.join("custom-dictionary.txt");
        let (view, cx) = cx.add_window_view(|_, cx| {
            Shell::new_with_dictionary(DocumentView::sample(), None, Some(dict.clone()), cx)
        });
        cx.run_until_parked();
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let panel_open = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| shell.suggestions_menu)
        };

        // Arrange a misspelling with the caret inside it.
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("The quik brown fox. ").unwrap();
            doc.set_paragraph_selection_bytes(5, 5);
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Suggestions");
        assert!(panel_open(cx), "Suggestions button opens the panel");
        assert!(cx.debug_bounds("suggestions-heading").is_some());
        click(cx, "suggestion-0");
        assert!(!panel_open(cx), "applying a suggestion closes the panel");
        let para = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        assert!(!para.contains(" quik "), "quik replaced: {para:?}");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Replaced"),
            "status reports the replacement"
        );

        // F7 finds the next issue and opens the panel;
        // Ignore All closes it without touching content.
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        let ignore_word = "zxqshellignorezz";
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text(&format!("{ignore_word} ")).unwrap();
            doc.nav("caret.docStart", false).unwrap();
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("f7");
        cx.run_until_parked();
        assert!(
            panel_open(cx),
            "F7 opens suggestions over the next issue; status={:?} selected={:?}",
            view.read_with(cx, |shell, _| shell.status.clone()),
            view.read_with(cx, |shell, _| shell.doc.borrow().selected_text())
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().selected_text()),
            ignore_word,
            "F7 selects the issue"
        );
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "suggestions-ignore");
        assert!(!panel_open(cx), "Ignore All closes the panel");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "Ignore All is paint-only"
        );

        // Add to Dictionary persists to the wired file.
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        let dict_word = "zxqshelldictzz";
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text(&format!("{dict_word} ")).unwrap();
            doc.nav("caret.docStart", false).unwrap();
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("f7");
        cx.run_until_parked();
        assert!(panel_open(cx));
        click(cx, "suggestions-add");
        assert!(!panel_open(cx), "Add to Dictionary closes the panel");
        let saved = std::fs::read_to_string(&dict).unwrap();
        assert!(saved.contains(dict_word), "word persisted: {saved:?}");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Added"),
            "status reports the add"
        );
        // Clean the process-global dictionary back up.
        view.update(cx, |shell, _| {
            let _ = shell.doc.borrow_mut().remove_from_dictionary(dict_word);
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Batch 18 image insert through the shell landing
    /// spot the file dialog uses: a real picture inserts
    /// (dirty, detector-visible), a non-image refuses
    /// with nothing changed. The toolbar button exists;
    /// the native dialog itself is not driven headless.
    #[gpui::test]
    fn gpui_dispatch_image_insert_and_refusal(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("toolbar-Image").is_some(),
            "Image button painted"
        );
        let image = fixture_image_path().expect("fixture bmp");
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.insert_image_path(&image, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        let (status, dirty) = view.read_with(cx, |shell, _| {
            (shell.status.clone(), shell.doc.borrow().dirty())
        });
        let images = view.read_with(cx, |shell, _| {
            shell
                .doc
                .borrow_mut()
                .unsupported_elements()
                .counts
                .iter()
                .find(|(label, _)| label == "images")
                .map(|(_, n)| *n)
                .unwrap_or(0)
        });
        assert!(status.starts_with("Inserted picture"), "status: {status}");
        assert!(dirty, "insert dirties");
        assert!(images >= 1, "detector sees the picture");

        let dir = std::env::temp_dir().join(format!("wc-shell-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake.png");
        std::fs::write(&fake, b"not a picture").unwrap();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        view.update(cx, |shell, cx| {
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.insert_image_path(&fake, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "refused picture changes nothing"
        );
        assert!(
            !view
                .read_with(cx, |shell, _| shell.status.clone())
                .starts_with("Inserted"),
            "refusal is the status"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Dot PR #35 P3: the picker callback is pinned to
    /// the document / content revision / selection at
    /// open time. Moving the caret, editing, or opening
    /// another document while the picker is up makes
    /// the callback refuse with nothing inserted; a
    /// fresh pin at the current state inserts.
    #[gpui::test]
    fn gpui_dispatch_image_picker_stale_pin_refuses(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let image = fixture_image_path().expect("fixture bmp");
        let images = |cx: &mut gpui::TestAppContext| {
            view.read_with(cx, |shell, _| {
                shell
                    .doc
                    .borrow_mut()
                    .unsupported_elements()
                    .counts
                    .iter()
                    .find(|(label, _)| label == "images")
                    .map(|(_, n)| *n)
                    .unwrap_or(0)
            })
        };

        // Another document opened after the pin — same
        // sample content, revision, and caret, different
        // document identity: refuse.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.replace_doc(DocumentView::sample());
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            shell.insert_image_path(&image, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        let (status, dirty) = view.read_with(cx, |shell, _| {
            (shell.status.clone(), shell.doc.borrow().dirty())
        });
        assert!(
            status.starts_with("Picture not inserted"),
            "stale document refused: {status}"
        );
        assert!(!dirty, "new document untouched by stale callback");
        assert_eq!(images(cx), 0, "nothing inserted into the new document");

        // Selection moved after the pin: refuse, no edit.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            shell.insert_image_path(&image, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        let (status, dirty) = view.read_with(cx, |shell, _| {
            (shell.status.clone(), shell.doc.borrow().dirty())
        });
        assert!(
            status.starts_with("Picture not inserted"),
            "stale selection refused: {status}"
        );
        assert!(!dirty, "stale callback dirties nothing");
        assert_eq!(images(cx), 0, "stale callback inserts nothing");

        // Content edited after the pin (revision moved,
        // even with the caret back where it was): refuse.
        let content = view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.doc.borrow_mut().insert_text("Edited ").unwrap();
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let content = shell.doc.borrow().content_revision();
            shell.insert_image_path(&image, &pin);
            cx.notify();
            content
        });
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale revision callback changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .starts_with("Picture not inserted"),
            "stale revision refused"
        );
        assert_eq!(images(cx), 0, "still nothing inserted");

        // Positive control: a fresh pin inserts.
        view.update(cx, |shell, cx| {
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.insert_image_path(&image, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .starts_with("Inserted picture"),
            "fresh pin inserts"
        );
        assert!(images(cx) >= 1, "detector sees the picture");
    }

    /// Dot PR #34 P3, recorded-consent half, through real
    /// GPUI dispatch: consent recorded for a Markdown
    /// revision survives a paint-only spellcheck toggle,
    /// so Ctrl+S on that same revision saves directly
    /// with no fresh warning — while the next edit's
    /// Ctrl+S still arms it (consent is per revision).
    #[gpui::test]
    fn gpui_dispatch_recorded_consent_survives_spellcheck_toggle_ctrl_s(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = std::env::temp_dir().join(format!("wc-shell-md-consent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("notes.md");
        std::fs::write(&md, "Hello plain.\n").unwrap();
        let doc = DocumentView::open_path(&md).unwrap();
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(doc, None, cx));
        cx.run_until_parked();
        let press = view.read_with(cx, |shell, _| {
            let origin = shell.page_origin(0).expect("canvas painted");
            let (_, r) = shell.doc.borrow().caret_rect().expect("caret");
            point(origin.x + px(r.x + 30.0), origin.y + px(r.y + r.h / 2.0))
        });
        cx.simulate_mouse_down(press, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(press, MouseButton::Left, gpui::Modifiers::default());
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        // Edit, Ctrl+S arms, confirm records consent for
        // exactly this revision.
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("Edited. ").unwrap();
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "first Ctrl+S arms the lossy warning"
        );
        click(cx, "toolbar-Save Markdown anyway");
        assert!(
            view.read_with(cx, |shell, _| shell.markdown_confirmed.is_some()),
            "consent recorded after the confirmed write"
        );
        assert!(!view.read_with(cx, |shell, _| shell.doc.borrow().dirty()));
        let saved = std::fs::read(&md).unwrap();

        // Toggle spellcheck off and on (paint-only), then
        // Ctrl+S: recorded consent still covers this
        // revision, so it saves directly, no warning row.
        click(cx, "toolbar-Spellcheck");
        assert!(!view.read_with(cx, |shell, _| shell.doc.borrow().spellcheck_enabled()));
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_none()),
            "toggle must not void recorded consent"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .starts_with("Saved"),
            "Ctrl+S saved directly"
        );
        assert_eq!(
            std::fs::read(&md).unwrap(),
            saved,
            "same revision, same bytes"
        );
        click(cx, "toolbar-Spellcheck");
        assert!(view.read_with(cx, |shell, _| shell.doc.borrow().spellcheck_enabled()));
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_none()),
            "toggling back on keeps consent too"
        );

        // A real edit is a new revision: consent does not
        // carry, Ctrl+S arms the warning again.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().insert_text("Again. ").unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.pending_lossy.is_some()),
            "next revision needs fresh consent"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn batch19_fixture_arms_picture_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            true, false, false, false, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch19 fixture");
        assert!(fixture.batch19);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.picture_state().expect("fixture picture targeted");
        assert!(
            (state.width_pt - 135.0).abs() < 0.6,
            "resized to 150%: {state:?}"
        );
        assert_eq!(state.alt, "Teal to orange gradient");
        assert!(picture_heading(Some(&state), false).contains("135"));
        assert_eq!(control_spec("Picture").0, "Picture panel");
        assert_eq!(control_spec("Header").0, "Edit header");
        assert_eq!(control_spec("Close H/F").2, Some("Esc"));
        doc.edit_header_footer(HeaderFooterKind::Header).unwrap();
        assert!(
            doc.paragraph_text().contains("batch 19"),
            "fixture header: {:?}",
            doc.paragraph_text()
        );
        doc.close_header_footer().unwrap();
        assert_eq!(doc.header_footer_kind(), None);
    }

    /// Batch 19 picture panel through real GPUI
    /// dispatch: percent resize, alt typing that never
    /// leaks into the document, exact width, and a
    /// stale pin refusing after the caret moves.
    #[gpui::test]
    fn gpui_dispatch_picture_resize_alt_and_stale_pin(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let image = fixture_image_path().expect("fixture bmp");
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.insert_image_path(&image, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Picture");
        assert!(cx.debug_bounds("picture-heading").is_some(), "panel open");
        click(cx, "picture-scale-50");
        let width = view.read_with(cx, |shell, _| {
            shell.doc.borrow().picture_state().unwrap().width_pt
        });
        assert!((width - 45.0).abs() < 0.6, "50% resize: {width}");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("50%"),
            "status reports resize"
        );

        // Alt field: select all, type, Enter applies.
        // Typing must not leak into the document.
        click(cx, "picture-alt-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("gradient");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (alt, para) = view.read_with(cx, |shell, _| {
            (
                shell.doc.borrow().picture_state().unwrap().alt,
                shell.doc.borrow().paragraph_text(),
            )
        });
        assert_eq!(alt, "gradient");
        assert!(
            !para.contains("gradient"),
            "alt typing stayed in the field: {para:?}"
        );

        // Exact width field.
        click(cx, "picture-width-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("180");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let width = view.read_with(cx, |shell, _| {
            shell.doc.borrow().picture_state().unwrap().width_pt
        });
        assert!((width - 180.0).abs() < 0.6, "exact width: {width}");

        // Impossible exact width (Dot PR #36 P2): 1 pt
        // wide would make the 180×120 picture 0.67 pt
        // tall, under the frame floor. The refusal is
        // the status, and geometry / revision / undo
        // are exactly as before the apply.
        let (content, can_undo) = view.read_with(cx, |shell, _| {
            (
                shell.doc.borrow().content_revision(),
                shell.doc.borrow().can_undo(),
            )
        });
        click(cx, "picture-width-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("1");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (state, status) = view.read_with(cx, |shell, _| {
            (
                shell.doc.borrow().picture_state().unwrap(),
                shell.status.clone(),
            )
        });
        assert!(
            (state.width_pt - 180.0).abs() < 0.6 && (state.height_pt - 120.0).abs() < 0.6,
            "refused width changes no geometry: {state:?}"
        );
        assert!(
            status.contains("height") && status.contains("4000"),
            "refusal reason is the status: {status}"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "refusal bumps no revision"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().can_undo()),
            can_undo,
            "refusal adds no undo step"
        );

        // Stale pin: caret moves while the panel is
        // open, the next apply refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "picture-scale-50");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel apply changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Picture");
        assert!(
            view.read_with(cx, |shell, _| shell.picture_panel.is_none()),
            "toolbar toggles the panel closed"
        );
    }

    /// Batch 19 header/footer through real GPUI
    /// dispatch: toolbar entry, typing into each story,
    /// Close H/F back to the body, Esc closes too.
    #[gpui::test]
    fn gpui_dispatch_header_footer_edit_type_close(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let kind = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |shell, _| shell.doc.borrow().header_footer_kind())
        };

        click(cx, "toolbar-Header");
        assert_eq!(kind(cx), Some(HeaderFooterKind::Header));
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Editing header"),
            "status says how to get back"
        );
        cx.simulate_keystrokes("headertext");
        cx.run_until_parked();
        // The sample already has a header; the caret
        // lands at its end and typing appends there.
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
                .ends_with("headertext"),
            "typed into the header story"
        );

        click(cx, "toolbar-Footer");
        assert_eq!(kind(cx), Some(HeaderFooterKind::Footer));
        cx.simulate_keystrokes("footertext");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
                .ends_with("footertext"),
            "typed into the footer story"
        );

        click(cx, "toolbar-Close H/F");
        assert_eq!(kind(cx), None, "close returns to the body");

        // Reopen the header: text kept, Esc closes.
        click(cx, "toolbar-Header");
        // The sample already has a header; the caret
        // lands at its end and typing appends there.
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
                .ends_with("headertext"),
            "typed into the header story"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(kind(cx), None, "Esc closes header/footer editing");
    }

    /// Dot PR #35 P3 follow-up: the picker pin is bound
    /// to content, not paint. A paint-only spellcheck
    /// toggle while the picker is open must not stale
    /// it — the callback still inserts at the pinned
    /// selection.
    #[gpui::test]
    fn gpui_dispatch_image_picker_pin_survives_paint_only(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let image = fixture_image_path().expect("fixture bmp");
        let (pin, content, paint) = view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            cx.notify();
            (
                pin,
                shell.doc.borrow().content_revision(),
                shell.doc.borrow().paint_generation(),
            )
        });
        cx.run_until_parked();
        // Paint-only change while the picker is "open".
        let bounds = cx
            .debug_bounds("toolbar-Spellcheck")
            .expect("spellcheck painted");
        cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        let (content_after, paint_after) = view.read_with(cx, |shell, _| {
            (
                shell.doc.borrow().content_revision(),
                shell.doc.borrow().paint_generation(),
            )
        });
        assert_eq!(content_after, content, "toggle is paint-only");
        assert!(paint_after > paint, "toggle repainted");
        view.update(cx, |shell, cx| {
            shell.insert_image_path(&image, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .starts_with("Inserted picture"),
            "pin stayed valid across the paint-only toggle"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().picture_state().is_some()),
            "picture inserted at the pinned caret"
        );
    }

    #[test]
    fn pt_label_keeps_fractions() {
        // Dot PR #36 P3: fractional points report as
        // themselves, never rounded to a whole point.
        assert_eq!(pt_label(135.0), "135");
        assert_eq!(pt_label(180.5), "180.5");
        assert_eq!(pt_label(63.25), "63.25");
        assert_eq!(pt_label(0.0), "0");
        assert_eq!(pt_label(-72.0), "-72");
        assert_eq!(pt_label(-0.001), "0");
        let state = PictureState {
            width_pt: 180.5,
            height_pt: 120.25,
            alt: "x".into(),
        };
        assert!(
            picture_heading(Some(&state), false).contains("180.5 × 120.25 pt"),
            "{}",
            picture_heading(Some(&state), false)
        );
    }

    #[test]
    fn batch20_fixture_arms_page_setup_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, true, false, false, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch20 fixture");
        assert!(fixture.batch20);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.page_setup_state();
        assert!(state.landscape, "{state:?}");
        assert_eq!(state.margin_preset(), Some(MarginPreset::Narrow));
        assert_eq!(state.columns, 2);
        let heading = page_setup_heading(&state, false);
        assert!(heading.contains("landscape 792 × 612 pt"), "{heading}");
        assert!(heading.contains("2 columns"), "{heading}");
        assert_eq!(control_spec("Page setup").0, "Page setup panel");
    }

    /// Batch 20 page setup through real GPUI dispatch:
    /// preset, exact fractional margins typed in the
    /// field (never leaking into the document),
    /// orientation, columns + separator + space, an
    /// impossible margin refusal, and a stale pin
    /// refusing after the caret moves.
    #[gpui::test]
    fn gpui_dispatch_page_setup_margins_orientation_columns(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let state = |cx: &mut gpui::VisualTestContext| {
            view.update(cx, |shell, _| shell.doc.borrow_mut().page_setup_state())
        };

        click(cx, "toolbar-Page setup");
        assert!(
            cx.debug_bounds("page-setup-heading").is_some(),
            "panel open"
        );
        click(cx, "page-margins-narrow");
        assert_eq!(state(cx).margin_preset(), Some(MarginPreset::Narrow));
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Narrow"),
            "status reports preset"
        );

        // Exact fractional top margin through the field.
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        click(cx, "page-margin-top-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("54.5");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            (state(cx).margin_top_pt - 54.5).abs() < 0.01,
            "fractional margin applied: {:?}",
            state(cx)
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("T54.5"),
            "status keeps the fraction"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "field typing stayed in the field"
        );

        // Impossible margins refuse, geometry unchanged.
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "page-margin-left-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("600");
        click(cx, "page-margins-apply");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("no room for text"),
            "refusal is the status"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "refusal bumps no revision"
        );
        // Restore the left field to the applied value so
        // later applies are not blocked by the bad text
        // still sitting in it (panel refresh preserves
        // unapplied margins on purpose).
        click(cx, "page-margin-left-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("36");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        click(cx, "page-orientation-landscape");
        assert!(state(cx).landscape);
        click(cx, "page-columns-2");
        assert_eq!(state(cx).columns, 2);
        click(cx, "page-columns-left");
        let current = state(cx);
        assert!(current.columns_unequal, "{current:?}");
        assert_eq!(current.columns_narrow_left, Some(true));
        click(cx, "page-columns-separator");
        let current = state(cx);
        assert!(
            current.column_separator && current.columns_unequal,
            "{current:?}"
        );
        click(cx, "page-columns-3");
        assert_eq!(state(cx).columns, 3);
        click(cx, "page-column-space-field");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("18");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!((state(cx).column_space_pt - 18.0).abs() < 0.01);

        // Stale pin: caret moves while the panel is
        // open, the next apply refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "page-orientation-portrait");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel apply changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Page setup");
        assert!(
            view.read_with(cx, |shell, _| shell.page_setup_panel.is_none()),
            "toolbar toggles the panel closed"
        );
    }

    #[test]
    fn batch21_fixture_arms_comments_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, true, false, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch21 fixture");
        assert!(fixture.batch21);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let notes = doc.notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].kind, NoteKind::Footnote);
        assert_eq!(notes[0].text, "Batch 21 note, typed in the footnote.");
        assert_eq!(doc.note_kind_at_caret(), None, "fixture returns to body");
        let comments = doc.comments();
        assert_eq!(comments.len(), 2, "{comments:?}");
        assert_eq!(comments[1].parent, Some(comments[0].id));
        let heading = comments_heading(&comments, false);
        assert!(
            heading.contains("1 thread, 1 reply, 0 resolved"),
            "{heading}"
        );
        assert!(comment_entry_label(&comments[1]).starts_with("↳ Reply"));

        // Dot PR #38 r2 P2: a legacy mixed thread
        // (resolved root, unresolved reply + nested
        // reply) reads resolved on every row — heading
        // counts it once, the nested label says
        // resolved, and its button offers Reopen for
        // the one-click reopen the bridge performs.
        let mixed = |id: u32, parent: Option<u32>, resolved: bool| CommentEntry {
            id,
            author: "Ann".into(),
            date: String::new(),
            resolved,
            thread_resolved: true,
            parent,
            text: format!("c{id}"),
            anchored: true,
        };
        let mixed = vec![
            mixed(1, None, true),
            mixed(2, Some(1), false),
            mixed(3, Some(2), false),
        ];
        let heading = comments_heading(&mixed, false);
        assert!(
            heading.contains("1 thread, 2 replies, 1 resolved"),
            "{heading}"
        );
        assert!(
            comment_entry_label(&mixed[2]).contains("· resolved"),
            "{}",
            comment_entry_label(&mixed[2])
        );
        assert_eq!(comment_toggle_label(&mixed[2]), "Reopen");
        assert_eq!(comment_toggle_label(&mixed[0]), "Reopen");
        let open = CommentEntry {
            thread_resolved: false,
            ..mixed[2].clone()
        };
        assert_eq!(comment_toggle_label(&open), "Resolve");
        assert!(!comment_entry_label(&open).contains("resolved"));

        assert_eq!(control_spec("Footnote").0, "Insert footnote");
        assert_eq!(control_spec("Comments").2, Some("Ctrl+Alt+M"));
    }

    /// Batch 21 notes/comments through real GPUI
    /// dispatch: insert a footnote from the toolbar,
    /// type it, Esc back to the body; then the comments
    /// panel — add through the field (typing never
    /// leaks), reply, resolve, navigate, delete, and a
    /// stale pin refusing.
    #[gpui::test]
    fn gpui_dispatch_footnote_and_comments_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            // debug_bounds wants a &'static selector; the
            // comment-row selectors carry the comment id.
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        click(cx, "toolbar-Footnote");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().note_kind_at_caret()),
            Some(NoteKind::Footnote),
            "caret lands in the footnote"
        );
        cx.simulate_keystrokes("typed space note");
        cx.run_until_parked();
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow_mut().notes()[0]
                .text
                .clone()),
            "typed note"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().note_kind_at_caret()),
            None,
            "Esc returns to the body"
        );

        click(cx, "toolbar-Comments");
        assert!(cx.debug_bounds("comments-heading").is_some(), "panel open");
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        click(cx, "comment-field");
        cx.simulate_keystrokes("first space comment");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let comments = view.update(cx, |shell, _| shell.doc.borrow_mut().comments());
        assert_eq!(comments.len(), 1, "{comments:?}");
        assert_eq!(comments[0].text, "first comment");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "field typing stayed in the field"
        );
        let id = comments[0].id;

        click(cx, &format!("comment-reply-{id}"));
        cx.simulate_keystrokes("a space reply");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let comments = view.update(cx, |shell, _| shell.doc.borrow_mut().comments());
        assert_eq!(comments.len(), 2, "{comments:?}");
        assert_eq!(comments[1].parent, Some(id));

        click(cx, &format!("comment-resolve-{id}-resolve"));
        assert!(
            view.update(cx, |shell, _| shell
                .doc
                .borrow_mut()
                .comments()
                .iter()
                .all(|c| c.resolved)),
            "thread resolved from the panel"
        );

        // Dot PR #38 P2: Reply/Edit on a resolved
        // thread refuse until reopened — status says
        // so, the field mode is not armed, and no
        // mixed unresolved reply is added.
        click(cx, &format!("comment-reply-{id}"));
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("reopen it before replying"),
            "resolved reply refusal is the status"
        );
        click(cx, &format!("comment-edit-{id}"));
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("reopen it before editing"),
            "resolved edit refusal is the status"
        );
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow_mut().comments().len()),
            2,
            "refusals added nothing"
        );

        // Reopen, then reply works again and the whole
        // thread is unresolved together.
        click(cx, &format!("comment-resolve-{id}-reopen"));
        click(cx, &format!("comment-reply-{id}"));
        cx.simulate_keystrokes("after space reopen");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let comments = view.update(cx, |shell, _| shell.doc.borrow_mut().comments());
        assert_eq!(comments.len(), 3, "{comments:?}");
        assert!(
            comments.iter().all(|c| !c.resolved),
            "reopened thread replies unresolved together: {comments:?}"
        );
        assert_eq!(comments[2].parent, Some(id));

        click(cx, "comment-next");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("anchored comment"),
            "navigation reports honestly"
        );

        // Stale pin: caret moves while the panel is
        // open, delete refuses and changes nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, &format!("comment-delete-{id}"));
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel delete changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Comments");
        assert!(
            view.read_with(cx, |shell, _| shell.comments_panel.is_none()),
            "toolbar toggles the panel closed"
        );
    }
    #[test]
    fn batch22_fixture_arms_changes_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, true, false, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch22 fixture");
        assert!(fixture.batch22);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        assert!(doc.track_changes_enabled(), "fixture leaves tracking on");
        let changes = doc.tracked_changes();
        assert_eq!(changes.len(), 3, "{changes:?}");
        let labels: Vec<String> = changes.iter().map(change_entry_label).collect();
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("Formatted") && l.contains("Bold")),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("Inserted") && l.contains("reviewed")),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("Deleted") && l.contains("engine-backed")),
            "{labels:?}"
        );
        let heading = changes_heading(&changes, true, false);
        assert!(heading.contains("3 in the body · tracking on"), "{heading}");
        assert!(
            changes_heading(&[], false, false).contains("none in the body · tracking off"),
            "empty heading never claims the document has none"
        );
        assert_eq!(control_spec("Track changes").0, "Track Changes");
        assert_eq!(control_spec("Track changes").2, Some("Ctrl+Shift+E"));
        assert_eq!(control_spec("Changes").0, "Tracked changes panel");
    }

    /// Batch 22 track changes through real GPUI
    /// dispatch: toolbar toggle, typing recorded,
    /// changes panel (typing never leaks), Next /
    /// Accept / Reject, no-change honesty, stale pin,
    /// and Ctrl+Shift+E.
    #[gpui::test]
    fn gpui_dispatch_track_changes_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        click(cx, "toolbar-Track changes");
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().track_changes_enabled()),
            "toolbar turns tracking on"
        );
        cx.simulate_keystrokes("tracked space");
        cx.run_until_parked();
        // A tracked deletion beside the insertion.
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.set_paragraph_selection_bytes(8, 12);
            doc.delete_forward().unwrap();
            doc.nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(
            view.update(cx, |shell, _| shell
                .doc
                .borrow_mut()
                .tracked_changes()
                .len()),
            2,
            "insertion and deletion recorded"
        );

        click(cx, "toolbar-Changes");
        assert!(cx.debug_bounds("changes-heading").is_some(), "panel open");
        assert!(cx.debug_bounds("change-entry-0").is_some(), "rows rendered");
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("xyz");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );

        // Dot PR #39 P2: toggling Track Changes with
        // the panel open refreshes (re-pins) the panel
        // instead of panicking on a RefMut held across
        // the match — toolbar and Ctrl+Shift+E alike,
        // and the panel stays open with the new state.
        click(cx, "toolbar-Track changes");
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().track_changes_enabled()),
            "toolbar toggles tracking off with the panel open"
        );
        assert!(
            cx.debug_bounds("changes-heading").is_some(),
            "panel stays open"
        );
        assert!(
            view.read_with(cx, |shell, _| shell
                .changes_panel
                .as_ref()
                .is_some_and(|panel| !panel.tracking)),
            "panel re-pinned with tracking off"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Track Changes off"),
            "toggle-off status"
        );
        cx.simulate_keystrokes("ctrl-shift-e");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().track_changes_enabled()),
            "ctrl-shift-e toggles tracking back on with the panel open"
        );
        assert!(
            view.read_with(cx, |shell, _| shell
                .changes_panel
                .as_ref()
                .is_some_and(|panel| panel.tracking)),
            "panel re-pinned with tracking on"
        );
        cx.simulate_keystrokes("xyz");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing still never leaks after the toggle"
        );

        click(cx, "change-next");
        assert_eq!(
            view.read_with(cx, |shell, _| shell
                .doc
                .borrow()
                .paragraph_selection_bytes()),
            (0, 8),
            "next selects the insertion"
        );
        click(cx, "change-accept");
        assert_eq!(
            view.update(cx, |shell, _| shell
                .doc
                .borrow_mut()
                .tracked_changes()
                .len()),
            1,
            "accept resolves the insertion"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("next change selected"),
            "accept-and-next status"
        );
        click(cx, "change-reject");
        assert_eq!(
            view.update(cx, |shell, _| shell
                .doc
                .borrow_mut()
                .tracked_changes()
                .len()),
            0,
            "reject resolves the deletion"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("none left in the body"),
            "last-change status"
        );

        // Accept with nothing left: honest no-change.
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "change-accept");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "no-change accept bumps nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("No tracked change at the selection"),
            "no-change status"
        );

        // Dot PR #39 r2 P2: a no-change Accept must not
        // collapse the backward selection the panel
        // pinned — the pin stays current, so the next
        // click acts instead of refusing as stale.
        click(cx, "toolbar-Changes");
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().set_paragraph_selection_bytes(8, 0);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Changes");
        assert!(
            cx.debug_bounds("changes-heading").is_some(),
            "panel reopened"
        );
        click(cx, "change-accept");
        assert_eq!(
            view.read_with(cx, |shell, _| shell
                .doc
                .borrow()
                .paragraph_selection_bytes()),
            (8, 0),
            "no-change accept preserves the backward selection"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("No tracked change at the selection"),
            "no-change status from a backward selection"
        );
        // A second click acts on the same pin instead of
        // refusing as stale. (Not Accept all: that
        // resolves changes outside the body too, and the
        // sample carries one.)
        click(cx, "change-reject");
        let status = view.read_with(cx, |shell, _| shell.status.clone());
        assert!(
            status.contains("No tracked change at the selection"),
            "pin still current after no-change accept: {status}"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell
                .doc
                .borrow()
                .paragraph_selection_bytes()),
            (8, 0),
            "no-change reject preserves the backward selection"
        );

        // Stale pin: caret moves while the panel is
        // open, Accept all refuses and changes nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "change-accept-all");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel accept-all changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Changes");
        assert!(
            view.read_with(cx, |shell, _| shell.changes_panel.is_none()),
            "toolbar toggles the panel closed"
        );

        // Ctrl+Shift+E toggles tracking; plain Ctrl+E
        // still centers.
        cx.simulate_keystrokes("ctrl-shift-e");
        cx.run_until_parked();
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().track_changes_enabled()),
            "ctrl-shift-e turns tracking off"
        );
        cx.simulate_keystrokes("ctrl-e");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().alignment()),
            Alignment::Center,
            "ctrl-e still centers"
        );
    }

    /// P3 (Dot PR #38): the legacy mixed thread
    /// (resolved root, unresolved reply + nested reply)
    /// rendered in the real comments panel — the nested
    /// row itself offers Reopen, and clicking that same
    /// row's button reopens the whole thread in one
    /// click. The bridge fixture test covers the API;
    /// this covers the rendered row and its click.
    #[gpui::test]
    fn gpui_dispatch_mixed_thread_reopen_same_row(cx: &mut gpui::TestAppContext) {
        fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
            fn crc32(bytes: &[u8]) -> u32 {
                let mut crc = 0xFFFF_FFFFu32;
                for &b in bytes {
                    crc ^= u32::from(b);
                    for _ in 0..8 {
                        crc = if crc & 1 != 0 {
                            (crc >> 1) ^ 0xEDB8_8320
                        } else {
                            crc >> 1
                        };
                    }
                }
                !crc
            }
            let mut out = Vec::new();
            let mut central = Vec::new();
            for (name, bytes) in entries {
                let offset = out.len() as u32;
                let crc = crc32(bytes);
                let len = bytes.len() as u32;
                let name_len = name.len() as u16;
                out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
                out.extend_from_slice(&20u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&0x21u16.to_le_bytes());
                out.extend_from_slice(&crc.to_le_bytes());
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(&name_len.to_le_bytes());
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(name.as_bytes());
                out.extend_from_slice(bytes);
                central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
                central.extend_from_slice(&20u16.to_le_bytes());
                central.extend_from_slice(&20u16.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0x21u16.to_le_bytes());
                central.extend_from_slice(&crc.to_le_bytes());
                central.extend_from_slice(&len.to_le_bytes());
                central.extend_from_slice(&len.to_le_bytes());
                central.extend_from_slice(&name_len.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0u16.to_le_bytes());
                central.extend_from_slice(&0u32.to_le_bytes());
                central.extend_from_slice(&offset.to_le_bytes());
                central.extend_from_slice(name.as_bytes());
            }
            let central_offset = out.len() as u32;
            let central_len = central.len() as u32;
            out.extend_from_slice(&central);
            out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            out.extend_from_slice(&central_len.to_le_bytes());
            out.extend_from_slice(&central_offset.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out
        }

        // The same legacy package as the bridge fixture:
        // only the root is done in commentsExtended.
        let document = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:commentRangeStart w:id="0"/><w:commentRangeStart w:id="1"/><w:commentRangeStart w:id="2"/><w:r><w:t>Alpha beta gamma.</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r><w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r><w:commentRangeEnd w:id="2"/><w:r><w:commentReference w:id="2"/></w:r></w:p></w:body></w:document>"#;
        let comments = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:comment w:id="0" w:author="Ann" w:date="2026-01-02T10:00:00" w:initials="A"><w:p w14:paraId="11111111"><w:r><w:t>Root.</w:t></w:r></w:p></w:comment><w:comment w:id="1" w:author="Ben" w:date="2026-01-03T11:00:00" w:initials="B"><w:p w14:paraId="22222222"><w:r><w:t>Reply.</w:t></w:r></w:p></w:comment><w:comment w:id="2" w:author="Ann" w:date="2026-01-04T12:00:00" w:initials="A"><w:p w14:paraId="33333333"><w:r><w:t>Nested.</w:t></w:r></w:p></w:comment></w:comments>"#;
        let comments_ex = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:commentEx w15:paraId="11111111" w15:done="1"/><w15:commentEx w15:paraId="22222222" w15:paraIdParent="11111111" w15:done="0"/><w15:commentEx w15:paraId="33333333" w15:paraIdParent="22222222" w15:done="0"/></w15:commentsEx>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#;
        let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/><Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/></Relationships>"#;
        let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/><Override PartName="/word/commentsExtended.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml"/></Types>"#;
        let bytes = stored_zip(&[
            ("[Content_Types].xml", content_types.as_bytes()),
            ("_rels/.rels", root_rels.as_bytes()),
            ("word/document.xml", document.as_bytes()),
            ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
            ("word/styles.xml", styles.as_bytes()),
            ("word/comments.xml", comments.as_bytes()),
            ("word/commentsExtended.xml", comments_ex.as_bytes()),
        ]);
        let dir = std::env::temp_dir().join(format!("wc-mixed22-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("legacy-mixed.docx");
        std::fs::write(&target, &bytes).unwrap();
        let doc = DocumentView::open_path(&target).expect("legacy mixed fixture opens");

        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(doc, None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        click(cx, "toolbar-Comments");
        assert!(cx.debug_bounds("comments-heading").is_some(), "panel open");
        // The rendered rows: root resolved, reply and
        // nested unresolved in their raw flags, yet the
        // whole thread reads resolved and the nested
        // row's own button offers Reopen.
        let entries = view.read_with(cx, |shell, _| {
            shell
                .comments_panel
                .as_ref()
                .map(|panel| panel.entries.clone())
                .unwrap_or_default()
        });
        assert_eq!(entries.len(), 3, "{entries:?}");
        let nested = entries
            .iter()
            .find(|e| e.text == "Nested.")
            .expect("nested row")
            .clone();
        assert!(!nested.resolved, "raw flag keeps the legacy mix");
        assert!(nested.thread_resolved, "effective status resolved");
        assert_eq!(comment_toggle_label(&nested), "Reopen");
        assert!(
            comment_entry_label(&nested).contains("· resolved"),
            "{}",
            comment_entry_label(&nested)
        );
        let nested_selector: &'static str =
            Box::leak(format!("comment-entry-{}", nested.id).into_boxed_str());
        assert!(
            cx.debug_bounds(nested_selector).is_some(),
            "nested row rendered"
        );
        // Dot PR #39 P3: the rendered button itself
        // says Reopen — its selector carries the label
        // it paints, so this asserts the row a user
        // sees, not only the label function. No Resolve
        // button stands on that row.
        let reopen_selector: &'static str =
            Box::leak(format!("comment-resolve-{}-reopen", nested.id).into_boxed_str());
        assert!(
            cx.debug_bounds(reopen_selector).is_some(),
            "nested row's rendered button says Reopen"
        );
        let resolve_selector: &'static str =
            Box::leak(format!("comment-resolve-{}-resolve", nested.id).into_boxed_str());
        assert!(
            cx.debug_bounds(resolve_selector).is_none(),
            "nested row renders no Resolve button"
        );

        // One click on that same row's Reopen button
        // reopens the whole thread — not a first click
        // that re-resolves it.
        click(cx, &format!("comment-resolve-{}-reopen", nested.id));
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("reopened"),
            "reopen status"
        );
        let entries = view.update(cx, |shell, _| shell.doc.borrow_mut().comments());
        assert!(
            entries.iter().all(|c| !c.resolved && !c.thread_resolved),
            "whole thread reopened from the nested row: {entries:?}"
        );
        let panel_entries = view.read_with(cx, |shell, _| {
            shell
                .comments_panel
                .as_ref()
                .map(|panel| panel.entries.clone())
                .unwrap_or_default()
        });
        assert!(
            panel_entries.iter().all(|c| !c.thread_resolved),
            "rendered panel re-pinned unresolved: {panel_entries:?}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn batch23_fixture_arms_links_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, true, false, false, false, false, false, false, false,
            false,
        )
        .expect("batch23 fixture");
        assert!(fixture.batch23);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        assert!(doc.has_toc(), "fixture inserts the TOC");
        assert_eq!(doc.bookmarks(), ["IntroMark"]);
        assert_eq!(
            doc.link_state(),
            LinkState::One("https://example.com".into()),
            "fixture leaves the linked word selected"
        );
        assert_eq!(doc.selected_text(), "Thursday");
        let targets = doc.link_targets();
        assert!(
            targets
                .headings
                .iter()
                .any(|h| h.level == 1 && h.text.contains("Why share a studio?")),
            "heading targets: {targets:?}"
        );
        let panel = LinksPanel::capture(&mut doc, LinksMode::Link);
        assert_eq!(panel.address.text, "https://example.com");
        assert_eq!(panel.text.text, "Thursday");
        let heading = links_heading(&panel, false);
        assert!(
            heading.contains("selection links to https://example.com"),
            "{heading}"
        );
        assert_eq!(control_spec("Link").2, Some("Ctrl+K"));
        assert_eq!(control_spec("Bookmark").2, Some("Ctrl+Shift+F5"));
        assert_eq!(control_spec("TOC").0, "Table of contents panel");
    }

    /// Batch 23 hyperlink/bookmark/TOC through real
    /// GPUI dispatch: Ctrl+K link panel (typing stays
    /// in the field, Enter applies, Remove unlinks),
    /// bookmark add/go/delete with a stale-pin refusal,
    /// and TOC insert/update/remove.
    #[gpui::test]
    fn gpui_dispatch_links_bookmark_toc_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        // Select "The" in the title, Ctrl+K opens the
        // link panel over it with the text prefilled.
        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.set_paragraph_selection_bytes(0, 3);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Link");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("links-heading").is_some(),
            "link panel open"
        );
        assert!(
            cx.debug_bounds("link-place-top").is_some(),
            "place targets rendered"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell
                .links_panel
                .as_ref()
                .map(|panel| panel.text.text.clone())),
            Some("The".to_string()),
            "display text prefilled from the selection"
        );
        // Typing goes to the address field, never the
        // document; Enter applies the link.
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("example.com");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().link_state()),
            LinkState::One("example.com".into()),
            "enter applies the typed address"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Linked to"),
            "link status"
        );

        // Remove link from the same panel; text stays.
        click(cx, "link-remove");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().link_state()),
            LinkState::None,
            "remove unlinks"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "text kept after remove"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "esc closes the panel"
        );

        // Ctrl+K reopens it from the document.
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("links-heading").is_some(),
            "ctrl-k opens the link panel"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // Bookmark the selection: Ctrl+Shift+F5, type a
        // name, Enter adds; Go and Delete act on the row.
        cx.simulate_keystrokes("ctrl-shift-f5");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("bookmark-add").is_some(),
            "bookmark panel open"
        );
        cx.simulate_keystrokes("titlemark");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow_mut().bookmarks()),
            ["titlemark"],
            "bookmark added"
        );
        assert!(
            cx.debug_bounds("bookmark-entry-titlemark").is_some(),
            "bookmark row rendered"
        );
        click(cx, "bookmark-go-titlemark");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("bookmark titlemark"),
            "go status"
        );

        // Stale pin: caret moves while the panel is
        // open, Add refuses and changes nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "bookmark-add");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel add changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Bookmark");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the panel closed"
        );

        // Delete the bookmark from a fresh panel.
        click(cx, "toolbar-Bookmark");
        click(cx, "bookmark-delete-titlemark");
        assert!(
            view.update(cx, |shell, _| shell.doc.borrow_mut().bookmarks())
                .is_empty(),
            "bookmark deleted"
        );

        // TOC: insert at the document start, update,
        // remove — all from the panel.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-TOC");
        assert!(cx.debug_bounds("toc-insert").is_some(), "toc panel open");
        click(cx, "toc-level-2");
        click(cx, "toc-insert");
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().has_toc()),
            "toc inserted"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Table of contents inserted (levels 1–2)"),
            "insert status"
        );
        click(cx, "toc-update");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Table of contents updated"),
            "update status"
        );
        click(cx, "toc-remove");
        assert!(
            !view.read_with(cx, |shell, _| shell.doc.borrow().has_toc()),
            "toc removed"
        );
        click(cx, "toolbar-TOC");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the toc panel closed"
        );
    }

    #[test]
    fn batch24_fixture_arms_xref_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, true, false, false, false, false, false, false,
            false,
        )
        .expect("batch24 fixture");
        assert!(fixture.batch24);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        assert_eq!(doc.caption_labels(), ["Figure"]);
        assert_eq!(
            doc.cross_ref_targets(&CrossRefKind::Caption("Figure".to_string())),
            [
                "Figure 1: The shared studio",
                "Figure 2: Thursday, every week"
            ],
            "fixture captions numbered in order"
        );
        assert!(
            doc.paragraph_text().contains("See Figure 1."),
            "fixture cross-reference at the intro end: {:?}",
            doc.paragraph_text()
        );
        assert_eq!(control_spec("Caption").0, "Caption panel");
        assert_eq!(control_spec("Cross-ref").0, "Cross-reference panel");
    }

    /// Batch 24 caption/cross-reference through real
    /// GPUI dispatch: toolbar Caption (typing stays in
    /// the field, Enter inserts numbered), toolbar
    /// Cross-ref (kind + label-and-number + target row
    /// inserts), stale-pin refusal, Update fields, and
    /// the Update fields refusal on two inline tables
    /// of contents sharing one paragraph.
    #[gpui::test]
    fn gpui_dispatch_caption_xref_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Caption");
        assert!(
            cx.debug_bounds("caption-insert").is_some(),
            "caption panel open"
        );
        assert!(
            cx.debug_bounds("caption-label-Figure").is_some(),
            "label choices rendered"
        );
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("kiln");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Caption inserted: Figure 1: kiln"),
            "caption status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow().caption_labels()),
            ["Figure"]
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "esc closes the panel"
        );

        // Cross-reference to the caption from the
        // document end, label-and-number.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Cross-ref");
        assert!(
            cx.debug_bounds("xref-kind-2").is_some(),
            "xref panel open with kind choices"
        );
        click(cx, "xref-kind-2");
        click(cx, "xref-show-number");
        assert!(
            cx.debug_bounds("xref-target-0").is_some(),
            "caption target rendered"
        );
        click(cx, "xref-target-0");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Cross-reference inserted: Figure 1"),
            "xref status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // Stale pin: caret moves while the panel is
        // open, a target click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "xref-target-0");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel insert changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Cross-ref");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the panel closed"
        );

        // Update fields from a fresh panel.
        click(cx, "toolbar-Cross-ref");
        click(cx, "update-fields");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Fields updated"),
            "update fields status"
        );
        click(cx, "toolbar-Cross-ref");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the xref panel closed"
        );

        // Update fields on a document whose two inline
        // tables of contents share one paragraph
        // refuses through the same button and mutates
        // nothing (Dot PR #41 P2): the field update
        // runs the TOC preflight, so the non-target
        // table's cache is never cleared for page
        // numbers computed without it.
        {
            use wordcraft_engine::doc::props::CharProps;
            use wordcraft_engine::doc::{Document, InlineObject, Path, StoryRef};
            let cached = |result: &str| InlineObject::Field {
                instr: "TOC \\o \"1-3\" \\h \\z \\u".into(),
                result: result.into(),
                locked: false,
                dirty: false,
                code: false,
                form: String::new(),
            };
            let mut doc =
                Document::from_text("KeepBefore KeepAfter\nOld entry\t9\nAlpha\nBody text.");
            for (block, style) in [(0, "Normal"), (1, "TOC1"), (2, "Heading1")] {
                doc.para_mut(StoryRef::Body, &Path::top(block))
                    .unwrap()
                    .props
                    .style = Some(style.into());
            }
            {
                let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
                let n = para.len();
                para.insert_object(n, cached("SecondCache"), &CharProps::default())
                    .unwrap();
                para.insert_object(11, cached("FirstCache"), &CharProps::default())
                    .unwrap();
            }
            view.update(cx, |shell, cx| {
                shell.doc = Rc::new(RefCell::new(DocumentView::from_document(
                    doc,
                    "batch24-toc".into(),
                )));
                shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
                cx.notify();
            });
            cx.run_until_parked();
            let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
            assert!(
                para_before.contains("FirstCache") && para_before.contains("SecondCache"),
                "fixture caches stand: {para_before:?}"
            );
            let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
            click(cx, "toolbar-Cross-ref");
            click(cx, "update-fields");
            assert!(
                view.read_with(cx, |shell, _| shell.status.clone())
                    .contains("shares this one's paragraph"),
                "update fields refusal is the status: {}",
                view.read_with(cx, |shell, _| shell.status.clone())
            );
            assert_eq!(
                view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
                para_before,
                "refusal keeps both caches and the shared text"
            );
            assert_eq!(
                view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
                content,
                "refusal bumps nothing"
            );
            assert!(
                view.read_with(cx, |shell, _| shell.doc.borrow().has_toc()),
                "both tables still stand"
            );
        }
    }
    #[test]
    fn batch25_fixture_arms_index_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, true, false, false, false, false, false,
            false,
        )
        .expect("batch25 fixture");
        assert!(fixture.batch25);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        assert_eq!(doc.figures_state().labels, ["Figure"]);
        assert_eq!(doc.index_state().marked, 2);
        assert!(!doc.index_state().present);
        assert_eq!(control_spec("Figures").0, "Table of figures panel");
        assert_eq!(control_spec("Index").0, "Index panel");
        assert_eq!(control_spec("Index").2, Some("Alt+Shift+X"));
    }

    /// Batch 25 table of figures / index through real
    /// GPUI dispatch: toolbar Caption then Figures
    /// (insert lists the caption, Update rebuilds),
    /// toolbar Index (typing stays in the entry field,
    /// Enter marks, Insert index lists it), Alt+Shift+X
    /// opens the index panel, and a stale-pin click
    /// refuses and changes nothing.
    #[gpui::test]
    fn gpui_dispatch_figures_index_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        // A caption first, through the caption panel.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Caption");
        cx.simulate_keystrokes("kiln");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Caption inserted: Figure 1: kiln"),
            "caption status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // Table of figures at the top lists it.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Figures");
        assert!(
            cx.debug_bounds("figures-insert").is_some(),
            "figures panel open"
        );
        assert!(
            cx.debug_bounds("figures-label-Figure").is_some(),
            "label choices rendered"
        );
        click(cx, "figures-insert");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Table of figures inserted (Figure)"),
            "figures status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow().figures_state().labels),
            ["Figure"]
        );
        click(cx, "figures-update");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Table of figures updated"),
            "figures update status"
        );
        click(cx, "toolbar-Figures");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the figures panel closed"
        );

        // Index: Alt+Shift+X opens it, typing stays in
        // the entry field, Enter marks, Insert lists.
        cx.simulate_keystrokes("alt-shift-x");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("index-mark").is_some(),
            "alt-shift-x opens the index panel"
        );
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("studio");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Index entry marked: studio"),
            "mark status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "index-insert");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Index inserted (1 marked entry)"),
            "index status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().index_state().present),
            "index present"
        );
        click(cx, "index-update");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Index updated"),
            "index update status"
        );

        // Stale pin: caret moves while the panel is
        // open, an insert click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "index-insert");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel insert changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Index");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the index panel closed"
        );
    }
    #[test]
    fn batch26_fixture_arms_sources_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, false, true, false, false, false, false,
            false,
        )
        .expect("batch26 fixture");
        assert!(fixture.batch26);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.bibliography_state();
        assert_eq!(state.present, 1, "fixture bibliography stands: {state:?}");
        assert_eq!(state.sources.len(), 2);
        assert!(
            state.sources.iter().all(|s| s.citations == 1),
            "both fixture sources cited: {state:?}"
        );
        assert_eq!(control_spec("Sources").0, "Sources panel");
    }

    /// Batch 26 sources/bibliography through real GPUI
    /// dispatch: toolbar Sources (typing stays in the
    /// author field, Tab to title, Enter adds), Cite
    /// inserts at the caret, style switch refreshes,
    /// Insert/Update bibliography, Edit loads the form,
    /// a cited Remove refuses, and a stale-pin click
    /// refuses and changes nothing.
    #[gpui::test]
    fn gpui_dispatch_sources_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Sources");
        assert!(
            cx.debug_bounds("sources-save").is_some(),
            "sources panel open"
        );
        assert!(
            cx.debug_bounds("sources-style-0").is_some(),
            "style choices rendered"
        );
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("Rivera, Alex");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("Shared Spaces");
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("2021");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Source added (riv21)"),
            "add status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            cx.debug_bounds("sources-cite-0").is_some(),
            "source row rendered"
        );

        // Cite at the caret, then insert the bibliography
        // at the document end and update it.
        click(cx, "sources-cite-0");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Citation inserted: (rivera, 2021)"),
            "cite status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        view.update(cx, |shell, cx| {
            // Re-pin at the document end through a fresh
            // panel, as a user clicking the page would.
            shell.links_panel = None;
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Sources");
        click(cx, "sources-bib-insert");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Bibliography inserted (1 cited source)"),
            "insert status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "sources-bib-update");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Bibliography updated"),
            "update status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // Style switch to MLA (index 9) refreshes the
        // citation; Edit loads the form; removing the
        // cited source refuses in the status.
        click(cx, "sources-style-9");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Citation style: MLA"),
            "style status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "sources-edit-0");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Editing source riv21"),
            "edit status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.read_with(cx, |shell, _| {
                shell
                    .links_panel
                    .as_ref()
                    .map(|panel| panel.src_title.text.clone())
                    .unwrap_or_default()
            }),
            "sharedspaces",
            "edit loads the title into the form"
        );
        click(cx, "sources-remove-0");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("cited"),
            "cited remove refuses: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // Stale pin: caret moves while the panel is
        // open, an update click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docStart", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "sources-bib-update");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel update changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Sources");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the sources panel closed"
        );
    }

    #[test]
    fn batch27_fixture_arms_authorities_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, false, false, true, false, false, false,
            false,
        )
        .expect("batch27 fixture");
        assert!(fixture.batch27);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.authorities_state();
        assert_eq!(state.present, 1, "fixture table stands: {state:?}");
        assert_eq!(state.marked, 2, "both fixture citations marked: {state:?}");
        assert_eq!(state.entries.len(), 2);
        assert_eq!(
            doc.selected_text(),
            "Smith v. Jones",
            "entry prefill selection"
        );
        assert_eq!(control_spec("Authorities").0, "Table of authorities panel");
        assert_eq!(control_spec("Authorities").2, Some("Alt+Shift+I"));
    }

    /// Batch 27 table of authorities through real GPUI
    /// dispatch: Alt+Shift+I opens it over the selection
    /// (entry prefilled, typing stays in the field,
    /// Enter marks), Insert table lists the mark, a
    /// second mark says Update is needed, Update lists
    /// it, and a stale-pin click refuses and changes
    /// nothing.
    #[gpui::test]
    fn gpui_dispatch_authorities_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("Smith v. Jones, 123 U.S. 456, held it. ")
                .unwrap();
            doc.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Authorities");
        assert!(
            cx.debug_bounds("authorities-mark").is_some(),
            "toolbar opens the authorities panel"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_keystrokes("alt-shift-i");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("authorities-mark").is_some(),
            "alt-shift-i opens the authorities panel"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| {
                shell
                    .links_panel
                    .as_ref()
                    .map(|panel| panel.text.text.clone())
                    .unwrap_or_default()
            }),
            "Smith v. Jones",
            "entry prefilled from the selection"
        );
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("123");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Citation marked: Smith v. Jones123"),
            "mark status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // Insert the table at the document end through a
        // fresh panel, as a user clicking the page would.
        view.update(cx, |shell, cx| {
            shell.links_panel = None;
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Authorities");
        click(cx, "authorities-insert");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Table of authorities inserted (1 marked citation)"),
            "insert status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.update(cx, |shell, _| shell
                .doc
                .borrow()
                .authorities_state()
                .present),
            1
        );

        // A second mark beside the standing table says
        // Update is needed; Update then lists it.
        view.update(cx, |shell, cx| {
            shell.links_panel = None;
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.set_paragraph_selection_bytes(0, "Smith v. Jones".len());
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Authorities");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("doe");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Citation marked: doe — Update table to list it"),
            "second mark status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "authorities-update");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Table of authorities updated"),
            "update status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // Stale pin: caret moves while the panel is
        // open, an update click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "authorities-update");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel update changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Authorities");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the authorities panel closed"
        );
    }

    #[test]
    fn batch28_fixture_arms_equations_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, false, false, false, true, false, false,
            false,
        )
        .expect("batch28 fixture");
        assert!(fixture.batch28);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.equation_state();
        assert_eq!((state.total, state.display), (2, 1), "fixture: {state:?}");
        let at = state.at_caret.expect("fixture equation at the caret");
        assert!(at.display && at.numbered, "numbered display: {at:?}");
        assert_eq!(control_spec("Equation").0, "Equations panel");
        assert_eq!(control_spec("Equation").2, Some("Alt+="));
    }

    /// Batch 28 equations through real GPUI dispatch:
    /// Alt+= opens it over the selection (field
    /// prefilled, typing stays in the field, Enter
    /// inserts replacing the selection), the at-caret
    /// actions toggle display/number/convert, a
    /// built-in inserts, and a stale-pin click refuses
    /// and changes nothing.
    #[gpui::test]
    fn gpui_dispatch_equations_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("Energy x+1 here. ").unwrap();
            doc.set_paragraph_selection_bytes(7, 10);
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Equation");
        assert!(
            cx.debug_bounds("equations-insert").is_some(),
            "toolbar opens the equations panel"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_keystrokes("alt-=");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("equations-insert").is_some(),
            "alt-= opens the equations panel"
        );
        assert_eq!(
            view.read_with(cx, |shell, _| {
                shell
                    .links_panel
                    .as_ref()
                    .map(|panel| panel.text.text.clone())
                    .unwrap_or_default()
            }),
            "x+1",
            "field prefilled from the selection"
        );
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("2");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        // Field now reads x+12; Enter inserts it,
        // replacing the selection.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Equation inserted:"),
            "insert status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow().equation_state().total),
            1
        );

        // At-caret actions on the inserted equation.
        click(cx, "equations-toggle-display");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Equation now display:"),
            "display status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "equations-number");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Equation numbered:"),
            "number status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "equations-convert");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Equation now in linear form:"),
            "convert status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "equations-convert");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Equation now in built-up form:"),
            "convert back status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // A built-in inserts at the caret.
        click(cx, "equations-builtin-euler");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Equation inserted: Euler's identity"),
            "builtin status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.update(cx, |shell, _| shell.doc.borrow().equation_state().total),
            2
        );

        // Stale pin: caret moves while the panel is
        // open, an insert click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "equations-insert");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel insert changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Equation");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the equations panel closed"
        );
    }
    #[test]
    fn batch29_fixture_arms_mail_merge_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, false, false, false, false, true, false,
            false,
        )
        .expect("batch29 fixture");
        assert!(fixture.batch29);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.mail_merge_state();
        assert_eq!(state.kind, Some(MailMergeKind::Letters), "{state:?}");
        assert_eq!((state.records, state.record), (2, 1), "{state:?}");
        assert!(state.preview, "fixture previews record 1: {state:?}");
        assert_eq!(state.doc_fields, ["City", "FirstName"], "{state:?}");
        assert!(state.unknown_fields.is_empty(), "{state:?}");
        assert!(
            doc.paragraph_text().contains("Dear Ada Lovelace,"),
            "greeting previewed: {:?}",
            doc.paragraph_text()
        );
        assert!(
            doc.paragraph_text().contains("Welcome to London, Ada."),
            "fields previewed: {:?}",
            doc.paragraph_text()
        );
        assert_eq!(control_spec("Merge").0, "Mail merge panel");
        assert_eq!(control_spec("Merge").2, None);
    }

    /// Batch 29 mail merge through real GPUI dispatch:
    /// toolbar opens it, typing stays in the field and
    /// Enter inserts the named field, kind and
    /// recipients land through the dialog landing
    /// spots (sheet choice included), a field row
    /// inserts, preview and record navigation show
    /// values, find jumps, finish writes the merged
    /// file, and a stale-pin click refuses.
    #[gpui::test]
    fn gpui_dispatch_mail_merge_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let dir = std::env::temp_dir().join(format!("wc-gpui-mail-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("people.csv");
        std::fs::write(&csv, "Name,City\nAda,London\nGrace,Paris\n").unwrap();

        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("Dear ").unwrap();
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Merge");
        assert!(
            cx.debug_bounds("merge-insert-field").is_some(),
            "toolbar opens the mail merge panel"
        );
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("c i t y");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Merge field inserted: «city»"),
            "insert status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        click(cx, "merge-kind-letters");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Mail merge: Letters"),
            "kind status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        // The recipients dialog landing spot, with the
        // pin the dialog captured.
        view.update(cx, |shell, cx| {
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.merge_recipients_path(&csv, None, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Recipients selected: 2 records, fields Name, City"),
            "recipients status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        // A pending sheet choice loads through its row.
        view.update(cx, |shell, cx| {
            if let Some(panel) = &mut shell.links_panel {
                panel.merge_pending = Some(csv.clone());
                panel.merge_sheets = vec!["People".to_string()];
            }
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "merge-sheet-0");
        // The pending file here is CSV, so the engine
        // loads it without a sheet name to claim; a
        // workbook sheet load names its sheet in the
        // status through the same landing.
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Recipients selected: 2 records"),
            "sheet status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| {
                shell
                    .links_panel
                    .as_ref()
                    .is_some_and(|panel| panel.merge_pending.is_none())
            }),
            "sheet choice cleared after load"
        );

        click(cx, "merge-field-row-0");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Merge field inserted: «Name»"),
            "field row status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "merge-check");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Check: no errors"),
            "check status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "merge-preview");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Previewing record 1 of 2"),
            "preview status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
                .contains("Dear LondonAda"),
            "record 1 values stand: {:?}",
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
        );
        click(cx, "merge-next");
        assert!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
                .contains("Dear ParisGrace"),
            "record 2 values stand: {:?}",
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text())
        );
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("L o n d o n");
        cx.run_until_parked();
        click(cx, "merge-find");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("previewing record 1 of 2"),
            "find status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // The finish dialog landing spot writes the
        // merged file; the template stands.
        let merged = dir.join("merged.docx");
        view.update(cx, |shell, cx| {
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            shell.merge_finish_path(&merged, false, &pin);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Merged 2 records to"),
            "finish status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(merged.exists(), "merged file written");

        // Stale pin: caret moves while the panel is
        // open, an insert click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "merge-insert-field");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel insert changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Merge");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the mail merge panel closed"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn batch30_fixture_arms_print_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, false, false, false, false, false, true,
            false,
        )
        .expect("batch30 fixture");
        assert!(fixture.batch30);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.print_state();
        assert!(state.pages >= 3, "fixture pages: {state:?}");
        assert!(state.print_markup, "fixture markup on: {state:?}");
        assert_eq!(control_spec("Print").0, "Print panel");
        assert_eq!(control_spec("Print").2, Some("Ctrl+P"));
    }

    /// Batch 30 print through real GPUI dispatch:
    /// toolbar opens it, range/parity/copies/sheet/
    /// paper/markup clicks land in the settings,
    /// typing stays in the custom-pages field, the
    /// dialog landing spot writes the PDF, and a
    /// stale-pin click refuses.
    #[gpui::test]
    fn gpui_dispatch_print_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        let dir = std::env::temp_dir().join(format!("wc-gpui-print-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        click(cx, "toolbar-Print");
        assert!(
            cx.debug_bounds("print-to-pdf").is_some(),
            "toolbar opens the print panel"
        );
        click(cx, "print-range-custom");
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("1");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        click(cx, "print-parity-odd");
        click(cx, "print-copies-plus");
        click(cx, "print-collate");
        click(cx, "print-sheet-two");
        click(cx, "print-paper");
        let settings = view.read_with(cx, |shell, _| {
            shell
                .links_panel
                .as_ref()
                .map(|panel| (panel.print_settings.clone(), panel.text.text.clone()))
        });
        let (settings, pages) = settings.expect("print panel open");
        assert_eq!(settings.range, PrintRange::Custom);
        assert_eq!(pages, "1");
        assert_eq!(settings.parity, PrintParity::Odd);
        assert_eq!(settings.copies, 2);
        assert!(!settings.collate);
        assert_eq!(settings.pages_per_sheet, PagesPerSheet::Two);
        assert_eq!(settings.paper.as_deref(), Some("Letter"));

        click(cx, "print-markup");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Print Markup on"),
            "markup status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // The dialog landing spot writes the PDF with
        // the settings as they stood at the click.
        let pdf = dir.join("job.pdf");
        view.update(cx, |shell, cx| {
            let pin = ImagePickerPin::capture(&shell.doc.borrow());
            let mut settings = shell
                .links_panel
                .as_ref()
                .map(|panel| panel.print_settings.clone())
                .unwrap_or_default();
            settings.pages = "1".to_string();
            shell.print_path(&pdf, &pin, &settings);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Printed 1 page × 2 copies to"),
            "print status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));

        // Stale pin: caret moves while the panel is
        // open, a settings click refuses.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "print-copies-plus");
        assert_eq!(
            view.read_with(cx, |shell, _| {
                shell
                    .links_panel
                    .as_ref()
                    .map(|panel| panel.print_settings.copies)
            }),
            Some(2),
            "stale panel settings click changes nothing"
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Print");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the print panel closed"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn batch31_fixture_arms_fields_panel() {
        let fixture = demo_fixture(
            false, true, false, false, false, false, false, false, false, false, false, false,
            false, false, false, false, false, false, false, false, false, false, false, false,
            true,
        )
        .expect("batch31 fixture");
        assert!(fixture.batch31);
        let mut doc = DocumentView::sample();
        apply_demo_fixture(&mut doc, fixture);
        let state = doc.fields_state();
        assert_eq!(state.body_fields, 3, "fixture fields: {state:?}");
        assert_eq!(state.selected.len(), 1, "author selected: {state:?}");
        assert_eq!(state.selected[0].instr, "AUTHOR");
        assert_eq!(control_spec("Fields").0, "Fields panel");
        assert_eq!(control_spec("Fields").2, Some("Ctrl+F9"));
    }

    /// Batch 31 fields through real GPUI dispatch:
    /// toolbar opens it, insert/walk/lock/code-view
    /// clicks land, typing stays in the code field,
    /// Enter re-codes the selected field, and a
    /// stale-pin click refuses.
    #[gpui::test]
    fn gpui_dispatch_fields_panel(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Shell::new(DocumentView::sample(), None, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} painted"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };

        view.update(cx, |shell, cx| {
            let mut doc = shell.doc.borrow_mut();
            doc.nav("caret.docStart", false).unwrap();
            doc.insert_text("By  page ").unwrap();
            doc.set_paragraph_selection_bytes(3, 3);
            drop(doc);
            cx.notify();
        });
        cx.run_until_parked();
        click(cx, "toolbar-Fields");
        assert!(
            cx.debug_bounds("fields-insert-page").is_some(),
            "toolbar opens the fields panel"
        );
        click(cx, "fields-insert-author");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Inserted { AUTHOR } field"),
            "insert status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert_eq!(
            view.read_with(cx, |shell, _| {
                shell
                    .links_panel
                    .as_ref()
                    .map(|panel| panel.text.text.clone())
                    .unwrap_or_default()
            }),
            "AUTHOR",
            "code field prefilled from the inserted field"
        );

        // Typing edits the code field, never the
        // document; Enter re-codes the selected field.
        let para_before = view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("T I T L E");
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().paragraph_text()),
            para_before,
            "panel typing never leaks into the document"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Field code set to { TITLE }"),
            "set-code status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        click(cx, "fields-lock");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Locked 1 field"),
            "lock status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "fields-codes");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Field codes shown"),
            "codes status: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        click(cx, "fields-codes");
        click(cx, "fields-next");
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("Next field: { TITLE }"),
            "walk wraps to the one field: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );

        // Stale pin: caret moves while the panel is
        // open, an insert click refuses and changes
        // nothing.
        view.update(cx, |shell, cx| {
            shell.doc.borrow_mut().nav("caret.docEnd", false).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let content = view.read_with(cx, |shell, _| shell.doc.borrow().content_revision());
        click(cx, "fields-insert-page");
        assert_eq!(
            view.read_with(cx, |shell, _| shell.doc.borrow().content_revision()),
            content,
            "stale panel insert changes nothing: {}",
            view.read_with(cx, |shell, _| shell.status.clone())
        );
        assert!(
            view.read_with(cx, |shell, _| shell.status.clone())
                .contains("changed since the panel opened"),
            "stale refusal is the status"
        );
        click(cx, "toolbar-Fields");
        assert!(
            view.read_with(cx, |shell, _| shell.links_panel.is_none()),
            "toolbar toggles the fields panel closed"
        );
    }
}

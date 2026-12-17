//! Document view (issue #9 shell backing, #10 editing): owns the
//! engine Session on the main thread, layout, FontBridge, and scene
//! cache. The GPUI shell never touches engine internals; it asks for
//! page scenes, hybrid-slot rasters, caret/selection geometry, and
//! runs engine commands through here.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use wordcraft_engine::doc::props::Align as EngineAlign;
use wordcraft_engine::doc::{Pos, StoryRef};
use wordcraft_engine::layout::DocLayout;
use wordcraft_engine::layout::display::{DisplayOptions, page_display};
use wordcraft_engine::render::{RenderOptions, render_page};
use wordcraft_engine::{Selection, Session, io, sample};

use crate::font_bridge::FontBridge;
use crate::page_scene::{PageScene, Rect, SceneCache, SceneCacheStats, SlotKind};

/// Toolbar format state from engine `format.state`
/// (selection, the word at a caret inside one, or the
/// pending format at a caret between words).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatState {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// Font color on the toolbar (batch 12): `Auto` is the
/// document's automatic text color, `Rgb` an explicit
/// `0xRRGGBB` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontColor {
    Auto,
    Rgb(u32),
}

/// Rich font state from engine `format.state` (batch 12):
/// the selection's families / size (points) / color. At a
/// collapsed caret this is the word the caret is inside, or
/// — between words, or in an empty paragraph — the pending
/// format the next typed text inherits; the two are not the
/// same claim (see [`DocumentView::set_font_family`]).
/// `family` is the Latin (and complex-script) slot
/// (`w:rFonts/@w:ascii`/`@w:hAnsi`/`@w:cs`), never the East
/// Asian slot: a mixed-script selection can have a uniform
/// Latin family and a different East Asian family at once,
/// and each is reported on its own. `family` / `size` /
/// `color` are `None` exactly when the selection is mixed
/// for them — the toolbar shows "Mixed" and no active
/// entry, never the first run's value dressed up as the
/// whole selection's.
///
/// `east_asian_family` is the East Asian slot
/// (`w:rFonts/@w:eastAsia`, engine `fontEastAsia`).
/// `east_asian_named` distinguishes a uniform named (or
/// theme-resolved) East Asian face from the engine's
/// fallback report: `Some(f)` with `east_asian_named ==
/// false` is an unresolved East Asian theme slot drawn in
/// the run's Latin family `f`, not a named East Asian
/// choice. `None` is the engine's null: the East Asian
/// slot is mixed across the selection *or* unset on it —
/// the engine does not distinguish those, so neither does
/// this state; the toolbar must not label it plain "Mixed".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontState {
    pub family: Option<String>,
    pub east_asian_family: Option<String>,
    pub east_asian_named: bool,
    pub size: Option<f32>,
    pub color: Option<FontColor>,
}

/// Proofing state for the toolbar (batch 17): whether
/// check-spelling-as-you-type is on (engine view flag —
/// squiggles in the layout), the selection's uniform
/// proofing language (`w:lang`, BCP 47; `None` when the
/// selection is mixed or carries no language, in which
/// case the engine proofs it as the document default),
/// and whether the selection is uniformly "do not check"
/// (`w:noProof`). Language/no-proof come from the same
/// engine `format.state` as B/I/U and the font state, so
/// the caret-in-a-word / pending-format targeting matches
/// every other toolbar control.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProofingState {
    pub enabled: bool,
    pub language: Option<String>,
    pub no_proof: bool,
}

/// Proofing languages the toolbar offers (batch 17):
/// exactly the engine's built-in dictionaries (embedded
/// SCOWL Englishes). Any other language needs a Hunspell
/// dictionary or a language pack, which this frontend
/// does not install yet — offering it here would mark a
/// selection with a language nothing can proof, silently
/// producing no squiggles. A document that already
/// carries another language still reports it through
/// [`ProofingState::language`]; it just has no menu entry
/// to re-apply.
pub const PROOFING_LANGUAGES: [(&str, &str); 4] = [
    ("en-US", "English (US)"),
    ("en-GB", "English (UK)"),
    ("en-AU", "English (Australia)"),
    ("en-CA", "English (Canada)"),
];

/// Kind of a proofing issue at the caret (batch 18):
/// spelling (red wave) or grammar (blue double). Only
/// spelling issues can be ignored / added to the
/// dictionary — a grammar issue's text may span words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofingIssueKind {
    Spelling,
    Grammar,
}

/// The proofing issue at the caret/selection (batch 18),
/// from engine `review.suggestions`: the flagged text,
/// its kind, the engine's message, up to six replacement
/// suggestions, and the language it was proofed in.
/// `None` from [`DocumentView::proofing_issue`] means the
/// caret is not on an issue — never an empty issue
/// dressed up as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofingIssue {
    pub text: String,
    pub kind: ProofingIssueKind,
    pub message: String,
    pub suggestions: Vec<String>,
    pub language: String,
}

/// The thesaurus entry for the word at the caret
/// (batch 37, engine `review.thesaurus`): `word` as
/// it stands in the document — its own casing, without
/// the quotes around it or the space after it — and
/// the synonyms the engine's small built-in list
/// offers for it, in the engine's order, each
/// dressed in the word's own casing (`Good` offers
/// `Fine`) so a button label is exactly the text
/// a click inserts. An empty
/// `synonyms` is the honest answer for a word the
/// built-in list does not carry, never a reason to
/// invent replacements; there is no online thesaurus
/// or translation service behind this panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThesaurusEntry {
    pub word: String,
    pub synonyms: Vec<String>,
}

/// Document theme state (batch 38, engine
/// `design.themes` / `design.theme`): `current` is
/// the theme name the document itself carries,
/// exactly as stored — an imported or custom name
/// (or a variant like `Craft (Subtle)`) stands as
/// it is and matches no button, never dressed up
/// as the nearest built-in theme. `themes` is the
/// engine's built-in list in its order; only an
/// exact name from it can be applied.
/// `heading_font` / `body_font` are the document's
/// theme fonts as they now stand, and `accent` is
/// its first theme accent colour (`0xRRGGBB`), or
/// `None` when the document records no accent
/// slot — never a colour invented for the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThemeState {
    pub current: String,
    pub themes: Vec<String>,
    pub heading_font: String,
    pub body_font: String,
    pub accent: Option<u32>,
    /// One choice per built-in theme (batch 50):
    /// the heading/body font pair and first accent
    /// colour the engine's own theme table carries
    /// for that name, cross-checked against the
    /// `design.themes` list as it stands — the
    /// Colours and Fonts rows offer exactly these,
    /// never a pair or colour invented here.
    pub choices: Vec<ThemeChoice>,
    /// The style sets the panel offers (batch 50,
    /// engine `design.styleSet`): id and label.
    /// The document records no standing style-set
    /// name, so no row is ever checked.
    pub style_sets: Vec<StyleSetChoice>,
}

/// One built-in theme's font pair and accent
/// (batch 50), as the engine's table states it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThemeChoice {
    pub name: String,
    pub heading_font: String,
    pub body_font: String,
    pub accent: u32,
}

/// One style set the panel offers (batch 50).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleSetChoice {
    pub id: String,
    pub label: String,
}

/// The engine's style sets (batch 50, the
/// `design.styleSet` parameter enum), id and
/// the label the panel shows.
const STYLE_SETS: &[(&str, &str)] = &[
    ("default", "Default"),
    ("basic", "Basic"),
    ("lines", "Lines"),
    ("shaded", "Shaded"),
    ("casual", "Casual"),
    ("centered", "Centered"),
    ("minimalist", "Minimalist"),
    ("title", "Title"),
];

/// One style as the Organizer lists it (batch 39,
/// engine `styles.organizer`): the engine's own id,
/// name, kind (`paragraph` / `character` / `table` /
/// `numbering`), and whether it is built in. Rows
/// carry the whole record, never an index, so a
/// click can be re-verified against the list as it
/// stands when it lands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrganizerStyle {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub built_in: bool,
}

/// Templates state for the panel (batch 39, engine
/// `tools.templates` + `styles.organizer`):
/// `attached` is the template reference the
/// document itself carries, exactly as stored
/// (`None` when it carries none — never a path
/// invented for the panel), `link_styles` is its
/// "automatically update document styles" flag as
/// stored, and `document_styles` is this
/// document's styles in the engine's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateState {
    pub attached: Option<String>,
    pub link_styles: bool,
    pub document_styles: Vec<OrganizerStyle>,
}

/// Another file's styles for the Organizer
/// (batch 39): the path exactly as asked for, the
/// styles the engine read from that file in its
/// order, and the exact bytes they were read
/// from. The snapshot stands with the listing so
/// a copy copies the styles as shown, from the
/// same bytes — the file is never re-read at the
/// click, so a file changed (or deleted) since
/// listing cannot slip a different definition
/// under a shown row; listing again is how a
/// changed file is picked up. Listing changes
/// nothing in this document.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct OrganizerFile {
    pub path: String,
    pub styles: Vec<OrganizerStyle>,
    snapshot: Arc<Vec<u8>>,
}

impl std::fmt::Debug for OrganizerFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrganizerFile")
            .field("path", &self.path)
            .field("styles", &self.styles)
            .field("snapshot", &format_args!("{} bytes", self.snapshot.len()))
            .finish()
    }
}

/// What a style copy did (batch 39, engine
/// `styles.copyFrom` / `tools.updateStyles`), by
/// style name as the engine reports it: styles
/// added, same-name styles replaced, and styles
/// skipped because this document's style of that
/// name is of another kind. Bases and linked
/// halves the copy brought along stand in
/// `added` too — the lists are the engine's,
/// never a count dressed up as the whole story.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleCopyReport {
    pub added: Vec<String>,
    pub replaced: Vec<String>,
    pub skipped: Vec<String>,
}

/// What a style delete did (batch 39, engine
/// `styles.delete`): the style ids removed (a
/// linked partner goes with its style) and how
/// many paragraphs / runs were restyled to the
/// deleted style's base (or no style).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleDeleteReport {
    pub deleted: Vec<String>,
    pub restyled: u64,
}

/// Which building-block gallery the panel shows
/// (batch 40, engine `insert.quickParts` /
/// `insert.autoText`): Quick Parts or AutoText.
/// The document keeps each in its own gallery in
/// its glossary; this session's blocks are one
/// store the engine looks in first for either
/// gallery, so a session block stands in both
/// listings — the panel says so rather than
/// pretending the session keeps two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildingBlockGallery {
    #[default]
    QuickParts,
    AutoText,
}

impl BuildingBlockGallery {
    /// The gallery's name as the panel shows it.
    pub fn label(self) -> &'static str {
        match self {
            BuildingBlockGallery::QuickParts => "Quick Parts",
            BuildingBlockGallery::AutoText => "AutoText",
        }
    }

    /// The engine command that saves, inserts,
    /// and deletes in this gallery.
    fn command(self) -> &'static str {
        match self {
            BuildingBlockGallery::QuickParts => "insert.quickParts",
            BuildingBlockGallery::AutoText => "insert.autoText",
        }
    }

    /// The glossary gallery value (`w:gallery`)
    /// this gallery's document entries carry.
    fn glossary_gallery(self) -> &'static str {
        match self {
            BuildingBlockGallery::QuickParts => "docParts",
            BuildingBlockGallery::AutoText => "autoTxt",
        }
    }
}

/// Where a building block stands (batch 40):
/// this session only (gone when the session
/// ends, in no file), or in this document's own
/// glossary (kept in its file, saved and
/// reopened with it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildingBlockWhere {
    #[default]
    Session,
    Document,
}

impl BuildingBlockWhere {
    /// The store's name as the panel shows it.
    pub fn label(self) -> &'static str {
        match self {
            BuildingBlockWhere::Session => "this session",
            BuildingBlockWhere::Document => "this document",
        }
    }
}

/// One building block as the panel lists it
/// (batch 40): its name exactly as stored, the
/// gallery it was listed under, where it
/// stands, and — for a document entry — the
/// category and description the document itself
/// carries (empty for a session block, which
/// carries neither; never a category invented
/// for the panel). Rows carry the whole record,
/// never an index, so a click can be
/// re-verified against the lists as they stand
/// when it lands. A name may stand twice in a
/// document gallery (an imported glossary can
/// carry duplicates): the rows stand as listed,
/// and only the first entry of a duplicated
/// name may act — the engine targets by name,
/// so a later duplicate (or one identical to
/// another row) refuses rather than silently
/// inserting or deleting the first instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildingBlockRow {
    pub name: String,
    pub gallery: BuildingBlockGallery,
    pub where_: BuildingBlockWhere,
    pub category: String,
    pub description: String,
}

/// Building blocks for the panel (batch 40):
/// this session's blocks in the engine's own
/// (sorted) order and this document's entries
/// in the chosen gallery in file order, plus
/// whether a selection stands to save. Read
/// from the engine's own stores — the session
/// map and the document glossary — because the
/// engine's listing command is a mutating
/// command: running it to read would checkpoint
/// and a protected document would refuse the
/// read, while reading here mutates nothing
/// and a read-only document still lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildingBlocksState {
    pub gallery: BuildingBlockGallery,
    pub session: Vec<BuildingBlockRow>,
    pub document: Vec<BuildingBlockRow>,
    pub has_selection: bool,
}

/// What a building-block save did (batch 40):
/// the name as stored (trimmed), the gallery
/// and store it landed in, and whether it
/// replaced a block of that name already
/// standing there — saving over a name replaces
/// its content, and the status says so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildingBlockSaveReport {
    pub name: String,
    pub gallery: BuildingBlockGallery,
    pub where_: BuildingBlockWhere,
    pub replaced: bool,
}

/// What a building-block delete did (batch 40):
/// the name and store removed from, and how
/// many entries of that name still stand in
/// this document's gallery afterwards — a
/// duplicate the delete did not take, or the
/// document entry a deleted session block was
/// shadowing. Zero is the ordinary case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildingBlockDeleteReport {
    pub name: String,
    pub gallery: BuildingBlockGallery,
    pub where_: BuildingBlockWhere,
    pub remaining_in_document: usize,
}

/// One AutoCorrect option the panel toggles
/// (batch 41, engine `tools.autocorrect`):
/// every boolean the engine command takes, in
/// the command's own order. The panel groups
/// them; the bridge names each by its engine
/// key, so a toggle runs the engine command
/// for exactly the option shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AutoCorrectOption {
    Enabled,
    ReplaceText,
    TwoInitialCaps,
    CapSentences,
    CapCells,
    CapDays,
    CapsLock,
    SmartQuotes,
    Fractions,
    Ordinals,
    BoldItalic,
    Dashes,
    Links,
    Bullets,
    Numbering,
    BorderLines,
    TabIndent,
    HeadingStyles,
    DoubleSpacePeriod,
    AutoAddFirstLetter,
    AutoAddInitialCaps,
}

impl AutoCorrectOption {
    /// Every option, in the engine command's
    /// own order.
    pub const ALL: [AutoCorrectOption; 21] = [
        AutoCorrectOption::Enabled,
        AutoCorrectOption::ReplaceText,
        AutoCorrectOption::TwoInitialCaps,
        AutoCorrectOption::CapSentences,
        AutoCorrectOption::CapCells,
        AutoCorrectOption::CapDays,
        AutoCorrectOption::CapsLock,
        AutoCorrectOption::SmartQuotes,
        AutoCorrectOption::Fractions,
        AutoCorrectOption::Ordinals,
        AutoCorrectOption::BoldItalic,
        AutoCorrectOption::Dashes,
        AutoCorrectOption::Links,
        AutoCorrectOption::Bullets,
        AutoCorrectOption::Numbering,
        AutoCorrectOption::BorderLines,
        AutoCorrectOption::TabIndent,
        AutoCorrectOption::HeadingStyles,
        AutoCorrectOption::DoubleSpacePeriod,
        AutoCorrectOption::AutoAddFirstLetter,
        AutoCorrectOption::AutoAddInitialCaps,
    ];

    /// The option's name as the panel shows it.
    pub fn label(self) -> &'static str {
        match self {
            AutoCorrectOption::Enabled => "AutoCorrect on",
            AutoCorrectOption::ReplaceText => "Replace text as you type",
            AutoCorrectOption::TwoInitialCaps => "Correct TWo INitial CApitals",
            AutoCorrectOption::CapSentences => "Capitalize first letter of sentences",
            AutoCorrectOption::CapCells => "Capitalize first letter of table cells",
            AutoCorrectOption::CapDays => "Capitalize names of days",
            AutoCorrectOption::CapsLock => "Correct accidental cAPS LOCK",
            AutoCorrectOption::SmartQuotes => "Smart quotes",
            AutoCorrectOption::Fractions => "Fractions (1/2 → ½)",
            AutoCorrectOption::Ordinals => "Ordinals (1st) superscript",
            AutoCorrectOption::BoldItalic => "*Bold* and _italic_ formatting",
            AutoCorrectOption::Dashes => "Hyphens (--) to dashes",
            AutoCorrectOption::Links => "Internet addresses to hyperlinks",
            AutoCorrectOption::Bullets => "Automatic bulleted lists",
            AutoCorrectOption::Numbering => "Automatic numbered lists",
            AutoCorrectOption::BorderLines => "Border lines",
            AutoCorrectOption::TabIndent => "Tab / Backspace set indents",
            AutoCorrectOption::HeadingStyles => "Built-in Heading styles",
            AutoCorrectOption::DoubleSpacePeriod => "Double-space adds a period",
            AutoCorrectOption::AutoAddFirstLetter => "Auto-add first-letter exceptions",
            AutoCorrectOption::AutoAddInitialCaps => "Auto-add INitial CAps exceptions",
        }
    }

    /// The engine command's parameter key.
    pub fn key(self) -> &'static str {
        match self {
            AutoCorrectOption::Enabled => "enabled",
            AutoCorrectOption::ReplaceText => "replaceText",
            AutoCorrectOption::TwoInitialCaps => "twoInitialCaps",
            AutoCorrectOption::CapSentences => "capSentences",
            AutoCorrectOption::CapCells => "capCells",
            AutoCorrectOption::CapDays => "capDays",
            AutoCorrectOption::CapsLock => "capsLock",
            AutoCorrectOption::SmartQuotes => "smartQuotes",
            AutoCorrectOption::Fractions => "fractions",
            AutoCorrectOption::Ordinals => "ordinals",
            AutoCorrectOption::BoldItalic => "boldItalic",
            AutoCorrectOption::Dashes => "dashes",
            AutoCorrectOption::Links => "links",
            AutoCorrectOption::Bullets => "bullets",
            AutoCorrectOption::Numbering => "numbering",
            AutoCorrectOption::BorderLines => "borderLines",
            AutoCorrectOption::TabIndent => "tabIndent",
            AutoCorrectOption::HeadingStyles => "headingStyles",
            AutoCorrectOption::DoubleSpacePeriod => "doubleSpacePeriod",
            AutoCorrectOption::AutoAddFirstLetter => "autoAddFirstLetter",
            AutoCorrectOption::AutoAddInitialCaps => "autoAddInitialCaps",
        }
    }
}

/// One AutoCorrect replacement as the panel
/// lists it (batch 41): the text replaced, the
/// text it becomes, and whether the entry is
/// built in or the user's own — a user entry
/// of a built-in's `from` stands instead of
/// the built-in, flagged as the user's. Rows
/// carry the whole record, never an index, so
/// a Delete click can be re-verified against
/// the list as it stands when it lands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCorrectEntryRow {
    pub from: String,
    pub to: String,
    pub built_in: bool,
}

/// Which AutoCorrect exception list a row
/// stands in (batch 41): first-letter
/// exceptions (abbreviations after which a
/// sentence does not end, so the next word is
/// not capitalised) or INitial CAps
/// exceptions (words that keep two initial
/// capitals, like "IDs").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoCorrectExceptionKind {
    #[default]
    FirstLetter,
    InitialCaps,
}

impl AutoCorrectExceptionKind {
    /// The list's name as the panel shows it.
    pub fn label(self) -> &'static str {
        match self {
            AutoCorrectExceptionKind::FirstLetter => "first-letter exceptions",
            AutoCorrectExceptionKind::InitialCaps => "INitial CAps exceptions",
        }
    }
}

/// One AutoCorrect exception as the panel
/// lists it (batch 41): its list, the word
/// exactly as stored, and whether it is built
/// in or the user's own. A built-in
/// first-letter exception can be deleted (and
/// re-added); a built-in INitial CAps
/// exception cannot — the engine keeps no
/// removed list for it — so the panel offers
/// no Delete there and the bridge refuses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCorrectExceptionRow {
    pub kind: AutoCorrectExceptionKind,
    pub word: String,
    pub built_in: bool,
}

/// AutoCorrect options for the panel (batch
/// 41): every option's state, the replacement
/// list in the engine's sorted order, and both
/// exception lists. Read from the session's
/// own preferences — the engine keeps them
/// per user in the session, and the host
/// persists the whole record between runs
/// (batch 42; see [`Preferences`]). They
/// stand in no document.
/// Reading mutates nothing: no revision bump,
/// no dirty flag, no undo step, and a
/// protected document still lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCorrectState {
    pub options: Vec<(AutoCorrectOption, bool)>,
    pub entries: Vec<AutoCorrectEntryRow>,
    pub exceptions: Vec<AutoCorrectExceptionRow>,
    pub initial_caps_exceptions: Vec<AutoCorrectExceptionRow>,
}

impl AutoCorrectState {
    /// Whether `option` stands on.
    pub fn is_on(&self, option: AutoCorrectOption) -> bool {
        self.options
            .iter()
            .find(|(standing, _)| *standing == option)
            .is_some_and(|(_, on)| *on)
    }

    /// How many entries are the user's own —
    /// the count the engine's entry limit
    /// bounds.
    pub fn user_entries(&self) -> usize {
        self.entries.iter().filter(|row| !row.built_in).count()
    }
}

/// One proofing / editing option the
/// Options panel toggles (batch 44, engine
/// `file.options`): exactly the boolean
/// preferences with a live consumer in this
/// frontend — check spelling and grammar
/// marking and the spelling skips feed the
/// layout's proofing, typing-replaces and
/// overtype feed the engine's typing path,
/// and the Insert key switch is honoured by
/// the shell's key handling. The view and
/// regional preferences with a live
/// consumer joined in batch 45 (paper
/// colour, text smoothing, formatting
/// marks, measurement units, region);
/// preferences still without one here
/// (detect language, Read Mode page
/// colour) stand unexposed rather than as
/// dead toggles; see `docs/OPTIONS.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionsToggle {
    CheckSpelling,
    MarkGrammar,
    IgnoreUppercase,
    IgnoreNumbers,
    IgnoreInternet,
    TypingReplacesSelection,
    Overtype,
    InsertKeyOvertype,
}

impl OptionsToggle {
    /// Every toggle, proofing first, then
    /// editing — the panel's section order.
    pub const ALL: [OptionsToggle; 8] = [
        OptionsToggle::CheckSpelling,
        OptionsToggle::MarkGrammar,
        OptionsToggle::IgnoreUppercase,
        OptionsToggle::IgnoreNumbers,
        OptionsToggle::IgnoreInternet,
        OptionsToggle::TypingReplacesSelection,
        OptionsToggle::Overtype,
        OptionsToggle::InsertKeyOvertype,
    ];

    /// The proofing section's toggles.
    pub const PROOFING: [OptionsToggle; 5] = [
        OptionsToggle::CheckSpelling,
        OptionsToggle::MarkGrammar,
        OptionsToggle::IgnoreUppercase,
        OptionsToggle::IgnoreNumbers,
        OptionsToggle::IgnoreInternet,
    ];

    /// The editing section's toggles.
    pub const EDITING: [OptionsToggle; 3] = [
        OptionsToggle::TypingReplacesSelection,
        OptionsToggle::Overtype,
        OptionsToggle::InsertKeyOvertype,
    ];

    /// The toggle's name as the panel shows
    /// it, in Word's words where Word has
    /// them.
    pub fn label(self) -> &'static str {
        match self {
            OptionsToggle::CheckSpelling => "Check spelling as you type",
            OptionsToggle::MarkGrammar => "Mark grammar errors as you type",
            OptionsToggle::IgnoreUppercase => "Ignore words in UPPERCASE",
            OptionsToggle::IgnoreNumbers => "Ignore words that contain numbers",
            OptionsToggle::IgnoreInternet => "Ignore Internet and file addresses",
            OptionsToggle::TypingReplacesSelection => "Typing replaces selected text",
            OptionsToggle::Overtype => "Overtype mode",
            OptionsToggle::InsertKeyOvertype => "Use the Insert key to switch overtype on and off",
        }
    }

    /// The engine command's parameter key.
    pub fn key(self) -> &'static str {
        match self {
            OptionsToggle::CheckSpelling => "checkSpelling",
            OptionsToggle::MarkGrammar => "markGrammar",
            OptionsToggle::IgnoreUppercase => "ignoreUppercase",
            OptionsToggle::IgnoreNumbers => "ignoreNumbers",
            OptionsToggle::IgnoreInternet => "ignoreInternet",
            OptionsToggle::TypingReplacesSelection => "typingReplacesSelection",
            OptionsToggle::Overtype => "overtype",
            OptionsToggle::InsertKeyOvertype => "insertKeyOvertype",
        }
    }
}

/// Screen paper colour (batch 45, engine
/// `view.paperColor`): the tint painted
/// under pages without a document
/// background of their own. Screen only —
/// never in the document, a print, or an
/// export; a document background still
/// paints over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PaperChoice {
    #[default]
    Document,
    Green,
    Cream,
    Gray,
}

impl PaperChoice {
    pub const ALL: [PaperChoice; 4] = [
        PaperChoice::Document,
        PaperChoice::Green,
        PaperChoice::Cream,
        PaperChoice::Gray,
    ];

    /// The engine's own label for the choice.
    pub fn label(self) -> &'static str {
        match self {
            PaperChoice::Document => "Document background",
            PaperChoice::Green => "Soft green",
            PaperChoice::Cream => "Warm cream",
            PaperChoice::Gray => "Soft gray",
        }
    }

    /// The engine command's value.
    pub fn key(self) -> &'static str {
        match self {
            PaperChoice::Document => "document",
            PaperChoice::Green => "green",
            PaperChoice::Cream => "cream",
            PaperChoice::Gray => "gray",
        }
    }

    fn engine(self) -> wordcraft_engine::cmd::view::PaperColor {
        use wordcraft_engine::cmd::view::PaperColor;
        match self {
            PaperChoice::Document => PaperColor::Document,
            PaperChoice::Green => PaperColor::Green,
            PaperChoice::Cream => PaperColor::Cream,
            PaperChoice::Gray => PaperColor::Gray,
        }
    }

    fn from_engine(color: wordcraft_engine::cmd::view::PaperColor) -> Self {
        use wordcraft_engine::cmd::view::PaperColor;
        match color {
            PaperColor::Document => PaperChoice::Document,
            PaperColor::Green => PaperChoice::Green,
            PaperColor::Cream => PaperChoice::Cream,
            PaperColor::Gray => PaperChoice::Gray,
        }
    }

    /// The paper as `0xRRGGBB`, the engine's
    /// own colour for the choice (white for
    /// the document background, whose own
    /// fill paints over it where it stands).
    pub fn rgb(self) -> u32 {
        let color = self.engine().color();
        (u32::from(color.0) << 16) | (u32::from(color.1) << 8) | u32::from(color.2)
    }
}

/// Screen text smoothing (batch 45, engine
/// `view.textSmoothing`): how glyph edges
/// are antialiased. The shell maps it onto
/// GPUI's text rendering mode one-to-one
/// (system, grayscale, subpixel); GPUI
/// applies that mode application-wide, so
/// the toolbar text follows the page text
/// — stated in the panel and docs rather
/// than dressed as page-only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SmoothingChoice {
    #[default]
    System,
    Grayscale,
    Subpixel,
}

impl SmoothingChoice {
    pub const ALL: [SmoothingChoice; 3] = [
        SmoothingChoice::System,
        SmoothingChoice::Grayscale,
        SmoothingChoice::Subpixel,
    ];

    /// The engine's own label for the choice.
    pub fn label(self) -> &'static str {
        match self {
            SmoothingChoice::System => "Use system setting",
            SmoothingChoice::Grayscale => "Grayscale",
            SmoothingChoice::Subpixel => "Subpixel (LCD)",
        }
    }

    /// The engine command's value.
    pub fn key(self) -> &'static str {
        match self {
            SmoothingChoice::System => "system",
            SmoothingChoice::Grayscale => "grayscale",
            SmoothingChoice::Subpixel => "subpixel",
        }
    }

    fn engine(self) -> wordcraft_engine::cmd::view::TextSmoothing {
        use wordcraft_engine::cmd::view::TextSmoothing;
        match self {
            SmoothingChoice::System => TextSmoothing::System,
            SmoothingChoice::Grayscale => TextSmoothing::Grayscale,
            SmoothingChoice::Subpixel => TextSmoothing::Subpixel,
        }
    }

    fn from_engine(smoothing: wordcraft_engine::cmd::view::TextSmoothing) -> Self {
        use wordcraft_engine::cmd::view::TextSmoothing;
        match smoothing {
            TextSmoothing::System => SmoothingChoice::System,
            TextSmoothing::Grayscale => SmoothingChoice::Grayscale,
            TextSmoothing::Subpixel => SmoothingChoice::Subpixel,
        }
    }
}

/// One formatting mark shown even while
/// Show/Hide ¶ stands off (batch 45,
/// engine `file.options` `marks`): the
/// painter draws the chosen marks on the
/// page, and hidden text joins the layout
/// while its mark stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkToggle {
    Tabs,
    Spaces,
    Paragraphs,
    Hidden,
}

impl MarkToggle {
    pub const ALL: [MarkToggle; 4] = [
        MarkToggle::Tabs,
        MarkToggle::Spaces,
        MarkToggle::Paragraphs,
        MarkToggle::Hidden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MarkToggle::Tabs => "Tab characters",
            MarkToggle::Spaces => "Spaces",
            MarkToggle::Paragraphs => "Paragraph marks",
            MarkToggle::Hidden => "Hidden text",
        }
    }

    /// The engine command's `marks` key.
    pub fn key(self) -> &'static str {
        match self {
            MarkToggle::Tabs => "tabs",
            MarkToggle::Spaces => "spaces",
            MarkToggle::Paragraphs => "paragraphs",
            MarkToggle::Hidden => "hidden",
        }
    }
}

/// One Track Changes option the Options
/// panel toggles (batch 46, engine
/// `review.trackingOptions`): exactly the
/// boolean markup preferences with a live
/// consumer in this frontend — comments
/// paint or clear their marks on the page
/// (and print in balloons under Print
/// Markup), insertions and deletions paint
/// as markup or stand plain (deletions
/// leaving the layout while it stands
/// off), formatting decides whether a
/// formatting revision draws its changed
/// line, and track formatting decides
/// whether formatting edits record while
/// tracking. The markup preferences
/// without a live consumer here — ink
/// and comment display — stand
/// unexposed rather than as dead toggles;
/// a restored record's values for them
/// still ride the record whole (see
/// `docs/OPTIONS.md`). The colours and
/// the move marks joined the panel in
/// batch 47: they paint through the same
/// display record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackingToggle {
    Comments,
    InsertionsDeletions,
    Formatting,
    TrackFormatting,
}

impl TrackingToggle {
    pub const ALL: [TrackingToggle; 4] = [
        TrackingToggle::Comments,
        TrackingToggle::InsertionsDeletions,
        TrackingToggle::Formatting,
        TrackingToggle::TrackFormatting,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TrackingToggle::Comments => "Comments",
            TrackingToggle::InsertionsDeletions => "Insertions and deletions",
            TrackingToggle::Formatting => "Formatting",
            TrackingToggle::TrackFormatting => "Record formatting changes",
        }
    }

    /// The engine command's parameter key.
    pub fn key(self) -> &'static str {
        match self {
            TrackingToggle::Comments => "comments",
            TrackingToggle::InsertionsDeletions => "insertionsDeletions",
            TrackingToggle::Formatting => "formatting",
            TrackingToggle::TrackFormatting => "trackFormatting",
        }
    }
}

/// How inserted text is marked (batch 46,
/// engine `review.trackingOptions`
/// `insertMark`): painted on the page and
/// in the raster slots through the display
/// options, in the insertions colour
/// standing (batch 47; by author unless a
/// colour is chosen). The same choices
/// mark moved-to text (`moveToMark`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InsertMarkChoice {
    #[default]
    Underline,
    DoubleUnderline,
    Bold,
    Italic,
    Strikethrough,
    ColorOnly,
    None,
}

impl InsertMarkChoice {
    pub const ALL: [InsertMarkChoice; 7] = [
        InsertMarkChoice::Underline,
        InsertMarkChoice::DoubleUnderline,
        InsertMarkChoice::Bold,
        InsertMarkChoice::Italic,
        InsertMarkChoice::Strikethrough,
        InsertMarkChoice::ColorOnly,
        InsertMarkChoice::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InsertMarkChoice::Underline => "Underline",
            InsertMarkChoice::DoubleUnderline => "Double underline",
            InsertMarkChoice::Bold => "Bold",
            InsertMarkChoice::Italic => "Italic",
            InsertMarkChoice::Strikethrough => "Strikethrough",
            InsertMarkChoice::ColorOnly => "Colour only",
            InsertMarkChoice::None => "None",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            InsertMarkChoice::Underline => "underline",
            InsertMarkChoice::DoubleUnderline => "doubleUnderline",
            InsertMarkChoice::Bold => "bold",
            InsertMarkChoice::Italic => "italic",
            InsertMarkChoice::Strikethrough => "strikethrough",
            InsertMarkChoice::ColorOnly => "colorOnly",
            InsertMarkChoice::None => "none",
        }
    }

    fn engine(self) -> wordcraft_engine::layout::display::InsertMark {
        use wordcraft_engine::layout::display::InsertMark;
        match self {
            InsertMarkChoice::Underline => InsertMark::Underline,
            InsertMarkChoice::DoubleUnderline => InsertMark::DoubleUnderline,
            InsertMarkChoice::Bold => InsertMark::Bold,
            InsertMarkChoice::Italic => InsertMark::Italic,
            InsertMarkChoice::Strikethrough => InsertMark::Strikethrough,
            InsertMarkChoice::ColorOnly => InsertMark::ColorOnly,
            InsertMarkChoice::None => InsertMark::None,
        }
    }

    fn from_engine(mark: wordcraft_engine::layout::display::InsertMark) -> Self {
        use wordcraft_engine::layout::display::InsertMark;
        match mark {
            InsertMark::Underline => InsertMarkChoice::Underline,
            InsertMark::DoubleUnderline => InsertMarkChoice::DoubleUnderline,
            InsertMark::Bold => InsertMarkChoice::Bold,
            InsertMark::Italic => InsertMarkChoice::Italic,
            InsertMark::Strikethrough => InsertMarkChoice::Strikethrough,
            InsertMark::ColorOnly => InsertMarkChoice::ColorOnly,
            InsertMark::None => InsertMarkChoice::None,
        }
    }
}

/// How deleted text is marked (batch 46,
/// engine `review.trackingOptions`
/// `deleteMark`): painted as the insert
/// mark is; `Hidden` also takes the
/// deleted text out of the layout, as
/// insertions-and-deletions off does. The
/// same choices mark moved-from text
/// (`moveFromMark`, batch 47), whose
/// `Hidden` likewise takes the
/// moved-away text out of the layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DeleteMarkChoice {
    #[default]
    Strikethrough,
    DoubleStrikethrough,
    Hidden,
    Caret,
    Hash,
    Underline,
    ColorOnly,
    None,
    Bold,
    Italic,
    DoubleUnderline,
}

impl DeleteMarkChoice {
    pub const ALL: [DeleteMarkChoice; 11] = [
        DeleteMarkChoice::Strikethrough,
        DeleteMarkChoice::DoubleStrikethrough,
        DeleteMarkChoice::Hidden,
        DeleteMarkChoice::Caret,
        DeleteMarkChoice::Hash,
        DeleteMarkChoice::Underline,
        DeleteMarkChoice::ColorOnly,
        DeleteMarkChoice::None,
        DeleteMarkChoice::Bold,
        DeleteMarkChoice::Italic,
        DeleteMarkChoice::DoubleUnderline,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DeleteMarkChoice::Strikethrough => "Strikethrough",
            DeleteMarkChoice::DoubleStrikethrough => "Double strikethrough",
            DeleteMarkChoice::Hidden => "Hidden",
            DeleteMarkChoice::Caret => "Caret (^)",
            DeleteMarkChoice::Hash => "Hash (#)",
            DeleteMarkChoice::Underline => "Underline",
            DeleteMarkChoice::ColorOnly => "Colour only",
            DeleteMarkChoice::None => "None",
            DeleteMarkChoice::Bold => "Bold",
            DeleteMarkChoice::Italic => "Italic",
            DeleteMarkChoice::DoubleUnderline => "Double underline",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            DeleteMarkChoice::Strikethrough => "strikethrough",
            DeleteMarkChoice::DoubleStrikethrough => "doubleStrikethrough",
            DeleteMarkChoice::Hidden => "hidden",
            DeleteMarkChoice::Caret => "caret",
            DeleteMarkChoice::Hash => "hash",
            DeleteMarkChoice::Underline => "underline",
            DeleteMarkChoice::ColorOnly => "colorOnly",
            DeleteMarkChoice::None => "none",
            DeleteMarkChoice::Bold => "bold",
            DeleteMarkChoice::Italic => "italic",
            DeleteMarkChoice::DoubleUnderline => "doubleUnderline",
        }
    }

    fn engine(self) -> wordcraft_engine::layout::display::DeleteMark {
        use wordcraft_engine::layout::display::DeleteMark;
        match self {
            DeleteMarkChoice::Strikethrough => DeleteMark::Strikethrough,
            DeleteMarkChoice::DoubleStrikethrough => DeleteMark::DoubleStrikethrough,
            DeleteMarkChoice::Hidden => DeleteMark::Hidden,
            DeleteMarkChoice::Caret => DeleteMark::Caret,
            DeleteMarkChoice::Hash => DeleteMark::Hash,
            DeleteMarkChoice::Underline => DeleteMark::Underline,
            DeleteMarkChoice::ColorOnly => DeleteMark::ColorOnly,
            DeleteMarkChoice::None => DeleteMark::None,
            DeleteMarkChoice::Bold => DeleteMark::Bold,
            DeleteMarkChoice::Italic => DeleteMark::Italic,
            DeleteMarkChoice::DoubleUnderline => DeleteMark::DoubleUnderline,
        }
    }

    fn from_engine(mark: wordcraft_engine::layout::display::DeleteMark) -> Self {
        use wordcraft_engine::layout::display::DeleteMark;
        match mark {
            DeleteMark::Strikethrough => DeleteMarkChoice::Strikethrough,
            DeleteMark::DoubleStrikethrough => DeleteMarkChoice::DoubleStrikethrough,
            DeleteMark::Hidden => DeleteMarkChoice::Hidden,
            DeleteMark::Caret => DeleteMarkChoice::Caret,
            DeleteMark::Hash => DeleteMarkChoice::Hash,
            DeleteMark::Underline => DeleteMarkChoice::Underline,
            DeleteMark::ColorOnly => DeleteMarkChoice::ColorOnly,
            DeleteMark::None => DeleteMarkChoice::None,
            DeleteMark::Bold => DeleteMarkChoice::Bold,
            DeleteMark::Italic => DeleteMarkChoice::Italic,
            DeleteMark::DoubleUnderline => DeleteMarkChoice::DoubleUnderline,
        }
    }
}

/// Where the changed-lines bar stands
/// (batch 46, engine
/// `review.trackingOptions`
/// `changedLines`): the bar beside lines
/// carrying a shown revision, painted on
/// the page through the display options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChangedLinesChoice {
    #[default]
    Outside,
    Left,
    Right,
    None,
}

impl ChangedLinesChoice {
    pub const ALL: [ChangedLinesChoice; 4] = [
        ChangedLinesChoice::Outside,
        ChangedLinesChoice::Left,
        ChangedLinesChoice::Right,
        ChangedLinesChoice::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChangedLinesChoice::Outside => "Outside border",
            ChangedLinesChoice::Left => "Left border",
            ChangedLinesChoice::Right => "Right border",
            ChangedLinesChoice::None => "None",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ChangedLinesChoice::Outside => "outside",
            ChangedLinesChoice::Left => "left",
            ChangedLinesChoice::Right => "right",
            ChangedLinesChoice::None => "none",
        }
    }

    fn engine(self) -> wordcraft_engine::layout::display::ChangeBar {
        use wordcraft_engine::layout::display::ChangeBar;
        match self {
            ChangedLinesChoice::Outside => ChangeBar::Outside,
            ChangedLinesChoice::Left => ChangeBar::Left,
            ChangedLinesChoice::Right => ChangeBar::Right,
            ChangedLinesChoice::None => ChangeBar::None,
        }
    }

    fn from_engine(bar: wordcraft_engine::layout::display::ChangeBar) -> Self {
        use wordcraft_engine::layout::display::ChangeBar;
        match bar {
            ChangeBar::Outside => ChangedLinesChoice::Outside,
            ChangeBar::Left => ChangedLinesChoice::Left,
            ChangeBar::Right => ChangedLinesChoice::Right,
            ChangeBar::None => ChangedLinesChoice::None,
        }
    }
}

/// One markup colour the Options panel
/// sets (batch 47, engine
/// `review.trackingOptions` `insertColor`
/// / `deleteColor` / `changedLinesColor`
/// / `moveFromColor` / `moveToColor`):
/// every colour paints on the page and in
/// the raster slots through the display
/// options' whole markup record (batch
/// 46), so each has a live consumer here.
/// `None` is the engine's automatic
/// standing — by author for the revision
/// colours, automatic (dark grey) for the
/// changed-lines bar. The panel offers a
/// curated preset row; a standing colour
/// outside the presets paints as its own
/// `#RRGGBB` row, never silently replaced
/// (as the region list does, batch 45).
/// There is no colour-picker field here
/// yet, and the panel says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkupColourTarget {
    Insertions,
    Deletions,
    ChangedLines,
    MoveFrom,
    MoveTo,
}

impl MarkupColourTarget {
    pub const ALL: [MarkupColourTarget; 5] = [
        MarkupColourTarget::Insertions,
        MarkupColourTarget::Deletions,
        MarkupColourTarget::ChangedLines,
        MarkupColourTarget::MoveFrom,
        MarkupColourTarget::MoveTo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MarkupColourTarget::Insertions => "Insertions colour",
            MarkupColourTarget::Deletions => "Deletions colour",
            MarkupColourTarget::ChangedLines => "Changed lines colour",
            MarkupColourTarget::MoveFrom => "Moved from colour",
            MarkupColourTarget::MoveTo => "Moved to colour",
        }
    }

    /// The engine command's parameter key.
    pub fn key(self) -> &'static str {
        match self {
            MarkupColourTarget::Insertions => "insertColor",
            MarkupColourTarget::Deletions => "deleteColor",
            MarkupColourTarget::ChangedLines => "changedLinesColor",
            MarkupColourTarget::MoveFrom => "moveFromColor",
            MarkupColourTarget::MoveTo => "moveToColor",
        }
    }

    /// What `None` stands as, in words.
    pub fn automatic_label(self) -> &'static str {
        match self {
            MarkupColourTarget::ChangedLines => "Automatic",
            _ => "By author",
        }
    }

    /// The engine command's value for
    /// `None`.
    fn automatic_key(self) -> &'static str {
        match self {
            MarkupColourTarget::ChangedLines => "auto",
            _ => "byAuthor",
        }
    }

    /// A standing colour in words: the
    /// automatic standing, a preset's name,
    /// or the colour itself as `#RRGGBB`.
    pub fn colour_label(self, colour: Option<u32>) -> String {
        match colour {
            None => self.automatic_label().to_string(),
            Some(rgb) => MARKUP_COLOUR_PRESETS
                .iter()
                .find(|(_, preset)| *preset == rgb)
                .map_or_else(|| format!("#{rgb:06X}"), |(name, _)| name.to_string()),
        }
    }
}

/// The preset markup colours the panel
/// offers (batch 47), as `0xRRGGBB`. The
/// engine takes any `RRGGBB`; these are
/// the choices painted, and a standing
/// colour outside them stands as its own
/// row (see [`MarkupColourTarget`]).
pub const MARKUP_COLOUR_PRESETS: [(&str, u32); 6] = [
    ("Red", 0xC0_0000),
    ("Blue", 0x0000FF),
    ("Green", 0x1A_7F37),
    ("Purple", 0x70_30A0),
    ("Orange", 0xED_7D31),
    ("Black", 0x000000),
];

/// An engine colour as `0xRRGGBB`
/// (batch 47).
fn rgb_u32(colour: wordcraft_engine::doc::Rgb) -> u32 {
    (u32::from(colour.0) << 16) | (u32::from(colour.1) << 8) | u32::from(colour.2)
}

/// A `0xRRGGBB` colour as the engine's
/// (batch 47); the caller holds it to
/// `0xFF_FFFF` first.
fn rgb_engine(colour: u32) -> wordcraft_engine::doc::Rgb {
    wordcraft_engine::doc::Rgb((colour >> 16) as u8, (colour >> 8) as u8, colour as u8)
}

/// Where revisions stand (batch 47,
/// engine `review.trackingOptions`
/// `balloons`): the choice has a live
/// effect here even though no balloons
/// area paints in this frontend — under
/// `Revisions` the engine's screen layout
/// takes tracked body deletions out of
/// the text for balloons this frontend
/// cannot show, so they stand hidden
/// while insertions and deletions stand
/// shown. The panel therefore offers the
/// choice with that stated where it
/// stands, and `Inline` /
/// `CommentsAndFormatting` are the path
/// back to deletions in the text; a
/// restored record's value is never
/// changed silently. Comments and
/// formatting revisions paint inline
/// under every choice here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BalloonChoice {
    Revisions,
    Inline,
    #[default]
    CommentsAndFormatting,
}

impl BalloonChoice {
    pub const ALL: [BalloonChoice; 3] = [
        BalloonChoice::Revisions,
        BalloonChoice::CommentsAndFormatting,
        BalloonChoice::Inline,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BalloonChoice::Revisions => "Revisions in balloons",
            BalloonChoice::Inline => "All inline",
            BalloonChoice::CommentsAndFormatting => "Comments and formatting in balloons",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            BalloonChoice::Revisions => "revisions",
            BalloonChoice::Inline => "inline",
            BalloonChoice::CommentsAndFormatting => "commentsAndFormatting",
        }
    }

    fn engine(self) -> wordcraft_engine::layout::display::BalloonMode {
        use wordcraft_engine::layout::display::BalloonMode;
        match self {
            BalloonChoice::Revisions => BalloonMode::Revisions,
            BalloonChoice::Inline => BalloonMode::Inline,
            BalloonChoice::CommentsAndFormatting => BalloonMode::CommentsAndFormatting,
        }
    }

    fn from_engine(mode: wordcraft_engine::layout::display::BalloonMode) -> Self {
        use wordcraft_engine::layout::display::BalloonMode;
        match mode {
            BalloonMode::Revisions => BalloonChoice::Revisions,
            BalloonMode::Inline => BalloonChoice::Inline,
            BalloonMode::CommentsAndFormatting => BalloonChoice::CommentsAndFormatting,
        }
    }
}

/// A measurement unit lengths are shown in
/// (batch 45, engine `file.options`
/// `units`): the Page Setup and Picture
/// panels display and parse their lengths
/// in the unit in effect. Font sizes stay
/// in points, as in Word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MeasurementUnit {
    #[default]
    Inches,
    Centimeters,
    Millimeters,
    Points,
    Picas,
}

impl MeasurementUnit {
    pub const ALL: [MeasurementUnit; 5] = [
        MeasurementUnit::Inches,
        MeasurementUnit::Centimeters,
        MeasurementUnit::Millimeters,
        MeasurementUnit::Points,
        MeasurementUnit::Picas,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MeasurementUnit::Inches => "Inches",
            MeasurementUnit::Centimeters => "Centimeters",
            MeasurementUnit::Millimeters => "Millimeters",
            MeasurementUnit::Points => "Points",
            MeasurementUnit::Picas => "Picas",
        }
    }

    /// The engine command's value.
    pub fn key(self) -> &'static str {
        match self {
            MeasurementUnit::Inches => "inches",
            MeasurementUnit::Centimeters => "centimeters",
            MeasurementUnit::Millimeters => "millimeters",
            MeasurementUnit::Points => "points",
            MeasurementUnit::Picas => "picas",
        }
    }

    fn engine(self) -> wordcraft_geom::Unit {
        match self {
            MeasurementUnit::Inches => wordcraft_geom::Unit::Inches,
            MeasurementUnit::Centimeters => wordcraft_geom::Unit::Centimeters,
            MeasurementUnit::Millimeters => wordcraft_geom::Unit::Millimeters,
            MeasurementUnit::Points => wordcraft_geom::Unit::Points,
            MeasurementUnit::Picas => wordcraft_geom::Unit::Picas,
        }
    }

    fn from_engine(unit: wordcraft_geom::Unit) -> Self {
        match unit {
            wordcraft_geom::Unit::Inches => MeasurementUnit::Inches,
            wordcraft_geom::Unit::Centimeters => MeasurementUnit::Centimeters,
            wordcraft_geom::Unit::Millimeters => MeasurementUnit::Millimeters,
            wordcraft_geom::Unit::Points => MeasurementUnit::Points,
            wordcraft_geom::Unit::Picas => MeasurementUnit::Picas,
        }
    }
}

/// The regions the panel offers (batch 45):
/// a locale tag and its name. The engine
/// keeps any tag a saved record carries —
/// a standing choice outside this list
/// still paints as its own row, never
/// silently replaced — and the region in
/// effect decides the units a
/// follow-the-region choice shows and the
/// decimal separator lengths are written
/// with here.
pub const REGION_CHOICES: [(&str, &str); 8] = [
    ("en-US", "United States"),
    ("en-GB", "United Kingdom"),
    ("id-ID", "Indonesia"),
    ("de-DE", "Germany"),
    ("fr-FR", "France"),
    ("es-ES", "Spain"),
    ("pt-BR", "Brazil"),
    ("ja-JP", "Japan"),
];

/// How lengths stand in this session
/// (batch 45): the unit in effect — the
/// user's choice, else the region's — and
/// the region's decimal separator.
/// Formatting and parsing are the engine's
/// own (`Unit::number` / `parse_measure`),
/// so a typed `2,5 cm` and a shown `2,54
/// cm` mean the same here as in the
/// engine's dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LengthFormat {
    pub unit: MeasurementUnit,
    pub decimal: char,
}

impl Default for LengthFormat {
    fn default() -> Self {
        LengthFormat {
            unit: MeasurementUnit::Inches,
            decimal: '.',
        }
    }
}

impl LengthFormat {
    /// `pt` with its unit, written the
    /// region's way (`2,54 cm`, `1"`).
    pub fn format(self, pt: f32) -> String {
        self.unit.engine().format_with(pt, self.decimal)
    }

    /// `pt` as a bare number in the unit,
    /// for a field prefill (`2,54`).
    pub fn number(self, pt: f32) -> String {
        self.unit.engine().number(pt, self.decimal)
    }

    /// The unit suffix shown beside a field
    /// (`"`, ` cm`, ` pt`, …), trimmed for
    /// the label beside the field.
    pub fn suffix(self) -> &'static str {
        self.unit.engine().suffix().trim()
    }

    /// A typed length in points: a bare
    /// number in the unit in effect, or any
    /// unit the engine's parser names
    /// (`2.5cm`, `72pt`, `1"`), either
    /// decimal separator. `None` for
    /// anything unreadable.
    pub fn parse(self, text: &str) -> Option<f32> {
        wordcraft_geom::parse_measure(text, self.unit.engine())
    }
}

/// Proofing / editing options for the
/// panel (batch 44), with the view and
/// regional preferences that have a live
/// consumer here (batch 45): every state
/// as it stands in the session. Check
/// spelling reads the live view flag, as
/// the engine's own `file.options` answer
/// does; the saved copy in the preferences
/// record follows it. `units` / `region`
/// are the user's choices (`None` follows
/// the region / the system); the effective
/// unit, region tag, paper, and decimal
/// stand beside them so the panel states
/// what actually applies. Reading mutates
/// nothing: no revision bump, no dirty
/// flag, no undo step, and a protected
/// document still lists — the options are
/// the user's, not the document's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionsState {
    pub options: Vec<(OptionsToggle, bool)>,
    pub paper: PaperChoice,
    pub smoothing: SmoothingChoice,
    pub marks: Vec<(MarkToggle, bool)>,
    pub units: Option<MeasurementUnit>,
    pub region: Option<String>,
    pub effective_unit: MeasurementUnit,
    pub effective_region: String,
    pub region_paper: String,
    pub decimal: char,
    pub tracking: Vec<(TrackingToggle, bool)>,
    pub insert_mark: InsertMarkChoice,
    pub delete_mark: DeleteMarkChoice,
    pub changed_lines: ChangedLinesChoice,
    /// Markup colours as `0xRRGGBB`
    /// (batch 47); `None` is by author —
    /// automatic for the changed-lines bar.
    pub insert_colour: Option<u32>,
    pub delete_colour: Option<u32>,
    pub changed_lines_colour: Option<u32>,
    /// How moved text is marked at each
    /// end (batch 47), and in what colour.
    pub move_from_mark: DeleteMarkChoice,
    pub move_from_colour: Option<u32>,
    pub move_to_mark: InsertMarkChoice,
    pub move_to_colour: Option<u32>,
    /// Where revisions stand (batch 47);
    /// `Revisions` hides tracked body
    /// deletions here — see
    /// [`BalloonChoice`].
    pub balloons: BalloonChoice,
    /// The default local file location
    /// (batch 48): the folder Save As and
    /// the other new-file dialogs start
    /// in when the document names no
    /// better one; `None` is the system
    /// dialog's own choice (here, the
    /// working folder). The standing
    /// value as stored — it may name a
    /// folder that has since gone; the
    /// panel says so and the dialogs fall
    /// back rather than starting nowhere.
    pub default_file_location: Option<String>,
}

impl OptionsState {
    /// Whether `toggle` stands on.
    pub fn is_on(&self, toggle: OptionsToggle) -> bool {
        self.options
            .iter()
            .find(|(standing, _)| *standing == toggle)
            .is_some_and(|(_, on)| *on)
    }

    /// Whether `mark` stands on.
    pub fn mark_on(&self, mark: MarkToggle) -> bool {
        self.marks
            .iter()
            .find(|(standing, _)| *standing == mark)
            .is_some_and(|(_, on)| *on)
    }

    /// Whether `toggle` stands on (batch
    /// 46).
    pub fn tracking_on(&self, toggle: TrackingToggle) -> bool {
        self.tracking
            .iter()
            .find(|(standing, _)| *standing == toggle)
            .is_some_and(|(_, on)| *on)
    }

    /// The colour standing for `target`
    /// (batch 47), as `0xRRGGBB`.
    pub fn markup_colour(&self, target: MarkupColourTarget) -> Option<u32> {
        match target {
            MarkupColourTarget::Insertions => self.insert_colour,
            MarkupColourTarget::Deletions => self.delete_colour,
            MarkupColourTarget::ChangedLines => self.changed_lines_colour,
            MarkupColourTarget::MoveFrom => self.move_from_colour,
            MarkupColourTarget::MoveTo => self.move_to_colour,
        }
    }

    /// Whether the standing default file
    /// location may start a dialog (batch
    /// 48, Dot PR #65 P2): the one
    /// eligibility check the picker and
    /// the panel warning both run, so a
    /// restored relative or network value
    /// is refused before any filesystem
    /// probe, exactly as typing it would
    /// refuse. The standing value itself
    /// is retained verbatim either way.
    pub fn default_file_location_usable(&self) -> bool {
        self.default_file_location.as_deref().is_some_and(|folder| {
            DocumentView::eligible_default_file_location(folder, |path| path.is_dir()).is_some()
        })
    }

    /// How lengths stand under this state.
    pub fn length_format(&self) -> LengthFormat {
        LengthFormat {
            unit: self.effective_unit,
            decimal: self.decimal,
        }
    }
}

/// What a custom-dictionary act did
/// (batch 49): the word as stored (the
/// engine's key — trimmed, lower-cased,
/// composed), whether the act changed
/// the standing list (a word already
/// standing adds nothing; a word not
/// standing removes nothing), and
/// where the change stands
/// ([`DictionaryPersistence`]), verified
/// against the wired file itself under
/// the engine loader's exact rules —
/// never assumed from wiring, and never
/// a substring match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictionaryWordReport {
    pub word: String,
    pub changed: bool,
    pub persistence: DictionaryPersistence,
}

/// Where a custom-dictionary act
/// stands (batch 49, Dot PR #66 P3):
/// saved to the wired dictionary file
/// (verified against the file itself),
/// session-only because no dictionary
/// file is configured, or not saved
/// although a file is wired — the
/// engine swallowed the save failure
/// and the file does not hold the act.
/// The three never share a status.
/// Coordination standing for one
/// dictionary act (batch 49).
enum DictionaryLock {
    /// No dictionary file wired:
    /// session-only by design.
    Unwired,
    /// The advisory lock is held; the
    /// file is the guard, released on
    /// drop at the act's end.
    Held(#[allow(dead_code)] std::fs::File),
    /// A dictionary is wired but its
    /// lock cannot be taken: the act is
    /// strictly memory-only and invokes
    /// no persistence.
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictionaryPersistence {
    SavedToFile,
    SessionOnly,
    NotSaved,
}

/// Most words the custom dictionary
/// keeps (batch 49): the engine
/// loader's own cap. Adding a new word
/// at the cap refuses before any
/// command runs, so an act can never
/// land in memory and then drop on the
/// next load; adding a word already
/// standing adds no row and stands
/// allowed.
pub const MAX_CUSTOM_DICTIONARY_WORDS: usize = 100_000;

/// What an AutoCorrect entry add did (batch
/// 41): the entry as stored (trimmed), and
/// what it replaced — nothing, a built-in
/// entry of that `from` (which now stands
/// shadowed by the user's), or the user's own
/// earlier entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCorrectEntryReport {
    pub from: String,
    pub to: String,
    pub replaced_built_in: bool,
    pub replaced_user: bool,
}

/// What an AutoCorrect entry delete did
/// (batch 41): the `from` removed and whether
/// it was built in. Deleting a user entry
/// that shadowed a built-in removes both —
/// the built-in does not come back until it
/// is re-added — and the status says so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCorrectDeleteReport {
    pub from: String,
    pub built_in: bool,
    pub shadowed_built_in: bool,
}

/// What an AutoCorrect exception add did
/// (batch 41): the word as stored (a
/// first-letter exception lowercased, as the
/// engine stores it), whether the standing
/// row is built in, whether the add restored
/// a built-in that had been deleted, and
/// whether it already stood — adding what
/// stands changes nothing and says so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoCorrectExceptionReport {
    pub kind: AutoCorrectExceptionKind,
    pub word: String,
    pub built_in: bool,
    pub restored_built_in: bool,
    pub already_standing: bool,
}

/// Most macros the panel lists (batch 43):
/// a session carrying more — only a value
/// another frontend or a hostile define
/// could have stored — refuses the list
/// whole, named, never truncated to fit.
/// Defining or recording a new name at the
/// limit refuses before anything runs, so
/// an act can never land and then lock the
/// list it overflowed; replacing a standing
/// name adds no row and stands allowed.
pub const MAX_MACROS: usize = 1_000;

/// Most steps a macro may carry and still
/// run from the panel (batch 43): the
/// engine's own run cap. A macro standing
/// with more steps — recorded past it, or
/// defined elsewhere — still lists and
/// deletes; only running it refuses, named
/// in its row, before any step runs.
pub const MAX_MACRO_STEPS: usize = 10_000;

/// Most parameter bytes a macro may carry
/// and still run from the panel (batch
/// 43), counted as the steps' JSON. The
/// preset palette defines no parameters at
/// all; a recording's parameters are what
/// the recorded commands carried. Past
/// this the macro lists and deletes, and
/// running refuses before any step runs.
pub const MAX_MACRO_PARAMS_BYTES: usize = 1_000_000;

/// One safe preset step the panel can put
/// in a macro it defines (batch 43):
/// bold / italic / underline and the four
/// paragraph alignments, each an engine
/// command with no parameters. The panel
/// defines macros from this palette only —
/// no arbitrary command, and no JSON a
/// person could paste a password or a file
/// command into. Recording is the other
/// way a macro is made, from commands the
/// person actually ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacroPreset {
    Bold,
    Italic,
    Underline,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Justify,
}

impl MacroPreset {
    /// Every preset, in palette order.
    pub const ALL: [MacroPreset; 7] = [
        MacroPreset::Bold,
        MacroPreset::Italic,
        MacroPreset::Underline,
        MacroPreset::AlignLeft,
        MacroPreset::AlignCenter,
        MacroPreset::AlignRight,
        MacroPreset::Justify,
    ];

    /// The preset's name as the palette and
    /// the draft list show it.
    pub fn label(self) -> &'static str {
        match self {
            MacroPreset::Bold => "Bold",
            MacroPreset::Italic => "Italic",
            MacroPreset::Underline => "Underline",
            MacroPreset::AlignLeft => "Align left",
            MacroPreset::AlignCenter => "Center",
            MacroPreset::AlignRight => "Align right",
            MacroPreset::Justify => "Justify",
        }
    }

    /// The engine command the step runs,
    /// always with no parameters.
    fn command(self) -> &'static str {
        match self {
            MacroPreset::Bold => "format.bold",
            MacroPreset::Italic => "format.italic",
            MacroPreset::Underline => "format.underline",
            MacroPreset::AlignLeft => "para.alignLeft",
            MacroPreset::AlignCenter => "para.alignCenter",
            MacroPreset::AlignRight => "para.alignRight",
            MacroPreset::Justify => "para.justify",
        }
    }
}

/// One step of a macro as it stands (batch
/// 43): the engine command id and the
/// parameters it runs with, exactly as the
/// session stores them. Parameters ride in
/// the row so a Run or Delete click
/// re-verifies the whole macro it showed —
/// they are never painted: a recorded step
/// can carry typed text, and the panel
/// shows command ids and counts only.
#[derive(Clone, PartialEq)]
pub struct MacroStep {
    pub command: String,
    pub params: serde_json::Value,
}

impl std::fmt::Debug for MacroStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Parameters can carry typed text (or,
        // in a macro defined elsewhere, worse):
        // a debug print names the command and
        // the parameters' size, never their
        // content.
        f.debug_struct("MacroStep")
            .field("command", &self.command)
            .field(
                "params",
                &format_args!("{} bytes", self.params.to_string().len()),
            )
            .finish()
    }
}

/// One macro as the panel lists it (batch
/// 43): its name exactly as stored, its
/// steps whole, and why running it from
/// the panel stands refused (`blocked`) —
/// an unknown or dangerous step, a
/// password or path-backed parameter, or
/// a step / parameter count past the
/// panel's caps —
/// or `None` when it may run. A blocked
/// macro still deletes. Rows carry the
/// whole record, never an index, so a Run
/// or Delete click re-verifies name and
/// steps against the session as it stands
/// when it lands; a stale row refuses and
/// nothing runs or deletes.
#[derive(Clone, Debug, PartialEq)]
pub struct MacroRow {
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub blocked: Option<String>,
}

/// The macro being recorded (batch 43):
/// its name and how many steps stand
/// captured so far. The steps themselves
/// are the engine's until recording stops
/// and saves them under the name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroRecording {
    pub name: String,
    pub steps: usize,
}

/// Macros for the panel (batch 43, engine
/// `tools.macros` / `tools.recordMacro`):
/// this session's macros in name order and
/// the recording standing, if any. Macros
/// live in the session only — in no
/// document, in no preferences file, gone
/// when the session ends — and the heading
/// and every status say so. Reading reads
/// the session's own store directly and
/// mutates nothing: no revision bump, no
/// dirty flag, no undo step, and a
/// protected document still lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MacrosState {
    pub macros: Vec<MacroRow>,
    pub recording: Option<MacroRecording>,
}

/// What defining a macro from the preset
/// palette did (batch 43): the name as
/// stored (trimmed), how many steps it
/// carries, and whether it replaced a
/// macro already standing under that name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroDefineReport {
    pub name: String,
    pub steps: usize,
    pub replaced: bool,
}

/// What running a macro did (batch 43):
/// the name that ran and how many steps
/// it carried, as the engine's answer
/// reported them and the bridge verified.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroRunReport {
    pub name: String,
    pub steps: usize,
}

/// What starting a recording did (batch
/// 43): the name recording under, and
/// whether a macro already stands under
/// it — stopping replaces that macro, and
/// the status says so before it happens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroRecordReport {
    pub name: String,
    pub replaced: bool,
}

/// What stopping a recording did (batch
/// 43): the name saved, how many steps
/// were captured, whether it replaced a
/// macro standing under that name, and
/// why the saved macro stands blocked
/// from running, if it does — a recording
/// past the step or parameter caps, or
/// one that captured a dangerous step,
/// still saves and deletes; only running
/// refuses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroStopReport {
    pub name: String,
    pub steps: usize,
    pub replaced: bool,
    pub blocked: Option<String>,
}

/// The engine's whole per-user preferences
/// (batch 42): the frontend saves and restores
/// them between runs, as the engine expects.
/// The AutoCorrect panel is the only panel
/// that claims persistence so far; the whole
/// record round-trips so no other preference
/// standing in the session is dropped by an
/// AutoCorrect save, and no other panel's
/// wording claims it saves.
pub type Preferences = wordcraft_engine::Prefs;

/// Largest preferences file read or written
/// (batch 42): a file past this is treated as
/// damaged rather than parsed, and a save
/// that would pass it refuses before touching
/// the standing file, so the frontend never
/// writes a file it would refuse to read
/// back. Ordinary preferences — even
/// thousands of AutoCorrect entries — stand
/// far below it.
pub const MAX_PREFERENCES_BYTES: u64 = 16 * 1024 * 1024;

/// What loading the preferences file found
/// (batch 42). `Missing` and `Unusable` both
/// leave the caller on the engine defaults:
/// a missing file is the ordinary first run
/// (the first save creates it), while an
/// unusable one — corrupt, oversized,
/// unreadable, or non-regular — is named
/// with its reason and must not be silently
/// overwritten (at startup or at save-commit
/// time alike), because
/// the standing file may still hold the
/// user's preferences in a form a person can
/// repair. Loading never creates, truncates,
/// or rewrites the file.
#[derive(Clone, Debug, PartialEq)]
pub enum PreferencesLoad {
    /// The file stood and parsed; these
    /// preferences, with the AutoCorrect lists
    /// cleaned by the engine's own rule.
    Loaded(Preferences),
    /// No file stood (or it stood empty):
    /// the engine defaults, and saving may
    /// create the file.
    Missing(Preferences),
    /// A file stood but could not be used:
    /// the reason, for the status bar. The
    /// caller runs on defaults for this
    /// session and does not save over it.
    Unusable(String),
}

/// What a non-regular preferences target is,
/// named for the refusal (batch 42): a FIFO,
/// device, socket, or directory standing
/// where the file should be is never read
/// and never overwritten.
fn non_regular_kind(meta: &std::fs::Metadata) -> &'static str {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let kind = meta.file_type();
        if kind.is_fifo() {
            return "a FIFO";
        }
        if kind.is_char_device() || kind.is_block_device() {
            return "a device";
        }
        if kind.is_socket() {
            return "a socket";
        }
    }
    if meta.is_dir() {
        "a directory"
    } else {
        "not a regular file"
    }
}

/// The refusal for a preferences target that
/// is not a regular file (batch 42).
fn not_regular_reason(path: &Path, meta: &std::fs::Metadata) -> String {
    format!(
        "preferences file {} is {} — only a regular file can \
         hold preferences, so it was not read and will not \
         be overwritten",
        path.display(),
        non_regular_kind(meta)
    )
}

/// Open the preferences file without ever
/// blocking on it (batch 42): the standing
/// target is checked first, then opened
/// non-blocking on Unix and the opened
/// object itself verified a regular file
/// before any read — a FIFO, device,
/// socket, or directory standing where the
/// file should be (or swapped in between
/// the check and the open) refuses at once
/// instead of hanging startup on a blocking
/// open or read. A symbolic link to a
/// regular file is followed and allowed —
/// a linked config file is the user's own
/// arrangement — while a dangling link, or
/// a link to a non-regular target, is
/// unusable and stands untouched. `Err`
/// carries the whole load answer for the
/// missing and unusable cases.
fn open_preferences(path: &Path) -> Result<std::fs::File, Box<PreferencesLoad>> {
    let unusable = |reason: String| PreferencesLoad::Unusable(reason);
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Box::new(PreferencesLoad::Missing(Preferences::default())));
        }
        Err(e) => {
            return Err(Box::new(unusable(format!(
                "preferences file {} cannot be read: {e}",
                path.display()
            ))));
        }
        Ok(meta) if meta.file_type().is_symlink() => match std::fs::metadata(path) {
            Ok(target) if target.is_file() => {}
            Ok(target) => return Err(Box::new(unusable(not_regular_reason(path, &target)))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Box::new(unusable(format!(
                    "preferences file {} is a symbolic link whose \
                     target does not stand — it was not used and \
                     will not be overwritten; fix or remove the link",
                    path.display()
                ))));
            }
            Err(e) => {
                return Err(Box::new(unusable(format!(
                    "preferences file {} cannot be read: {e}",
                    path.display()
                ))));
            }
        },
        Ok(meta) if !meta.is_file() => {
            return Err(Box::new(unusable(not_regular_reason(path, &meta))));
        }
        Ok(_) => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Never block on a FIFO or device
        // swapped in after the check above;
        // the opened object is verified
        // regular below before any read, and
        // O_NONBLOCK does not affect reads
        // from a regular file.
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A link whose target vanished
            // under the open is dangling, not
            // a first run.
            if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(Box::new(unusable(format!(
                    "preferences file {} is a symbolic link whose \
                     target does not stand — it was not used and \
                     will not be overwritten; fix or remove the link",
                    path.display()
                ))));
            }
            return Err(Box::new(PreferencesLoad::Missing(Preferences::default())));
        }
        Err(e) => {
            return Err(Box::new(unusable(format!(
                "preferences file {} cannot be read: {e}",
                path.display()
            ))));
        }
    };
    match file.metadata() {
        Ok(meta) if meta.is_file() => Ok(file),
        Ok(meta) => Err(Box::new(unusable(not_regular_reason(path, &meta)))),
        Err(e) => Err(Box::new(unusable(format!(
            "preferences file {} cannot be read: {e}",
            path.display()
        )))),
    }
}

/// A standing preferences record as read
/// from the file (batch 42, Dot PR #59 P2):
/// the raw JSON object exactly as it stands,
/// beside the preferences this version
/// projects from it. The two differ exactly
/// where the file holds something this
/// version cannot represent — a preference
/// a newer version added (top-level or
/// nested inside a known object), a value
/// of a newer kind, a damaged sub-value the
/// lenient projection defaults, a legacy
/// sparse record missing newer keys. The
/// raw object is the baseline a save merges
/// over, so none of that is silently
/// dropped by a save this version makes;
/// see [`merge_standing_preferences`].
struct StandingRecord {
    raw: serde_json::Map<String, serde_json::Value>,
    prefs: Preferences,
}

/// What reading the standing record found:
/// a record (raw object plus its
/// projection), nothing standing (missing
/// or empty), or a file that must not be
/// used or overwritten, with the reason.
enum StandingRead {
    Loaded(Box<StandingRecord>),
    Missing,
    Unusable(String),
}

/// The top-level keys this version's
/// preferences record serializes — the
/// recognized keys of a standing record,
/// taken from the engine record itself so
/// a new engine preference is recognized
/// here without a second list to drift.
fn recognized_preferences_keys() -> Vec<String> {
    match serde_json::to_value(Preferences::default()) {
        Ok(serde_json::Value::Object(map)) => map.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

/// The AutoCorrect sub-record with each
/// known field held on its own (batch 42,
/// Dot PR #59 P2): the engine's lenient
/// reader defaults the whole sub-record
/// when any one field is damaged, which
/// would lose every recoverable field
/// beside the damaged one — a newer
/// version's entry shape must not cost the
/// user their standing options and
/// exceptions on a rollback. Here a field
/// that parses as its own kind stands, a
/// field that does not falls back to its
/// default for this session (its raw value
/// stays in the standing record and a save
/// preserves it; see
/// [`merge_standing_preferences`]), and an
/// unknown field is left to the raw record
/// the same way. A sub-record that is not
/// an object at all stands as it is for
/// the engine's lenient reader to default,
/// and a save that would replace it
/// refuses instead.
fn salvage_autocorrect(raw: &serde_json::Value) -> serde_json::Value {
    let Some(object) = raw.as_object() else {
        return raw.clone();
    };
    let known = match serde_json::to_value(wordcraft_engine::cmd::tools::AutoCorrectPrefs::default())
    {
        Ok(serde_json::Value::Object(map)) => map,
        _ => return raw.clone(),
    };
    let mut salvaged = serde_json::Map::new();
    for key in known.keys() {
        let Some(value) = object.get(key) else {
            continue;
        };
        let mut candidate = serde_json::Map::new();
        candidate.insert(key.clone(), value.clone());
        if serde_json::from_value::<wordcraft_engine::cmd::tools::AutoCorrectPrefs>(
            serde_json::Value::Object(candidate),
        )
        .is_ok()
        {
            salvaged.insert(key.clone(), value.clone());
        }
    }
    serde_json::Value::Object(salvaged)
}

/// Project the preferences this version
/// understands from a standing raw record
/// (batch 42, Dot PR #59 P2). A record
/// holding at least one recognized
/// preference — or the legacy `units` key
/// older records saved, or nothing at all
/// (an empty object is a legacy record of
/// pure defaults) — projects with the
/// engine's lenient defaults for the rest,
/// the AutoCorrect fields salvaged one by
/// one, and the lists cleaned. A non-empty
/// object with no recognized preference at
/// all is refused as unrecognized: it does
/// not look like a preferences record, and
/// a misconfigured path must not have
/// another program's JSON accepted as
/// defaults and then replaced — it stands
/// untouched for the user to check the
/// path, fix, or remove. A recognized
/// record whose known fields this version
/// cannot parse at all (a damaged markup
/// or marks sub-record, a wrong-typed
/// option) is likewise refused whole and
/// preserved, rather than partially
/// projected and overwritten. The legacy
/// `units` key migrates as the engine
/// states it (batch 43, Dot PR #59 P3): an
/// older value other than inches — the old
/// default — carries over into the session
/// as `measurementUnits` when the record
/// carries no `measurementUnits` of its
/// own, so a standing choice is honoured
/// instead of merely retained in the file
/// while the session follows the region.
/// Inches itself was the old default, not a
/// choice, so it projects as no choice
/// (follow the region) exactly as the
/// engine's record states. The raw legacy
/// key itself stands in the file until the
/// session actually sets measurement
/// units, which supersede it (see
/// [`merge_standing_preferences`]); a
/// legacy value this version cannot read
/// migrates nothing and stands retained
/// the same way, and a record carrying
/// `measurementUnits` — even null, follow
/// the region chosen in the new key — is
/// the newer record and the legacy key
/// beside it migrates nothing.
fn project_preferences(
    path: &Path,
    raw: &serde_json::Map<String, serde_json::Value>,
) -> Result<Preferences, String> {
    let recognized = recognized_preferences_keys();
    if !raw.is_empty()
        && !raw
            .keys()
            .any(|key| key == "units" || recognized.iter().any(|known| known == key))
    {
        return Err(format!(
            "preferences file {} holds no recognized preferences — it does \
             not look like a WordCraft preferences record, so it was not \
             used and will not be overwritten; check the preferences path",
            path.display()
        ));
    }
    let mut input = raw.clone();
    if let Some(autocorrect) = input.get("autocorrect") {
        let salvaged = salvage_autocorrect(autocorrect);
        input.insert("autocorrect".into(), salvaged);
    }
    serde_json::from_value::<Preferences>(serde_json::Value::Object(input))
        .map(|mut prefs| {
            prefs.autocorrect = prefs.autocorrect.cleaned();
            // Legacy `units` migration (batch
            // 43): only where the newer key
            // does not stand at all, and only
            // a value other than the old
            // inches default. The unit itself
            // is read through the engine
            // record, so the names accepted
            // are exactly the engine's; a
            // value it cannot read migrates
            // nothing and stands in the raw
            // record for a save to retain.
            if !raw.contains_key("measurementUnits")
                && let Some(legacy) = raw.get("units")
                && legacy.as_str() != Some("inches")
                && let Ok(probe) = serde_json::from_value::<Preferences>(
                    serde_json::json!({ "measurementUnits": legacy }),
                )
            {
                prefs.units = probe.units;
            }
            prefs
        })
        .map_err(|e| {
            format!(
                "preferences file {} is damaged and was not used: {e}",
                path.display()
            )
        })
}

/// Whether a raw value the projection
/// altered is of the field's own kind, so
/// the alteration is the engine's
/// authoritative cleaning or normalization
/// (a duplicate-laden AutoCorrect list, a
/// language tag in another case) and a
/// session change to that field may
/// replace it — as opposed to a value this
/// version cannot read at all (a newer
/// kind, a damaged shape), which a session
/// change must not silently destroy.
fn cleanable_raw_value(field: &str, raw: &serde_json::Value) -> bool {
    let string_list = |value: &serde_json::Value| {
        value
            .as_array()
            .is_some_and(|rows| rows.iter().all(|row| row.is_string()))
    };
    match field {
        "defaultLanguage" => raw.is_string() || raw.is_null(),
        "autocorrect.entries" => raw.as_array().is_some_and(|rows| {
            rows.iter().all(|row| {
                row.as_array().is_some_and(|pair| {
                    pair.len() == 2 && pair.iter().all(|value| value.is_string())
                })
            })
        }),
        "autocorrect.removed"
        | "autocorrect.exceptions"
        | "autocorrect.exceptionsRemoved"
        | "autocorrect.initialCapsExceptions" => string_list(raw),
        _ => false,
    }
}

/// Merge one node of a save (batch 42, Dot
/// PR #59 P2): `raw` is what stands in the
/// file, `projected` is what this version
/// made of it at read time, `session` is
/// what the session now holds. A node the
/// session did not move from the projection
/// keeps its raw value exactly — unknown,
/// newer, damaged, or legacy-sparse
/// content this version cannot represent
/// survives the save. A node the raw record
/// represented faithfully takes the session
/// value. Objects merge key by key, so an
/// unknown key nested inside a known object
/// (AutoCorrect, markup, marks, a colour)
/// stands while a changed known key beside
/// it saves, and a known key missing from a
/// legacy record is only written once the
/// session actually moves it. The one
/// refusal: the session moved a node whose
/// raw value the projection could not
/// faithfully represent and cleaning does
/// not explain — writing the session value
/// would destroy content this version
/// cannot read, so the save refuses and
/// names the field, preserving the file.
fn merge_preferences_value(
    raw: &serde_json::Value,
    projected: &serde_json::Value,
    session: &serde_json::Value,
    field: &str,
) -> Result<serde_json::Value, String> {
    if session == projected {
        return Ok(raw.clone());
    }
    if raw == projected {
        return Ok(session.clone());
    }
    if let (
        serde_json::Value::Object(raw_object),
        serde_json::Value::Object(projected_object),
        serde_json::Value::Object(session_object),
    ) = (raw, projected, session)
    {
        let mut merged = raw_object.clone();
        for (key, session_value) in session_object {
            let child = if field.is_empty() {
                key.clone()
            } else {
                format!("{field}.{key}")
            };
            match (raw_object.get(key), projected_object.get(key)) {
                (Some(raw_value), Some(projected_value)) => {
                    merged.insert(
                        key.clone(),
                        merge_preferences_value(raw_value, projected_value, session_value, &child)?,
                    );
                }
                (None, Some(projected_value)) => {
                    if session_value != projected_value {
                        merged.insert(key.clone(), session_value.clone());
                    }
                }
                (Some(_), None) => return Err(child),
                (None, None) => {
                    merged.insert(key.clone(), session_value.clone());
                }
            }
        }
        return Ok(serde_json::Value::Object(merged));
    }
    if cleanable_raw_value(field, raw) {
        return Ok(session.clone());
    }
    Err(field.to_string())
}

/// The record a save writes over a standing
/// one (batch 42, Dot PR #59 P2): the
/// session preferences merged over the raw
/// standing object, node by node as
/// [`merge_preferences_value`] states, so
/// unknown and unrepresentable content —
/// a newer version's preference, a damaged
/// sub-value the session did not touch —
/// survives an AutoCorrect toggle instead
/// of being projected away, while every
/// known preference the session changed
/// saves. The legacy `units` key stands
/// until the session actually sets
/// measurement units, which supersede it.
/// A change that would replace a value
/// this version cannot read refuses the
/// whole save, naming the field, with the
/// standing file preserved.
fn merge_standing_preferences(
    path: &Path,
    standing: &StandingRecord,
    session: &Preferences,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let could_not_write = |e: serde_json::Error| {
        format!(
            "preferences for {} could not be written: {e}",
            path.display()
        )
    };
    let projected = serde_json::to_value(&standing.prefs).map_err(could_not_write)?;
    let session_value = serde_json::to_value(session).map_err(could_not_write)?;
    let merged = merge_preferences_value(
        &serde_json::Value::Object(standing.raw.clone()),
        &projected,
        &session_value,
        "",
    )
    .map_err(|field| {
        format!(
            "preferences file {} holds a value for `{field}` this version \
             cannot read, and the change would replace it — it was not \
             overwritten; fix or remove it, then change an option to save \
             again",
            path.display()
        )
    })?;
    let serde_json::Value::Object(mut map) = merged else {
        return Err(format!(
            "preferences for {} could not be written: the merged record \
             is not an object",
            path.display()
        ));
    };
    if session_value.get("measurementUnits") != projected.get("measurementUnits") {
        map.remove("units");
    }
    Ok(map)
}

/// Read the standing preferences record at
/// `path` (batch 42): the raw JSON object
/// and the preferences projected from it
/// (see [`project_preferences`]), with the
/// AutoCorrect lists passed through the
/// engine's `cleaned()` validation, so a
/// damaged or hostile saved value cannot
/// carry duplicate, overlong, or unbounded
/// entries into the session. A missing or
/// empty file is `Missing`; a corrupt,
/// unrecognized, oversized, unreadable, or
/// non-regular file (FIFO, device, socket,
/// directory — see [`open_preferences`]) is
/// `Unusable` with the reason — never a
/// crash, never a hang, never a partial
/// record dressed as the whole, and the
/// file itself stands untouched either way.
/// The size cap is checked before and
/// during the read, so a file growing under
/// the read cannot pass it. A UTF-8
/// byte-order mark is tolerated, as editors
/// add one.
fn read_standing_record(path: &Path) -> StandingRead {
    let unusable = |reason: String| StandingRead::Unusable(reason);
    let mut file = match open_preferences(path) {
        Ok(file) => file,
        Err(answer) => {
            return match *answer {
                PreferencesLoad::Missing(_) => StandingRead::Missing,
                PreferencesLoad::Unusable(reason) => StandingRead::Unusable(reason),
                PreferencesLoad::Loaded(_) => {
                    unreachable!("open_preferences never loads")
                }
            };
        }
    };
    if let Ok(meta) = file.metadata()
        && meta.len() > MAX_PREFERENCES_BYTES
    {
        return unusable(format!(
            "preferences file {} is {} bytes, larger than the \
             {MAX_PREFERENCES_BYTES}-byte limit — it was not read",
            path.display(),
            meta.len()
        ));
    }
    let mut bytes = Vec::new();
    if let Err(e) = std::io::Read::by_ref(&mut file)
        .take(MAX_PREFERENCES_BYTES + 1)
        .read_to_end(&mut bytes)
    {
        return unusable(format!(
            "preferences file {} cannot be read: {e}",
            path.display()
        ));
    }
    if bytes.len() as u64 > MAX_PREFERENCES_BYTES {
        return unusable(format!(
            "preferences file {} is larger than the \
             {MAX_PREFERENCES_BYTES}-byte limit — it was not read",
            path.display()
        ));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return StandingRead::Missing;
    }
    let value = match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(value) => value,
        Err(e) => {
            return unusable(format!(
                "preferences file {} is damaged and was not used: {e}",
                path.display()
            ));
        }
    };
    let serde_json::Value::Object(raw) = value else {
        return unusable(format!(
            "preferences file {} is damaged and was not used: it does not \
             hold a preferences object",
            path.display()
        ));
    };
    match project_preferences(path, &raw) {
        Ok(prefs) => StandingRead::Loaded(Box::new(StandingRecord { raw, prefs })),
        Err(reason) => StandingRead::Unusable(reason),
    }
}

/// Load preferences from `path` (batch 42):
/// the projection of the standing record
/// (see [`read_standing_record`]) — the
/// known preferences, with newer, unknown,
/// or damaged content beside them left
/// standing in the file for the next save
/// to preserve, never projected away by
/// the load itself. A missing or empty
/// file is `Missing` defaults; an
/// unusable one is named with its reason
/// and must not be overwritten. Loading
/// never creates, truncates, or rewrites
/// the file.
pub fn load_preferences(path: &Path) -> PreferencesLoad {
    match read_standing_record(path) {
        StandingRead::Loaded(record) => PreferencesLoad::Loaded(record.prefs),
        StandingRead::Missing => PreferencesLoad::Missing(Preferences::default()),
        StandingRead::Unusable(reason) => PreferencesLoad::Unusable(reason),
    }
}

/// The file a save must replace (batch 42):
/// `path` itself, or — when `path` is a
/// symbolic link to a regular file, a
/// common config arrangement — the link's
/// target, so the rename lands on the
/// target and the link stands. A dangling
/// link, a link to a non-regular target,
/// and a non-regular target itself refuse
/// here, before anything is written: they
/// are never replaced. A missing target
/// resolves to itself; the first save
/// creates it.
fn save_target(path: &Path) -> Result<PathBuf, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(path.to_path_buf()),
        Err(e) => Err(format!(
            "preferences file {} cannot be checked: {e} — \
             nothing was written",
            path.display()
        )),
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = std::fs::canonicalize(path).map_err(|e| {
                format!(
                    "preferences file {} is a symbolic link whose \
                     target cannot be used ({e}) — the link was \
                     not overwritten; fix or remove it, then \
                     change an option to save again",
                    path.display()
                )
            })?;
            match std::fs::metadata(&target) {
                Ok(meta) if meta.is_file() => Ok(target),
                Ok(meta) => Err(format!(
                    "{} — nothing was written",
                    not_regular_reason(path, &meta)
                )),
                Err(e) => Err(format!(
                    "preferences file {} cannot be checked: {e} — \
                     nothing was written",
                    path.display()
                )),
            }
        }
        Ok(meta) if !meta.is_file() => Err(format!(
            "{} — nothing was written",
            not_regular_reason(path, &meta)
        )),
        Ok(_) => Ok(path.to_path_buf()),
    }
}

/// A standing target's identity at the
/// commit check (batch 42): device, inode,
/// length, and modification time on Unix,
/// length and modification time elsewhere —
/// enough to notice the file changing
/// between the usability check and the
/// rename. `None` is a target that does
/// not stand.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TargetIdentity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

fn target_identity(path: &Path) -> Option<TargetIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    Some(TargetIdentity {
        #[cfg(unix)]
        dev,
        #[cfg(unix)]
        ino,
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Check the standing target at commit time
/// (batch 42, Dot PR #59 P2): whatever
/// stands at `path` when the save is about
/// to rename — including a file that
/// appeared or turned unusable after
/// startup, when the load last checked —
/// must be missing, empty, or a usable
/// record before it may be replaced. A
/// corrupt, oversized, unreadable, or
/// non-regular target, a dangling or
/// repointed link, and a target whose kind
/// changed under the save all refuse, and
/// the standing bytes are preserved for
/// repair. A target another writer
/// replaced with a usable record stands
/// allowed: for the known preferences
/// concurrent valid saves resolve
/// last-writer-wins by the atomic rename,
/// never torn, while unknown or
/// unrepresentable content in that record
/// is preserved by the merge over it (see
/// [`merge_standing_preferences`]) — the
/// same protection a record standing since
/// startup gets, applied to one that
/// appeared or changed after launch. An
/// unrecognized object (no recognized
/// preference at all) refuses like a
/// corrupt one. Returns the checked
/// target's identity, so the caller can
/// confirm it still stands unchanged
/// immediately before renaming, and the
/// standing record itself as the merge
/// baseline (`None` when nothing, or only
/// an empty file, stands).
fn check_standing_target(
    path: &Path,
    target: &Path,
) -> Result<(Option<TargetIdentity>, Option<Box<StandingRecord>>), String> {
    let changed = || {
        format!(
            "preferences file {} changed while saving — nothing \
             was overwritten; change an option to try again",
            path.display()
        )
    };
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // The link the save resolved
            // through is gone: writing its old
            // target would save where the
            // preferences path no longer
            // points.
            if target != path {
                return Err(changed());
            }
            return Ok((None, None));
        }
        Err(e) => {
            return Err(format!(
                "preferences file {} cannot be checked: {e} — \
                 nothing was overwritten",
                path.display()
            ));
        }
        Ok(meta) if meta.file_type().is_symlink() => {
            // The save must still land where
            // the link points now.
            match std::fs::canonicalize(path) {
                Ok(now) if now == target => {}
                Ok(_) => return Err(changed()),
                Err(e) => {
                    return Err(format!(
                        "preferences file {} is a symbolic link whose \
                         target cannot be used ({e}) — the link was \
                         not overwritten; fix or remove it, then \
                         change an option to save again",
                        path.display()
                    ));
                }
            }
        }
        Ok(_) if target != path => return Err(changed()),
        Ok(_) => {}
    }
    // Identity first: a swap during the
    // load below leaves the standing file
    // with a different identity than the
    // one returned, and the caller
    // re-checks instead of renaming over
    // content it never verified.
    let identity = target_identity(target);
    match read_standing_record(target) {
        StandingRead::Loaded(record) => Ok((identity, Some(record))),
        StandingRead::Missing => Ok((identity, None)),
        StandingRead::Unusable(reason) => Err(format!(
            "{reason} — it was not overwritten; fix or remove \
             it, then change an option to save again"
        )),
    }
}

/// Write the merged record to a fresh
/// temporary file beside the target
/// (batch 42): created exclusively, 0600
/// on Unix, so a planted name or link
/// beside the target is never followed,
/// fsynced before it may be renamed over
/// the standing file. On any failure the
/// temporary file is removed and the
/// standing target stands exactly as it
/// stood.
fn write_preferences_temp(
    path: &Path,
    target: &Path,
    file_name: &std::ffi::OsStr,
    text: &str,
) -> Result<PathBuf, String> {
    static NEXT_TMP: AtomicU64 = AtomicU64::new(1);
    let mut tmp = None;
    for _ in 0..16 {
        let mut name = file_name.to_os_string();
        name.push(format!(
            ".tmp-{}-{}",
            std::process::id(),
            NEXT_TMP.fetch_add(1, Ordering::Relaxed)
        ));
        let candidate = target.with_file_name(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // Preferences can carry folder paths
            // the user chose; keep the file theirs.
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => {
                tmp = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "preferences file {} cannot be written: {e}",
                    path.display()
                ));
            }
        }
    }
    let Some((tmp_path, mut tmp_file)) = tmp else {
        return Err(format!(
            "preferences file {} cannot be written: no temporary \
             file name stood free beside it",
            path.display()
        ));
    };
    let written = tmp_file
        .write_all(text.as_bytes())
        .and_then(|()| tmp_file.sync_all());
    drop(tmp_file);
    match written {
        Ok(()) => Ok(tmp_path),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(format!(
                "preferences file {} cannot be written: {e}",
                path.display()
            ))
        }
    }
}

/// Save preferences to `path` (batch 42):
/// the session record merged over whatever
/// record then stands in the file (see
/// [`merge_standing_preferences`]), as
/// JSON, written to a fresh temporary file
/// beside the target and renamed over it,
/// so a crash or a failed write never
/// leaves a torn preferences file — the
/// standing file is either wholly the old
/// record or wholly the new one. Parent
/// folders are created. A symbolic link to
/// a regular file saves through to its
/// target, link standing (see
/// [`save_target`]).
///
/// The standing target is protected at
/// commit time, not only at startup (Dot
/// PR #59 P2): before anything is written,
/// whatever then stands at `path` is
/// re-checked (see
/// [`check_standing_target`]) and read as
/// the merge baseline, its identity
/// confirmed unchanged after the check
/// and again immediately before renaming,
/// re-checking a bounded few times if it
/// keeps changing — a file that appeared
/// or turned corrupt, unrecognized,
/// oversized, unreadable, or non-regular
/// after launch is refused and preserved,
/// never silently replaced, and unknown or
/// unrepresentable content in a record
/// another writer saved meanwhile (a newer
/// version's preference, a damaged
/// sub-value) is preserved by the merge
/// exactly as if it had stood since
/// startup. For the known preferences a
/// usable concurrent record resolves
/// last-writer-wins. The one window no
/// portable rename can close — a swap
/// between the final identity confirmation
/// and the rename itself — is that same
/// last-writer race, narrowed to that
/// instant; it cannot tear the file.
///
/// A merged record that would pass the
/// read cap refuses before the standing
/// file is touched. The written file is
/// read back through `path` and held
/// against the merged record saved, raw
/// object and projection alike: success is
/// claimed only for preferences — and
/// preserved unknown content — that stand
/// in the file as saved. On any failure
/// the temporary file is removed and the
/// reason returned — the caller must say
/// the change was not saved, never claim
/// it persisted.
pub fn save_preferences(path: &Path, prefs: &Preferences) -> Result<(), String> {
    let mut cleaned = prefs.clone();
    cleaned.autocorrect = cleaned.autocorrect.cleaned();
    if path.file_name().is_none() {
        return Err(format!(
            "preferences path {} names no file — nothing was written",
            path.display()
        ));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "preferences folder {} cannot be created: {e}",
                parent.display()
            )
        })?;
    }
    // Resolve a link to its target before
    // writing anything, and refuse a
    // non-regular or dangling target as it
    // stands now; the commit check below
    // re-verifies whatever stands then.
    let target = save_target(path)?;
    let Some(file_name) = target.file_name() else {
        return Err(format!(
            "preferences path {} names no file — nothing was written",
            path.display()
        ));
    };
    let file_name = file_name.to_os_string();
    let link_stands = |target: &Path| {
        target == path || std::fs::canonicalize(path).is_ok_and(|now| now == target)
    };
    for _ in 0..3 {
        // Protect the standing target at
        // commit time and read it as the
        // merge baseline: an unusable or
        // unrecognized target refuses here,
        // before anything is written, with
        // its bytes preserved.
        let (identity, standing) = check_standing_target(path, &target)?;
        if target_identity(&target) != identity || !link_stands(&target) {
            continue;
        }
        let merged = match &standing {
            Some(record) => merge_standing_preferences(path, record, &cleaned)?,
            None => match serde_json::to_value(&cleaned) {
                Ok(serde_json::Value::Object(map)) => map,
                Ok(_) => {
                    return Err(format!(
                        "preferences for {} could not be written: the \
                         record is not an object",
                        path.display()
                    ));
                }
                Err(e) => {
                    return Err(format!(
                        "preferences for {} could not be written: {e}",
                        path.display()
                    ));
                }
            },
        };
        let mut text = serde_json::to_string_pretty(&serde_json::Value::Object(merged.clone()))
            .map_err(|e| {
                format!(
                    "preferences for {} could not be written: {e}",
                    path.display()
                )
            })?;
        text.push('\n');
        if text.len() as u64 > MAX_PREFERENCES_BYTES {
            return Err(format!(
                "preferences for {} would be {} bytes, larger than the \
                 {MAX_PREFERENCES_BYTES}-byte limit — nothing was written",
                path.display(),
                text.len()
            ));
        }
        let tmp_path = write_preferences_temp(path, &target, &file_name, &text)?;
        // The standing file the merge was
        // based on must still stand,
        // unchanged, at the rename; if it
        // moved under the save, start over
        // against whatever stands now
        // instead of renaming over content
        // the merge never saw.
        if target_identity(&target) != identity || !link_stands(&target) {
            let _ = std::fs::remove_file(&tmp_path);
            continue;
        }
        if let Err(e) = std::fs::rename(&tmp_path, &target) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!(
                "preferences file {} cannot be replaced: {e}",
                path.display()
            ));
        }
        // Best effort: make the rename itself
        // durable. A failure here does not
        // unsave the record that now stands,
        // so it is not reported as one.
        #[cfg(unix)]
        {
            let parent = target
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            if let Ok(dir) = std::fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        return match read_standing_record(path) {
            StandingRead::Loaded(standing)
                if standing.prefs == cleaned && standing.raw == merged =>
            {
                Ok(())
            }
            _ => Err(format!(
                "preferences file {} was written but could not be read \
                 back as saved",
                path.display()
            )),
        };
    }
    Err(format!(
        "preferences file {} kept changing while saving — \
         nothing was overwritten; change an option to \
         try again",
        path.display()
    ))
}

/// An AutoCorrect command's answer, parsed
/// (batch 41): the options, the entry list,
/// and both exception lists as words — held
/// against the preferences re-read after the
/// act before the act is claimed.
type AutoCorrectAnswer = (
    Vec<(AutoCorrectOption, bool)>,
    Vec<AutoCorrectEntryRow>,
    Vec<String>,
    Vec<String>,
);

/// Font families for the toolbar dropdowns (batch 12),
/// per menu: `document` is every Latin/complex-script
/// family the shown stories' text actually resolves to
/// and `document_east_asian` every named/theme-resolved
/// East Asian family (body, headers/footers, notes, text
/// boxes — first-seen order each); `available` /
/// `available_east_asian` are every family the engine can
/// draw with (`font.list` with `all`) for the Latin /
/// East Asian menu. Deduplication is per menu, separately:
/// each available list drops only its own slot's document
/// families, so an installed family the document uses in
/// one slot only is still offered — exactly once, under
/// "All fonts" — in the other slot's menu, and a family
/// used in both slots appears in both document sections
/// and in neither available list. A family the document
/// asks for but that is not installed still appears under
/// its slot's document list, so re-applying it is never
/// impossible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontFamilies {
    pub document: Vec<String>,
    pub document_east_asian: Vec<String>,
    pub available: Vec<String>,
    pub available_east_asian: Vec<String>,
}

/// Word's font size list, as the engine steps through it
/// (`format.growFont` / `format.shrinkFont`): the size
/// dropdown offers exactly these, so a picked size and a
/// stepped size always land on the same values.
pub const FONT_SIZES: [f32; 17] = [
    8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0,
    72.0,
];

/// Paragraph alignment as seen on the page (toolbar active
/// state). Engine `Distribute` has no toolbar button and
/// reports as `Justify`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

impl Alignment {
    fn value(self) -> &'static str {
        match self {
            Alignment::Left => "left",
            Alignment::Center => "center",
            Alignment::Right => "right",
            Alignment::Justify => "justify",
        }
    }
}

/// Paragraph style on the toolbar (batch 10): Normal +
/// Heading 1–3. Any other style (List Paragraph, Title, a
/// custom style, …) reports as `Other`, so no toolbar button
/// claims to be active for a style it is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParaStyle {
    #[default]
    Normal,
    Heading1,
    Heading2,
    Heading3,
    Other,
}

impl ParaStyle {
    /// Engine command applying this style; `Other` is a
    /// report-only state and has none.
    fn command(self) -> Option<&'static str> {
        match self {
            ParaStyle::Normal => Some("para.normal"),
            ParaStyle::Heading1 => Some("para.heading1"),
            ParaStyle::Heading2 => Some("para.heading2"),
            ParaStyle::Heading3 => Some("para.heading3"),
            ParaStyle::Other => None,
        }
    }
}

/// List kind on the toolbar (batch 10), by the marker the
/// caret paragraph's own list level shows: a bullet level is
/// `Bullet`, any numbered level is `Numbered`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Numbered,
}

impl ListKind {
    fn command(self) -> &'static str {
        match self {
            ListKind::Bullet => "para.bullets",
            ListKind::Numbered => "para.numbering",
        }
    }
}

/// Find-bar state reported to the shell (batch 11): how many
/// matches the current query has in the body (`count`, the
/// highlighted/navigable scope), which one (0-based) the
/// selection currently sits on, if any, and `total` — every
/// match in every shown story (body + headers/footers/
/// footnotes/endnotes/text boxes), which is the wider scope
/// engine `edit.replaceAll` actually replaces in. The shell
/// must show `total` before Replace All whenever it exceeds
/// `count`, so a header match is never edited silently
/// (Dot PR #28 P2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindStatus {
    pub count: usize,
    pub current: Option<usize>,
    pub total: usize,
}

/// Outcome of one Replace click (batch 11), from the engine
/// `edit.replace` result: `replaced` is 0 when the selection
/// was not a match yet (the click only selected the next
/// match, Word behavior) and 1 when it replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplaceStatus {
    pub replaced: usize,
    pub remaining: usize,
    pub current: Option<usize>,
}

/// Table state at the caret (batch 13): the innermost
/// table the caret (selection focus) is in — its row and
/// grid-column counts and the caret cell's 0-based row /
/// starting grid column. `None` outside a table, so the
/// shell can disable the row/column controls honestly
/// instead of letting them fail. `col` is a grid column
/// (engine `Table::grid_col`), not the cell index in its
/// row: a row with merged cells holds fewer cell objects,
/// so the cell after a `gridSpan=2` cell starts at grid
/// column 2 while its cell index is 1 — labelling it
/// "column 2" would lie (Dot PR #30 P3). `col_span` is
/// how many grid columns the caret cell spans (1 unless
/// merged), so the shell can label a merged cell with
/// its whole column range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableState {
    pub rows: usize,
    pub cols: usize,
    pub row: usize,
    pub col: usize,
    pub col_span: usize,
}

/// Largest table the insert picker / bridge will create:
/// the engine's own insert limits (`insert.table` clamps
/// rows to 1000 and columns to 63) — the bridge refuses
/// beyond them instead of silently clamping, so a picked
/// size is the size inserted or an honest error.
pub const MAX_TABLE_ROWS: usize = 1000;
pub const MAX_TABLE_COLS: usize = 63;

/// The one picture the picture panel may act on (batch
/// 19): the single drawing object in the selection, or
/// the one at / just before a collapsed caret (where
/// `insert_image` leaves the caret), when that object
/// is a picture. `None` when there is no such object,
/// when it is not a picture, or when the selection
/// holds more than one drawing — engine `picture.size`
/// would resize every targeted drawing while
/// `picture.altText` edits only the first, so the panel
/// never offers either for a multi-object selection it
/// cannot describe honestly. Size is the displayed
/// frame in points; `alt` is the current alt text
/// (empty when none was set).
#[derive(Clone, Debug, PartialEq)]
pub struct PictureState {
    pub width_pt: f32,
    pub height_pt: f32,
    pub alt: String,
}

/// Which header/footer story the caret is editing
/// (batch 19), or `None` from
/// [`DocumentView::header_footer_kind`] when the caret
/// is in the body (or another story).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderFooterKind {
    Header,
    Footer,
}

impl HeaderFooterKind {
    pub fn label(self) -> &'static str {
        match self {
            HeaderFooterKind::Header => "header",
            HeaderFooterKind::Footer => "footer",
        }
    }
}

/// Which note story a note is (batch 21): a footnote at
/// the page bottom or an endnote at the section /
/// document end, as the engine lays them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    Footnote,
    Endnote,
}

impl NoteKind {
    pub fn label(self) -> &'static str {
        match self {
            NoteKind::Footnote => "footnote",
            NoteKind::Endnote => "endnote",
        }
    }
}

/// One footnote/endnote in the document (batch 21), from
/// the engine's pure `references.notes`: the part id,
/// its kind, and its plain text (the note-reference mark
/// itself is not text and does not appear). The order is
/// the engine's part order — creation order, which for
/// notes inserted in reading order is reading order; a
/// file's notes keep the order its parts carry, so the
/// shell must not claim these are numbered positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEntry {
    pub id: u32,
    pub kind: NoteKind,
    pub text: String,
}

/// One comment or reply (batch 21), from the engine's
/// pure `review.comments` in reading order: a reply
/// carries its parent comment's id, `resolved` is the
/// row's own flag as the engine/file reports it, and
/// `thread_resolved` is the effective thread status —
/// this row or any ancestor resolved — which every
/// label, guard, and toggle judges. The two differ
/// only in a legacy mixed-state file (a resolved root
/// over unresolved replies, Dot PR #38 r2): the row
/// still reads resolved and one toggle reopens the
/// whole thread. `anchored` is
/// false for a comment whose anchor range sits in a
/// story nothing shows (a removed header) — it still
/// exists and can be replied to, resolved, or deleted,
/// but Previous/Next cannot land on it. The text is the
/// comment's plain text; formatting inside a comment is
/// the engine's and survives edits it makes, while an
/// edit through this bridge replaces the text plainly,
/// as the engine's `review.editComment` does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentEntry {
    pub id: u32,
    pub author: String,
    pub date: String,
    pub resolved: bool,
    pub thread_resolved: bool,
    pub parent: Option<u32>,
    pub text: String,
    pub anchored: bool,
}

/// Kind of one tracked change (batch 22), as the
/// engine's pure `review.changes` reports it: a tracked
/// insertion or deletion, one end of a tracked move, a
/// formatting change, or a tracked cell merge/split.
/// `Other` keeps an engine kind this bridge does not
/// know yet honest instead of dressing it as one of
/// these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackedChangeKind {
    Insert,
    Delete,
    Format,
    MoveFrom,
    MoveTo,
    CellMerge,
    CellSplit,
    Other(String),
}

impl TrackedChangeKind {
    pub fn label(&self) -> &str {
        match self {
            TrackedChangeKind::Insert => "Inserted",
            TrackedChangeKind::Delete => "Deleted",
            TrackedChangeKind::Format => "Formatted",
            TrackedChangeKind::MoveFrom => "Moved from",
            TrackedChangeKind::MoveTo => "Moved to",
            TrackedChangeKind::CellMerge => "Merged cells",
            TrackedChangeKind::CellSplit => "Split cells",
            TrackedChangeKind::Other(kind) => kind,
        }
    }
}

/// One tracked change in the body (batch 22), from the
/// engine's pure `review.changes` in reading order —
/// the Reviewing Pane list. Style-definition changes
/// sit at the document start, as Word shows them.
/// Changes in headers, footers, notes, and comments are
/// not in this list (the engine list is body-anchored);
/// Accept All / Reject All still resolve those, which
/// the shell label must not claim the list covers.
/// `text` is the changed range's plain text (empty for
/// a paragraph-mark or cell change); `description` is
/// the engine's own wording for a formatting or move
/// change ("Bold", "Moved to"), `None` otherwise.
/// `start`/`end` are the change's range: a
/// style-definition change's range is collapsed at the
/// document start, so two style revisions share the
/// exact anchor and only their place in this list (and
/// author/description) tells them apart — selection
/// equality alone cannot (Dot PR #39 P2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedChange {
    pub kind: TrackedChangeKind,
    pub author: String,
    pub date: String,
    pub text: String,
    pub description: Option<String>,
    pub start: Pos,
    pub end: Pos,
}

/// The bridge's mirror of the engine's navigated-change
/// target (Dot PR #39 P2): which entry of
/// [`DocumentView::tracked_changes`] Next/Previous or a
/// move-only Accept/Reject landed on, when that entry's
/// range is collapsed (a style revision at the document
/// start, a table/cell change at a cell start) so the
/// selection alone cannot say which change Accept will
/// resolve. The engine remembers the same target
/// internally but does not expose it, so the bridge
/// records the identity it navigated to, fenced to the
/// exact content revision, selection, and list entry it
/// was armed against; any other selection move or
/// mutation forgets it, exactly as the engine forgets
/// its own.
#[derive(Clone, Debug)]
struct ChangeTarget {
    index: usize,
    entry: TrackedChange,
    selection: Selection,
    content_revision: u64,
}

/// What one Accept/Reject did (batch 22). The engine
/// command resolves the change at the selection — or,
/// with no change there, only moves to the next one,
/// like Word. Those are different outcomes and the
/// shell must not claim a resolution for a move:
/// `MovedToChange` is pure navigation (no dirty flag,
/// no content-revision bump, no undo step, redo kept),
/// and `NoChange` changed nothing at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackedResolve {
    Resolved,
    MovedToChange,
    NoChange,
}

/// One heading a link can point at (batch 23), from the
/// engine's pure `link.targets`: its body block (the
/// identity `insert.link`'s `heading` parameter takes),
/// its level (1–9), and its text. Headings inside
/// tables are not listed — the engine's Place in This
/// Document list is body-block anchored, and the shell
/// must not claim it covers those.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingTarget {
    pub block: usize,
    pub level: u8,
    pub text: String,
}

/// Where a link in this document can point (batch 23),
/// from the engine's pure `link.targets`: the headings
/// and the visible bookmarks (hidden `_Toc`/`_Ref`
/// names are the engine's own and never listed). The
/// top of the document is always a target and needs no
/// entry here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkTargets {
    pub headings: Vec<HeadingTarget>,
    pub bookmarks: Vec<String>,
}

/// What a new or edited hyperlink points at (batch 23):
/// an address, or a place in this document — the top,
/// a named bookmark, or a heading by body block (the
/// engine gives the heading a hidden `_Toc` bookmark,
/// as Word does).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkDestination {
    Url(String),
    Top,
    Bookmark(String),
    Heading(usize),
}

impl LinkDestination {
    /// The address this destination writes, when it is
    /// known without running a command. A heading's
    /// address names a `_Toc` bookmark the engine may
    /// still have to create, so it is `None` here.
    fn address(&self) -> Option<String> {
        match self {
            LinkDestination::Url(url) => Some(url.trim().to_string()),
            LinkDestination::Top => Some("#_top".to_string()),
            LinkDestination::Bookmark(name) => Some(format!("#{}", name.trim())),
            LinkDestination::Heading(_) => None,
        }
    }
}

/// The hyperlink on the selection (batch 23), read
/// from the runs themselves — engine `format.state`
/// does not report links. `One` is the uniform address
/// (a collapsed caret reports the link of the character
/// at or just before it, so Ctrl+K inside a link shows
/// that link); `Mixed` is a selection carrying more
/// than one address, or linked and unlinked text
/// together — never the first run's address dressed up
/// as the whole selection's. A `HYPERLINK` field's
/// result is not a run link and reads as `None` here;
/// the panel says links are run hyperlinks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    None,
    One(String),
    Mixed,
}

/// Caption number format (batch 24), exactly the
/// engine's `references.caption` `format` values (the
/// `SEQ` field's `\*` switch): 1, 2, 3 / a, b, c /
/// A, B, C / i, ii, iii / I, II, III.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptionFormat {
    #[default]
    Arabic,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
}

impl CaptionFormat {
    pub const ALL: [CaptionFormat; 5] = [
        CaptionFormat::Arabic,
        CaptionFormat::LowerLetter,
        CaptionFormat::UpperLetter,
        CaptionFormat::LowerRoman,
        CaptionFormat::UpperRoman,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CaptionFormat::Arabic => "1, 2, 3",
            CaptionFormat::LowerLetter => "a, b, c",
            CaptionFormat::UpperLetter => "A, B, C",
            CaptionFormat::LowerRoman => "i, ii, iii",
            CaptionFormat::UpperRoman => "I, II, III",
        }
    }

    fn value(self) -> &'static str {
        match self {
            CaptionFormat::Arabic => "ARABIC",
            CaptionFormat::LowerLetter => "alphabetic",
            CaptionFormat::UpperLetter => "ALPHABETIC",
            CaptionFormat::LowerRoman => "roman",
            CaptionFormat::UpperRoman => "ROMAN",
        }
    }
}

/// One caption to insert (batch 24), the engine's
/// `references.caption` parameters: label (Figure /
/// Table / Equation / a label of the user's own),
/// caption text after the number, below or above the
/// caret paragraph / table / object, label excluded
/// or not, number format, and an optional chapter
/// number (heading level 1–9 + separator).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptionOptions {
    pub label: String,
    pub text: String,
    pub above: bool,
    pub exclude_label: bool,
    pub format: CaptionFormat,
    pub chapter: Option<u8>,
    pub separator: String,
}

impl Default for CaptionOptions {
    fn default() -> Self {
        Self {
            label: "Figure".to_string(),
            text: String::new(),
            above: false,
            exclude_label: false,
            format: CaptionFormat::Arabic,
            chapter: None,
            separator: "-".to_string(),
        }
    }
}

/// What a cross-reference points at (batch 24), the
/// engine's `insert.crossReference` `to` kinds:
/// headings, visible bookmarks, or the captions using
/// one label (Figure / Table / Equation / a custom
/// label, by the engine's `label:<Name>` exact-label
/// match — its `figure` / `table` / `equation` kinds
/// prefix-match the caption text instead, so a
/// `Figurehead` caption or an exclude-label caption
/// would be claimed or missed wrongly).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrossRefKind {
    Heading,
    Bookmark,
    Caption(String),
}

impl CrossRefKind {
    fn value(&self) -> String {
        match self {
            CrossRefKind::Heading => "heading".to_string(),
            CrossRefKind::Bookmark => "bookmark".to_string(),
            CrossRefKind::Caption(label) => format!("label:{label}"),
        }
    }

    pub fn label(&self) -> String {
        match self {
            CrossRefKind::Heading => "Heading".to_string(),
            CrossRefKind::Bookmark => "Bookmark".to_string(),
            CrossRefKind::Caption(label) => label.clone(),
        }
    }
}

/// What a cross-reference shows (batch 24): the
/// target's whole text, its page number (`PAGEREF`),
/// or — captions only — its label and number (the
/// text before the caption's colon). Word's
/// above/below is not offered: the engine writes it
/// as a plain `REF` result with no `\p` switch, so
/// the next field update would replace "above" with
/// the target's whole text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrossRefShow {
    #[default]
    Text,
    Page,
    Number,
}

impl CrossRefShow {
    pub fn label(self) -> &'static str {
        match self {
            CrossRefShow::Text => "Entire caption / text",
            CrossRefShow::Page => "Page number",
            CrossRefShow::Number => "Only label and number",
        }
    }

    fn value(self) -> &'static str {
        match self {
            CrossRefShow::Text => "text",
            CrossRefShow::Page => "page",
            CrossRefShow::Number => "number",
        }
    }
}

/// Tab leader before a generated list's page numbers
/// (batch 25), exactly the engine's `tabLeader` values
/// for `references.tableOfFigures` / `references.index`
/// (its `leader` parse: anything else would silently
/// become dot, so the choice is an enum, never a string
/// the panel could mistype).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListTabLeader {
    #[default]
    Dot,
    Hyphen,
    Underscore,
    None,
}

impl ListTabLeader {
    pub const ALL: [ListTabLeader; 4] = [
        ListTabLeader::Dot,
        ListTabLeader::Hyphen,
        ListTabLeader::Underscore,
        ListTabLeader::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ListTabLeader::Dot => "Dot",
            ListTabLeader::Hyphen => "Hyphen",
            ListTabLeader::Underscore => "Underscore",
            ListTabLeader::None => "None",
        }
    }

    fn value(self) -> &'static str {
        match self {
            ListTabLeader::Dot => "dot",
            ListTabLeader::Hyphen => "hyphen",
            ListTabLeader::Underscore => "underscore",
            ListTabLeader::None => "none",
        }
    }
}

/// One table of figures to insert (batch 25), the
/// engine's `references.tableOfFigures` parameters: the
/// caption label it lists (`TOC \c "<label>"`, or
/// `\a` without label and number), page numbers or not
/// (`\n`), right-aligned with a tab leader or right
/// after the text (`\p " "`). The engine writes no
/// title paragraph for it, so none is offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiguresOptions {
    pub label: String,
    pub include_label: bool,
    pub page_numbers: bool,
    pub right_align: bool,
    pub leader: ListTabLeader,
}

impl Default for FiguresOptions {
    fn default() -> Self {
        Self {
            label: "Figure".to_string(),
            include_label: true,
            page_numbers: true,
            right_align: true,
            leader: ListTabLeader::Dot,
        }
    }
}

/// The tables of figures the document holds (batch 25),
/// as the panel heading reports them: the caption
/// labels the main-text tables list (the `TOC \c`/`\a`
/// argument, in document order, one per table), and
/// whether a generated list stands where the engine's
/// rebuild cannot reach it — in a table, text box,
/// header, or footer, nested in another field, or a
/// range field following text in its paragraph — or
/// locked, so an insert/update that rebuilds every
/// generated list would leave it stale or rewrite a
/// locked result. Either blocks insert/update with
/// the reason (see
/// [`DocumentView::generated_list_blocker`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FiguresState {
    pub labels: Vec<String>,
    pub unreachable: bool,
    pub locked: bool,
}

/// How index subentries are laid out (batch 25), the
/// engine's `references.index` `type`: indented under
/// their main entry, or run in on its line (`INDEX \r`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IndexType {
    #[default]
    Indented,
    RunIn,
}

impl IndexType {
    pub fn label(self) -> &'static str {
        match self {
            IndexType::Indented => "Indented",
            IndexType::RunIn => "Run-in",
        }
    }

    fn value(self) -> &'static str {
        match self {
            IndexType::Indented => "indented",
            IndexType::RunIn => "runIn",
        }
    }
}

/// The index to insert, or the settings to give the
/// index that stands (batch 25), the engine's
/// `references.index` parameters: type, columns 1–4
/// (more than one puts the entries in a continuous
/// section of their own, as Word), right-aligned page
/// numbers with a tab leader or after a comma, and
/// letter headings (`INDEX \h "A"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexOptions {
    pub kind: IndexType,
    pub columns: u8,
    pub right_align: bool,
    pub leader: ListTabLeader,
    pub headings: bool,
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            kind: IndexType::Indented,
            columns: 1,
            right_align: true,
            leader: ListTabLeader::Dot,
            headings: true,
        }
    }
}

/// The index the document holds (batch 25): none, one
/// in the main text the panel's insert-settings/update
/// would rebuild, or one only where the engine cannot
/// rebuild it (see [`FiguresState`]) — the heading and
/// buttons never claim the last as present-and-updatable.
/// `marked` counts the `XE` entry marks in the body,
/// the entries an insert/update would collect; marks
/// in headers/notes are not collected and not counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexState {
    pub present: bool,
    pub unreachable: bool,
    pub locked: bool,
    pub marked: usize,
}

/// One index entry to mark (batch 25), the engine's
/// `references.markEntry` parameters: main entry and
/// optional subentry (`XE "Main:Sub"`), a cross-reference
/// (`\t "See …"`) or a page-range bookmark (`\r`) —
/// never both, the engine would silently drop the
/// bookmark — bold/italic page number (`\b`/`\i`), and
/// Mark All (the first whole-word, same-case match of
/// the selection's text, or of the entry at a caret, in
/// every body paragraph that does not already carry
/// this entry).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexEntryOptions {
    pub entry: String,
    pub subentry: String,
    pub cross_reference: String,
    pub bookmark: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub all: bool,
}

/// The table of authorities the document holds
/// (batch 27): how many stand in the main text where
/// the rebuild reaches them, the same locked /
/// unreachable blockers as the other generated lists
/// (see [`FiguresState`]), and the marked citations
/// the table collects — distinct `TA` entries in the
/// body in first-marked order, each with its mark
/// count, parsed exactly as the engine's rebuild
/// parses them (the first quoted string of a `TA…`
/// field; category and short-form switches are not
/// grouped or shown separately, because the engine
/// does not group by them). Marks in headers,
/// footers, and notes are not collected and not
/// counted; marks in table cells are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthoritiesState {
    pub present: usize,
    pub unreachable: bool,
    pub locked: bool,
    pub marked: usize,
    pub entries: Vec<(String, usize)>,
}

/// How the equations panel reads its field (batch
/// 28): Word's UnicodeMath linear format, or LaTeX.
/// An enum, never a string the panel could mistype
/// into the other parser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EquationFormat {
    #[default]
    Linear,
    Latex,
}

impl EquationFormat {
    /// The engine's `equation.inputFormat` name.
    pub fn name(self) -> &'static str {
        match self {
            EquationFormat::Linear => "unicode",
            EquationFormat::Latex => "latex",
        }
    }
}

/// The equation at the caret (batch 28), exactly the
/// engine's targeting (`equation.get`): the one being
/// edited, else one the caret stands on or just
/// after, else a selection holding exactly one.
/// `linear` is the equation's linear text as the
/// engine keeps it; `linear_form` is whether it
/// stands in linear (unbuilt) form; `numbered` is
/// whether it carries an automatic equation number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquationAtCaret {
    pub linear: String,
    pub display: bool,
    pub linear_form: bool,
    pub numbered: bool,
}

/// The equations the document holds (batch 28):
/// `total` / `display` count the body, table cells
/// included — equations in headers, footers, and
/// notes are not counted, and the heading says
/// "in the body" — plus the equation at the caret,
/// wherever it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquationState {
    pub total: usize,
    pub display: usize,
    pub at_caret: Option<EquationAtCaret>,
}

/// The built-in equations the panel offers (batch
/// 28): engine `insert.equation` `builtin` ids with
/// the engine gallery's labels, a subset of its
/// fourteen — the panel note and docs say so, and a
/// bridge test inserts every one, so an id the
/// engine does not know cannot stand here.
pub const EQUATION_BUILTINS: [(&str, &str); 6] = [
    ("pythagoras", "Sides of a right triangle"),
    ("quadratic", "Roots of ax²+bx+c"),
    ("binomial", "Binomial expansion of (x+a)ⁿ"),
    ("euler", "Euler's identity"),
    ("derivative", "Derivative as a limit"),
    ("gaussian", "Integral of e^(−x²)"),
];

/// A mail-merge document kind (batch 29), exactly
/// the engine's six `mailings.start` kinds — an enum,
/// never a string the panel could mistype. The panel
/// offers Letters / Directory / Normal; the other
/// three can stand in engine session state (another
/// host set them) and are reported as they are, but
/// Finish refuses them here: envelopes, labels, and
/// e-mail merge are not wired in this frontend, and
/// finishing them as letters would be a false claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailMergeKind {
    Letters,
    Emails,
    Envelopes,
    Labels,
    Directory,
    Normal,
}

impl MailMergeKind {
    /// The engine's `mailings.start` name.
    pub fn name(self) -> &'static str {
        match self {
            MailMergeKind::Letters => "letters",
            MailMergeKind::Emails => "emails",
            MailMergeKind::Envelopes => "envelopes",
            MailMergeKind::Labels => "labels",
            MailMergeKind::Directory => "directory",
            MailMergeKind::Normal => "normal",
        }
    }

    /// The panel's label for the kind.
    pub fn label(self) -> &'static str {
        match self {
            MailMergeKind::Letters => "Letters",
            MailMergeKind::Emails => "E-mail messages",
            MailMergeKind::Envelopes => "Envelopes",
            MailMergeKind::Labels => "Labels",
            MailMergeKind::Directory => "Directory",
            MailMergeKind::Normal => "Normal document",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "letters" => Some(MailMergeKind::Letters),
            "emails" => Some(MailMergeKind::Emails),
            "envelopes" => Some(MailMergeKind::Envelopes),
            "labels" => Some(MailMergeKind::Labels),
            "directory" => Some(MailMergeKind::Directory),
            "normal" => Some(MailMergeKind::Normal),
            _ => None,
        }
    }
}

/// The mail merge that stands (batch 29): the kind
/// (`None` until Start Mail Merge chooses one — the
/// engine session starts with none, and the heading
/// says so), the recipient list's fields and how many
/// records merge (`records`, after any filter another
/// host set) of how many the list holds
/// (`source_records`), whether Preview Results is
/// effectively on (the engine flag with records to
/// show) and the record it shows (1-based, 0 with no
/// records), the distinct recipient columns the
/// document reads in body, headers, and footers in
/// first-used order — direct `MERGEFIELD` names
/// plus the column each `IF` / `NEXTIF` / `SKIPIF`
/// rule tests — which of those the recipient list
/// cannot fill (`unknown_fields`, by the engine's
/// column match: case-insensitive, underscores for spaces
/// only when unambiguous), and whether any merge
/// field at all stands (`has_merge_fields`, address
/// block / greeting line / rules included).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailMergeState {
    pub kind: Option<MailMergeKind>,
    pub fields: Vec<String>,
    pub records: usize,
    pub source_records: usize,
    pub preview: bool,
    pub record: usize,
    pub doc_fields: Vec<String>,
    pub unknown_fields: Vec<String>,
    pub has_merge_fields: bool,
}

/// The preview standing at one undo-history
/// position (batch 29, Dot PR #46): whether Preview
/// Results was on, the current record (0-based, as
/// the engine holds it), and which recipient list
/// stood then (a generation the bridge bumps on
/// every load, since loading recipients is session
/// state with no undo step of its own). The engine's
/// undo snapshots hold the document and selection
/// only, so without this mirror undoing a record
/// navigation restored the earlier record's field
/// results in the body while the heading and a
/// current-record Finish kept naming the later
/// record. Keyed by the engine's undo mark in
/// [`DocumentView`]; restored on undo/redo, and
/// re-shown from the standing list when the list
/// has been reloaded since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MergePreviewAt {
    preview: bool,
    record: usize,
    recipients_generation: u64,
}

/// What selecting recipients did (batch 29): the list
/// loaded (its fields, record count, and the sheet it
/// came from for a workbook), or a workbook with
/// several sheets loaded nothing and named them, so
/// the panel can offer the choice instead of claiming
/// a list that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailMergeRecipients {
    Loaded {
        fields: Vec<String>,
        records: usize,
        sheet: Option<String>,
    },
    ChooseSheet(Vec<String>),
}

/// A mail-merge rule the panel inserts (batch 29):
/// only the two that need no further input. `IF` /
/// `SKIPIF` / `NEXTIF` need a field, a comparison,
/// and texts this panel does not collect, so they
/// are not offered; fields already in a document
/// still preview and finish by the engine's rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailMergeRule {
    Next,
    MergeRec,
}

impl MailMergeRule {
    /// The engine's `mailings.rules` name.
    pub fn name(self) -> &'static str {
        match self {
            MailMergeRule::Next => "NEXT",
            MailMergeRule::MergeRec => "MERGEREC",
        }
    }
}

/// Which pages a print job holds (batch 30), the
/// engine's print-plan `range` — an enum, never a
/// string the panel could mistype. `Current` is the
/// caret (focus) page, even when a selection spans
/// pages away from it in either direction — not the
/// selection's first page, which is what the
/// engine's own `current` resolves to (its
/// `current_pages` is the ordered selection span),
/// so the bridge resolves the caret page itself in
/// [`DocumentView::print_to_pdf`]. `Selection` is
/// every page the selection touches, ordered; at a
/// collapsed caret that is the caret page, and the
/// panel says so instead of claiming a selection
/// stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintRange {
    #[default]
    All,
    Current,
    Selection,
    Custom,
}

impl PrintRange {
    pub const ALL: [PrintRange; 4] = [
        PrintRange::All,
        PrintRange::Current,
        PrintRange::Selection,
        PrintRange::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PrintRange::All => "All pages",
            PrintRange::Current => "Current page",
            PrintRange::Selection => "Selection pages",
            PrintRange::Custom => "Custom pages",
        }
    }

    fn value(self) -> &'static str {
        match self {
            PrintRange::All => "all",
            PrintRange::Current => "current",
            PrintRange::Selection => "selection",
            PrintRange::Custom => "custom",
        }
    }
}

/// Odd/even page filter of a print job (batch 30),
/// the engine's print-plan `parity`, applied after
/// the range. A filter that leaves no page refuses
/// in the engine and writes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintParity {
    #[default]
    All,
    Odd,
    Even,
}

impl PrintParity {
    pub const ALL: [PrintParity; 3] = [PrintParity::All, PrintParity::Odd, PrintParity::Even];

    pub fn label(self) -> &'static str {
        match self {
            PrintParity::All => "All",
            PrintParity::Odd => "Odd only",
            PrintParity::Even => "Even only",
        }
    }

    fn value(self) -> &'static str {
        match self {
            PrintParity::All => "all",
            PrintParity::Odd => "odd",
            PrintParity::Even => "even",
        }
    }
}

/// Pages imposed on one sheet side (batch 30), the
/// engine's `pagesPerSheet`: 1/2/4/6/9/16-up or a
/// booklet (reverse booklet for right-to-left
/// binding). Imposition shapes the PDF only; it
/// never changes the document's page setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PagesPerSheet {
    #[default]
    One,
    Two,
    Four,
    Six,
    Nine,
    Sixteen,
    Booklet,
    BookletReverse,
}

impl PagesPerSheet {
    pub const ALL: [PagesPerSheet; 8] = [
        PagesPerSheet::One,
        PagesPerSheet::Two,
        PagesPerSheet::Four,
        PagesPerSheet::Six,
        PagesPerSheet::Nine,
        PagesPerSheet::Sixteen,
        PagesPerSheet::Booklet,
        PagesPerSheet::BookletReverse,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PagesPerSheet::One => "1 page per sheet",
            PagesPerSheet::Two => "2 pages per sheet",
            PagesPerSheet::Four => "4 pages per sheet",
            PagesPerSheet::Six => "6 pages per sheet",
            PagesPerSheet::Nine => "9 pages per sheet",
            PagesPerSheet::Sixteen => "16 pages per sheet",
            PagesPerSheet::Booklet => "Booklet",
            PagesPerSheet::BookletReverse => "Booklet (reverse)",
        }
    }

    fn value(self) -> serde_json::Value {
        match self {
            PagesPerSheet::One => serde_json::json!(1),
            PagesPerSheet::Two => serde_json::json!(2),
            PagesPerSheet::Four => serde_json::json!(4),
            PagesPerSheet::Six => serde_json::json!(6),
            PagesPerSheet::Nine => serde_json::json!(9),
            PagesPerSheet::Sixteen => serde_json::json!(16),
            PagesPerSheet::Booklet => serde_json::json!("booklet"),
            PagesPerSheet::BookletReverse => serde_json::json!("bookletReverse"),
        }
    }
}

/// Paper a print job scales every page to (batch
/// 30): exactly the engine's standard paper names,
/// in its order. `None` in [`PrintSettings`] prints
/// at the document's own page sizes. Scaling is the
/// PDF's; the document keeps its size.
pub const PRINT_PAPERS: [&str; 12] = [
    "Letter",
    "Legal",
    "Executive",
    "A3",
    "A4",
    "A5",
    "B4 (JIS)",
    "B5 (JIS)",
    "Tabloid",
    "Statement",
    "Envelope #10",
    "Envelope DL",
];

/// One print job's settings (batch 30), as the
/// panel holds them. This frontend prints to a PDF
/// file — no printer, duplex, or tray is wired, and
/// the panel says so — so every setting here is one
/// the engine's print plan shapes the PDF with:
/// range, parity, copies, collation, imposition,
/// paper scaling, and Print Markup. `pages` is the
/// custom range text (`1-3, 5`, `8-`, `-3`), read
/// only for [`PrintRange::Custom`]; the engine
/// parses it, sorts it into document order, and
/// drops repeats. `markup` is this job's Print
/// Markup choice; the session preference it starts
/// from is [`PrintState::print_markup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintSettings {
    pub range: PrintRange,
    pub pages: String,
    pub parity: PrintParity,
    pub copies: u32,
    pub collate: bool,
    pub pages_per_sheet: PagesPerSheet,
    pub paper: Option<String>,
    pub markup: bool,
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            range: PrintRange::All,
            pages: String::new(),
            parity: PrintParity::All,
            copies: 1,
            collate: true,
            pages_per_sheet: PagesPerSheet::One,
            paper: None,
            markup: false,
        }
    }
}

/// What the print panel shows (batch 30): the page
/// count and the caret/selection pages in the job's
/// print layout (1-based; `caret_page` is 0 only if
/// the document somehow has no pages), whether a
/// selection stands, the Print Markup choice the
/// counts were read under, and whether the document
/// is dirty — printing to PDF is not a save, so a
/// dirty document stays dirty and the heading says
/// so. `caret_page` is the focus end's page: with a
/// forward cross-page selection it is the span's
/// last page, with a reverse one its first — never
/// dressed up as the span's first page either way.
/// `selection_first_page`/`selection_last_page` are
/// the ordered span both directions share. The
/// counts describe the print layout, not the screen
/// (Dot PR #62 P2): hidden text shown on screen by
/// its formatting mark, field codes, proofing, and
/// tracked deletions the job leaves out all move the
/// screen pagination, and a heading read there named
/// pages the PDF does not hold — Current, Selection,
/// and a typed custom range all resolve against the
/// print layout, so the indication stands there too,
/// under the same Markup choice the job will carry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrintState {
    pub pages: usize,
    pub caret_page: usize,
    pub selection_first_page: usize,
    pub selection_last_page: usize,
    pub has_selection: bool,
    pub print_markup: bool,
    pub dirty: bool,
}

/// What a print-to-PDF job wrote (batch 30), from
/// the engine's print plan: distinct pages chosen
/// before copies, copies, the plan's page count
/// (chosen × copies, before imposition folds them
/// onto sheets), and the file size. The status
/// reports these, never the panel's guess.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrintOutcome {
    pub chosen: usize,
    pub copies: u32,
    pub plan_pages: usize,
    pub bytes: usize,
}

/// A field the fields panel inserts with one click
/// (batch 31): exactly the engine `insert.field`
/// instruction, never a string the panel could
/// mistype. The result is the engine's — inserting
/// updates the caret story's fields, so a PAGE field
/// shows its page and an AUTHOR field the document
/// author, not a placeholder this bridge invents.
/// Anything else is the custom-code field, validated
/// the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Page,
    NumPages,
    Date,
    Time,
    Author,
    Title,
    FileName,
    SectionPages,
}

impl FieldKind {
    pub const ALL: [FieldKind; 8] = [
        FieldKind::Page,
        FieldKind::NumPages,
        FieldKind::Date,
        FieldKind::Time,
        FieldKind::Author,
        FieldKind::Title,
        FieldKind::FileName,
        FieldKind::SectionPages,
    ];

    /// The engine field instruction this kind inserts.
    pub fn instr(self) -> &'static str {
        match self {
            FieldKind::Page => "PAGE",
            FieldKind::NumPages => "NUMPAGES",
            FieldKind::Date => "DATE",
            FieldKind::Time => "TIME",
            FieldKind::Author => "AUTHOR",
            FieldKind::Title => "TITLE",
            FieldKind::FileName => "FILENAME",
            FieldKind::SectionPages => "SECTIONPAGES",
        }
    }

    /// The panel button's label.
    pub fn label(self) -> &'static str {
        match self {
            FieldKind::Page => "Page number",
            FieldKind::NumPages => "Page count",
            FieldKind::Date => "Date",
            FieldKind::Time => "Time",
            FieldKind::Author => "Author",
            FieldKind::Title => "Title",
            FieldKind::FileName => "File name",
            FieldKind::SectionPages => "Section pages",
        }
    }
}

/// One field the selection holds (batch 31), from
/// the engine's pure `fields.selected`: its
/// instruction, whether updates leave its result
/// alone (`locked`), whether it is a range field
/// (start/end markers around ordinary content, as a
/// citation is) rather than a simple field, and —
/// simple fields only — whether it currently shows
/// its code instead of its result. The engine's
/// selection rule is its own: fields starting inside
/// a selection, else the simple field beside the
/// caret, else the innermost range field around it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectedField {
    pub instr: String,
    pub locked: bool,
    pub range: bool,
    pub code: bool,
}

/// What the fields panel shows (batch 31): how many
/// fields stand in the body and how many of those
/// are locked — counted from the body itself,
/// generated lists, captions, and cross-references
/// included, because they are fields too and the
/// heading must not claim a smaller document — the
/// fields the selection holds, and whether every
/// simple field is showing its code (the session's
/// View › Field Codes, a view preference, not part
/// of the document). Fields in headers, footers,
/// notes, and text boxes are not in the body count;
/// the selected list still names one the caret
/// stands in there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldsState {
    pub body_fields: usize,
    pub body_locked: usize,
    pub selected: Vec<SelectedField>,
    pub field_codes: bool,
}

/// A form content control the forms panel inserts
/// with one click (batch 32): exactly the engine's
/// `developer.*` insert commands, never a string the
/// panel could mistype. `RepeatingSectionItem` is
/// never inserted on its own — the engine makes one
/// inside a repeating section — but the caret can
/// stand in one, and the panel must name it honestly
/// instead of calling it the section around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormControlKind {
    RichText,
    PlainText,
    Picture,
    BuildingBlock,
    CheckBox,
    ComboBox,
    DropDown,
    DatePicker,
    RepeatingSection,
    RepeatingSectionItem,
}

impl FormControlKind {
    pub const ALL: [FormControlKind; 9] = [
        FormControlKind::RichText,
        FormControlKind::PlainText,
        FormControlKind::Picture,
        FormControlKind::BuildingBlock,
        FormControlKind::CheckBox,
        FormControlKind::ComboBox,
        FormControlKind::DropDown,
        FormControlKind::DatePicker,
        FormControlKind::RepeatingSection,
    ];

    /// The engine insert command, or `None` for the
    /// repeating-section item the engine creates.
    pub fn command(self) -> Option<&'static str> {
        Some(match self {
            FormControlKind::RichText => "developer.richText",
            FormControlKind::PlainText => "developer.plainText",
            FormControlKind::Picture => "developer.picture",
            FormControlKind::BuildingBlock => "developer.buildingBlock",
            FormControlKind::CheckBox => "developer.checkBox",
            FormControlKind::ComboBox => "developer.comboBox",
            FormControlKind::DropDown => "developer.dropDown",
            FormControlKind::DatePicker => "developer.datePicker",
            FormControlKind::RepeatingSection => "developer.repeatingSection",
            FormControlKind::RepeatingSectionItem => return None,
        })
    }

    /// The engine's type name (`developer.control`'s
    /// `type`), which is not always the command name:
    /// a date picker reports `date`.
    pub fn name(self) -> &'static str {
        match self {
            FormControlKind::RichText => "richText",
            FormControlKind::PlainText => "plainText",
            FormControlKind::Picture => "picture",
            FormControlKind::BuildingBlock => "buildingBlock",
            FormControlKind::CheckBox => "checkBox",
            FormControlKind::ComboBox => "comboBox",
            FormControlKind::DropDown => "dropDown",
            FormControlKind::DatePicker => "date",
            FormControlKind::RepeatingSection => "repeatingSection",
            FormControlKind::RepeatingSectionItem => "repeatingSectionItem",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain([FormControlKind::RepeatingSectionItem])
            .find(|kind| kind.name() == name)
    }

    /// The panel button's label.
    pub fn label(self) -> &'static str {
        match self {
            FormControlKind::RichText => "Rich text",
            FormControlKind::PlainText => "Plain text",
            FormControlKind::Picture => "Picture",
            FormControlKind::BuildingBlock => "Building block",
            FormControlKind::CheckBox => "Check box",
            FormControlKind::ComboBox => "Combo box",
            FormControlKind::DropDown => "Drop-down",
            FormControlKind::DatePicker => "Date picker",
            FormControlKind::RepeatingSection => "Repeating section",
            FormControlKind::RepeatingSectionItem => "Repeating section item",
        }
    }

    /// Whether this kind holds a list to choose from.
    pub fn is_list(self) -> bool {
        matches!(self, FormControlKind::ComboBox | FormControlKind::DropDown)
    }
}

/// One entry of a combo box / drop-down list (batch
/// 32): what the reader sees and the value a program
/// reads, which an imported control may keep apart —
/// the panel chooses by position, so two entries with
/// one display still choose the one clicked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormItem {
    pub display: String,
    pub value: String,
}

/// The content control at the caret (batch 32), from
/// the engine's pure `developer.control`: its kind,
/// title and tag, the two locks (contents cannot be
/// edited / the control cannot be deleted), whether
/// it is temporary (Word removes it when its content
/// is edited) or block-level, whether it still shows
/// its placeholder, and the kind's own state — plain
/// text's multi-line flag, a check box's tick, a
/// list's entries and last chosen value, a date
/// picker's stored date and display format. Fields
/// the kind does not have stand at their defaults;
/// the panel reads only the ones the kind names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormControl {
    pub kind: FormControlKind,
    pub title: String,
    pub tag: String,
    pub lock_delete: bool,
    pub lock_edit: bool,
    pub temporary: bool,
    pub block: bool,
    pub showing_placeholder: bool,
    pub placeholder: String,
    pub text: String,
    pub multi_line: Option<bool>,
    pub checked: Option<bool>,
    pub items: Vec<FormItem>,
    pub value: String,
    pub date: String,
    pub format: String,
}

/// What the forms panel shows (batch 32): how many
/// content controls stand in the body — nested ones
/// and repeating-section items included, because
/// they are controls too and the heading must not
/// claim a smaller document — the control at the
/// caret by the engine's own rule (the innermost
/// around it, or the one whose marker it stands
/// beside), and whether Design Mode frames the
/// body's controls. Controls in headers, footers,
/// notes, and text boxes are not in the body count;
/// the at-caret control still names one the caret
/// stands in there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormsState {
    pub body_controls: usize,
    pub at_caret: Option<FormControl>,
    pub design_mode: bool,
}

/// The properties the forms panel applies to the
/// control at the caret (batch 32, engine
/// `developer.properties`): title, tag, the two
/// locks, and temporary always; the placeholder,
/// plain text's multi-line flag, and a date picker's
/// display format only when given — `None` leaves
/// what stands, and the bridge refuses a flag the
/// kind does not have instead of letting the engine
/// ignore it behind a success claim. List entries
/// are their own apply (see
/// [`DocumentView::set_form_items`]), so retitling a
/// list can never rewrite its entries' values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormProperties {
    pub title: String,
    pub tag: String,
    pub lock_delete: bool,
    pub lock_edit: bool,
    pub temporary: bool,
    pub placeholder: Option<String>,
    pub multi_line: Option<bool>,
    pub format: Option<String>,
}

/// Severity of one accessibility-checker finding
/// (batch 33), exactly the engine's `kind` values.
/// An engine kind this bridge does not know stands
/// as `Other` under its own name — never dressed as
/// a tip, which would understate it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum A11yKind {
    Error,
    Warning,
    Tip,
    Other(String),
}

impl A11yKind {
    pub fn label(&self) -> &str {
        match self {
            A11yKind::Error => "Error",
            A11yKind::Warning => "Warning",
            A11yKind::Tip => "Tip",
            A11yKind::Other(kind) => kind,
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "error" => A11yKind::Error,
            "warning" => A11yKind::Warning,
            "tip" => A11yKind::Tip,
            other => A11yKind::Other(other.to_string()),
        }
    }
}

/// One accessibility-checker finding (batch 33),
/// from the engine's pure `file.accessibility`:
/// its severity, the engine's rule name, the issue
/// and fix wording as the engine states them, and
/// whether it stands somewhere the caret can go
/// (`navigable`) and whether the engine offers a
/// one-click fix this bridge will run
/// (`action_label`). The raw engine item rides
/// along privately: a jump or a fix re-runs the
/// checker and acts only when the item at the
/// clicked index is still exactly this one, so a
/// stale row can never select or fix whatever
/// moved into its place. Document-wide findings
/// (no title, no default language) are not
/// navigable — there is nowhere honest to land.
#[derive(Clone, Debug, PartialEq)]
pub struct A11yIssue {
    pub kind: A11yKind,
    pub rule: String,
    pub issue: String,
    pub fix: Option<String>,
    pub navigable: bool,
    pub action_label: Option<String>,
    raw: serde_json::Value,
}

/// What the accessibility checker reports (batch
/// 33): the findings, errors first as the engine
/// orders them, with the severity counts the panel
/// heading states. `capped` is true at the
/// engine's 500-finding cap: the counts then
/// describe the findings shown, and more may stand
/// unreported — the heading must say so instead of
/// claiming a complete count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccessibilityState {
    pub issues: Vec<A11yIssue>,
    pub errors: usize,
    pub warnings: usize,
    pub tips: usize,
    pub capped: bool,
}

impl AccessibilityState {
    pub fn total(&self) -> usize {
        self.issues.len()
    }
}

/// One custom document property (batch 34, File ›
/// Info › Properties › Custom): its name as the file
/// spells it, the OOXML variant kind (`lpwstr` text,
/// `i4`, `bool`, `filetime`, `raw` verbatim XML…),
/// the value as stored, and the bookmark it is linked
/// to, if any. Only `lpwstr` text properties are
/// editable here — setting a typed one through the
/// engine's text command would silently convert it
/// to text, so the bridge refuses and the panel
/// lists it read-only under its kind. An ODF user
/// field stands in the same list and says so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomDocumentProperty {
    pub name: String,
    pub kind: String,
    pub value: String,
    pub link_target: Option<String>,
    pub odf_user_field: bool,
}

impl CustomDocumentProperty {
    /// Whether this property holds editable text.
    pub fn is_text(&self) -> bool {
        self.kind == "lpwstr"
    }
}

/// The document's properties (batch 34, engine core
/// properties + custom properties): title, subject,
/// author, keywords, comments, and category are the
/// editable six (`file.properties`); last modified
/// by, created, modified, and revision are the
/// file's own record and stand read-only in the
/// inspector — the engine offers no command to set
/// them, and the panel must not pretend otherwise.
/// Empty strings are "not recorded", never a claim
/// the file holds an empty value on purpose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentProperties {
    pub title: String,
    pub subject: String,
    pub author: String,
    pub keywords: String,
    pub comments: String,
    pub category: String,
    pub last_modified_by: String,
    pub created: String,
    pub modified: String,
    pub revision: u32,
    pub custom: Vec<CustomDocumentProperty>,
}

/// The editable six, as the properties panel applies
/// them (batch 34): exactly the fields the engine's
/// `file.properties` sets, nothing read-only riding
/// along to be silently dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentPropertyEdit {
    pub title: String,
    pub subject: String,
    pub author: String,
    pub keywords: String,
    pub comments: String,
    pub category: String,
}

/// Document statistics (batch 35, engine
/// `review.wordCount`): Word's Word Count dialog
/// numbers. `words`, `characters` (no spaces),
/// `characters_with_spaces`, and `paragraphs`
/// describe the selection when `selection` stands —
/// a text selection counts itself — and the whole
/// counted document otherwise; a selected picture,
/// shape, or text box is not a text selection and
/// counts the document, like Word — but selected
/// text counts itself wherever it stands, a header
/// included. `pages` always describes the whole
/// document, whatever the selection or preference.
/// `lines` never describes a selection (the engine
/// lays out whole stories; there is no honest
/// selection line count to show) and follows
/// `include_text_boxes`, the engine's standing
/// preference: on (the default) the counted scope
/// is the body plus its text boxes, footnotes, and
/// endnotes; off, the body alone. Headers, footers,
/// and comments are in no document scope. So under
/// a text selection the preference moves only
/// `lines`; without one it moves every field but
/// `pages`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocumentStatistics {
    pub pages: usize,
    pub words: usize,
    pub characters: usize,
    pub characters_with_spaces: usize,
    pub paragraphs: usize,
    pub lines: usize,
    pub include_text_boxes: bool,
    pub selection: bool,
}

/// One saved version snapshot (batch 36, engine
/// `file.versions`): its position in the engine's
/// list, the label it was saved under, and the
/// engine's date stamp. Snapshots live in the
/// session only — they are not written into the
/// document file, and the engine keeps at most
/// fifty, dropping the oldest past that.
///
/// `index` + `label` + `date` do not identify a
/// snapshot: the engine stamps whole seconds, so
/// two snapshots saved under one label in one
/// second are twins on those fields, and the
/// fifty-cap eviction shifts every index — a
/// stale row could then match a different
/// snapshot standing at its old index. So the
/// bridge stamps each snapshot it watches being
/// saved with a stable `id` (kept across reads
/// and across the index shift an eviction makes)
/// and the `generation` of the list it was read
/// from (bumped whenever the list changes in a
/// way the bridge did not itself perform, so
/// every earlier row stands stale). Restore
/// verifies the whole row, id and generation
/// included, against the list as it now stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentVersion {
    pub id: u64,
    pub generation: u64,
    pub index: usize,
    pub label: String,
    pub date: String,
}

/// Saving a version (batch 36): the list as it now
/// stands, and whether the fifty-snapshot cap
/// dropped the oldest to make room — said out
/// loud, never a silent eviction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionSaveOutcome {
    pub versions: Vec<DocumentVersion>,
    pub evicted_oldest: bool,
}

/// Where a comparison result stands (batch 36):
/// a new untitled document (Word's default, and
/// this panel's), or in the original document
/// itself. The engine's third choice, the revised
/// document, also lands untitled in this frontend,
/// so the panel does not offer it as a distinct
/// outcome it cannot tell apart from New.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompareShowIn {
    #[default]
    New,
    Original,
}

impl CompareShowIn {
    fn value(self) -> &'static str {
        match self {
            CompareShowIn::New => "new",
            CompareShowIn::Original => "original",
        }
    }
}

/// Comparison settings (batch 36, engine
/// `review.compare`): only the options the engine
/// actually honours. Moves, comments, headers and
/// footers, text boxes, and fields are not compared
/// by the engine yet, so they stand here as no
/// setting at all rather than as a checkbox that
/// changes nothing; tables are always compared.
/// An empty `author` labels the changes with the
/// session author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompareSettings {
    pub author: String,
    pub case_changes: bool,
    pub white_space: bool,
    pub formatting: bool,
    pub character_level: bool,
    pub footnotes: bool,
    pub show_in: CompareShowIn,
}

impl Default for CompareSettings {
    fn default() -> Self {
        Self {
            author: String::new(),
            case_changes: true,
            white_space: true,
            formatting: true,
            character_level: false,
            footnotes: true,
            show_in: CompareShowIn::New,
        }
    }
}

/// What a comparison did (batch 36): how many
/// tracked changes it marked, the author they are
/// labelled with, the settings the engine could
/// not honour this run (`level` when a paragraph
/// over the character-diff limit fell back to word
/// level, `tables` when a table could not be
/// compared cell by cell), how many paragraphs
/// fell back, and where the result stands.
/// `untitled` is true exactly when the result no
/// longer names the original file, so Save can
/// never overwrite it with the comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompareOutcome {
    pub changes: usize,
    pub author: String,
    pub not_honoured: Vec<String>,
    pub character_fallback: usize,
    pub show_in: CompareShowIn,
    pub untitled: bool,
}

/// A citation and bibliography style (batch 26),
/// exactly the engine's twelve `references.citationStyle`
/// styles in picker order — an enum, never a string the
/// panel could mistype into the engine's refusal (or,
/// worse, an alias that silently means another style).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CitationStyle {
    #[default]
    Apa,
    Chicago,
    GbT7714,
    GostNameSort,
    GostTitleSort,
    HarvardAnglia,
    Ieee,
    Iso690AuthorDate,
    Iso690Numerical,
    Mla,
    Sist02,
    Turabian,
}

impl CitationStyle {
    pub const ALL: [CitationStyle; 12] = [
        CitationStyle::Apa,
        CitationStyle::Chicago,
        CitationStyle::GbT7714,
        CitationStyle::GostNameSort,
        CitationStyle::GostTitleSort,
        CitationStyle::HarvardAnglia,
        CitationStyle::Ieee,
        CitationStyle::Iso690AuthorDate,
        CitationStyle::Iso690Numerical,
        CitationStyle::Mla,
        CitationStyle::Sist02,
        CitationStyle::Turabian,
    ];

    /// The engine's style name, as stored in the
    /// document and shown in the picker.
    pub fn name(self) -> &'static str {
        match self {
            CitationStyle::Apa => "APA",
            CitationStyle::Chicago => "Chicago",
            CitationStyle::GbT7714 => "GB/T 7714",
            CitationStyle::GostNameSort => "GOST (name sort)",
            CitationStyle::GostTitleSort => "GOST (title sort)",
            CitationStyle::HarvardAnglia => "Harvard (Anglia)",
            CitationStyle::Ieee => "IEEE",
            CitationStyle::Iso690AuthorDate => "ISO 690 (author-date)",
            CitationStyle::Iso690Numerical => "ISO 690 (numerical)",
            CitationStyle::Mla => "MLA",
            CitationStyle::Sist02 => "SIST02",
            CitationStyle::Turabian => "Turabian",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == name)
    }

    /// Whether citations are numbers (`[1]`) in this
    /// style — inserting one then renumbers the others,
    /// which is a citation refresh (see
    /// [`BibliographyState::locked_citations`]).
    pub fn numbered(self) -> bool {
        matches!(
            self,
            CitationStyle::GbT7714
                | CitationStyle::GostNameSort
                | CitationStyle::GostTitleSort
                | CitationStyle::Ieee
                | CitationStyle::Iso690Numerical
                | CitationStyle::Sist02
        )
    }

    /// The bibliography heading this style inserts when
    /// no title is typed, the engine's default.
    pub fn bibliography_title(self) -> &'static str {
        match self {
            CitationStyle::Mla => "Works Cited",
            CitationStyle::Turabian => "Bibliography",
            _ => "References",
        }
    }
}

/// A source's type (batch 26), the engine's `Source`
/// kinds the panel offers. An imported source can carry
/// a kind outside this list; it stands in
/// [`SourceEntry::kind`] verbatim and an edit that does
/// not pick a type keeps it (see
/// [`DocumentView::save_source`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceKind {
    #[default]
    Book,
    BookSection,
    Article,
    Periodical,
    Conference,
    Report,
    Website,
    Film,
    Other,
}

impl SourceKind {
    pub const ALL: [SourceKind; 9] = [
        SourceKind::Book,
        SourceKind::BookSection,
        SourceKind::Article,
        SourceKind::Periodical,
        SourceKind::Conference,
        SourceKind::Report,
        SourceKind::Website,
        SourceKind::Film,
        SourceKind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Book => "Book",
            SourceKind::BookSection => "Book section",
            SourceKind::Article => "Journal article",
            SourceKind::Periodical => "Periodical",
            SourceKind::Conference => "Conference",
            SourceKind::Report => "Report",
            SourceKind::Website => "Website",
            SourceKind::Film => "Film",
            SourceKind::Other => "Other",
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            SourceKind::Book => "book",
            SourceKind::BookSection => "bookSection",
            SourceKind::Article => "article",
            SourceKind::Periodical => "periodical",
            SourceKind::Conference => "conference",
            SourceKind::Report => "report",
            SourceKind::Website => "website",
            SourceKind::Film => "film",
            SourceKind::Other => "other",
        }
    }

    pub fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.value() == value)
    }
}

/// One bibliography source as the document holds it
/// (batch 26): every engine `Source` field, plus how
/// many `CITATION` fields in the body cite its tag —
/// the count the engine's bibliography order collects,
/// so a source cited only in a header or note honestly
/// reads uncited here. Imported duplicates stand as
/// separate entries with the same tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceEntry {
    pub tag: String,
    pub kind: String,
    pub author: String,
    pub corporate: String,
    pub title: String,
    pub year: String,
    pub publisher: String,
    pub city: String,
    pub journal: String,
    pub volume: String,
    pub pages: String,
    pub url: String,
    pub editor: String,
    pub edition: String,
    pub issue: String,
    pub month: String,
    pub day: String,
    pub accessed: String,
    pub doi: String,
    pub citations: usize,
}

impl SourceEntry {
    /// The options that save this entry back unchanged —
    /// the panel edits a copy, so fields it does not
    /// show survive an edit exactly.
    pub fn options(&self) -> SourceOptions {
        SourceOptions {
            tag: self.tag.clone(),
            kind: self.kind.clone(),
            author: self.author.clone(),
            corporate: self.corporate.clone(),
            title: self.title.clone(),
            year: self.year.clone(),
            publisher: self.publisher.clone(),
            city: self.city.clone(),
            journal: self.journal.clone(),
            volume: self.volume.clone(),
            pages: self.pages.clone(),
            url: self.url.clone(),
            editor: self.editor.clone(),
            edition: self.edition.clone(),
            issue: self.issue.clone(),
            month: self.month.clone(),
            day: self.day.clone(),
            accessed: self.accessed.clone(),
            doi: self.doi.clone(),
        }
    }
}

/// One source to add or edit (batch 26), the engine's
/// `references.sources` `add` source: an empty `tag`
/// adds a new source and the engine makes its tag from
/// author and year; a `tag` that stands edits that
/// source in place and refreshes its citations and
/// every generated list; a new explicit `tag` adds
/// under that tag. A new or changed empty `kind` is
/// saved as `book`, which is how the engine already
/// renders it; fields an edit leaves exactly as they
/// stand are saved back verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceOptions {
    pub tag: String,
    pub kind: String,
    pub author: String,
    pub corporate: String,
    pub title: String,
    pub year: String,
    pub publisher: String,
    pub city: String,
    pub journal: String,
    pub volume: String,
    pub pages: String,
    pub url: String,
    pub editor: String,
    pub edition: String,
    pub issue: String,
    pub month: String,
    pub day: String,
    pub accessed: String,
    pub doi: String,
}

/// The bibliography the document holds (batch 26):
/// how many stand in the main text where the rebuild
/// reaches them, the same locked/unreachable blockers
/// as the other generated lists (see [`FiguresState`]),
/// the citation style in effect, every source with its
/// body-citation count, and how many locked `CITATION`
/// fields stand in the body — a refresh rewrites a
/// locked citation's result despite its lock, so the
/// actions that refresh refuse while one stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BibliographyState {
    pub present: usize,
    pub unreachable: bool,
    pub locked: bool,
    pub style: CitationStyle,
    pub sources: Vec<SourceEntry>,
    pub locked_citations: usize,
}

/// Word's margin presets (batch 20), exactly the engine's
/// `layout.margins` presets: id and top / bottom / left /
/// right in points. `Mirrored` also turns the document's
/// mirror-margins setting on; every other preset turns it
/// off — that is the engine command's own behavior, and
/// the panel label says so for Mirrored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarginPreset {
    Normal,
    Narrow,
    Moderate,
    Wide,
    Mirrored,
    Office2003,
}

impl MarginPreset {
    pub const ALL: [MarginPreset; 6] = [
        MarginPreset::Normal,
        MarginPreset::Narrow,
        MarginPreset::Moderate,
        MarginPreset::Wide,
        MarginPreset::Mirrored,
        MarginPreset::Office2003,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MarginPreset::Normal => "Normal",
            MarginPreset::Narrow => "Narrow",
            MarginPreset::Moderate => "Moderate",
            MarginPreset::Wide => "Wide",
            MarginPreset::Mirrored => "Mirrored",
            MarginPreset::Office2003 => "Office 2003",
        }
    }

    fn value(self) -> &'static str {
        match self {
            MarginPreset::Normal => "normal",
            MarginPreset::Narrow => "narrow",
            MarginPreset::Moderate => "moderate",
            MarginPreset::Wide => "wide",
            MarginPreset::Mirrored => "mirrored",
            MarginPreset::Office2003 => "office2003",
        }
    }

    /// Top, bottom, left, right in points (engine
    /// `MARGIN_PRESETS`).
    pub fn margins_pt(self) -> [f32; 4] {
        match self {
            MarginPreset::Normal => [72.0, 72.0, 72.0, 72.0],
            MarginPreset::Narrow => [36.0, 36.0, 36.0, 36.0],
            MarginPreset::Moderate => [72.0, 72.0, 54.0, 54.0],
            MarginPreset::Wide => [72.0, 72.0, 144.0, 144.0],
            MarginPreset::Mirrored => [72.0, 72.0, 90.0, 72.0],
            MarginPreset::Office2003 => [72.0, 72.0, 90.0, 90.0],
        }
    }
}

/// Page setup of the caret's section (batch 20), from
/// engine `layout.section` — the exact section the
/// `layout.margins` / `layout.orientation` /
/// `layout.columns` commands act on, header/footer caret
/// included (the engine resolves which section a shown
/// header/footer belongs to; this state never guesses a
/// different one). Margins are points; a negative top or
/// bottom is Word's exact margin from the file, reported
/// signed so the panel shows what the document holds.
/// `columns_unequal` means stored per-column widths
/// that differ; equal columns store no widths.
/// `columns_narrow_left` is stricter: `Some` only for
/// the exact Left/Right gallery geometry (narrow column
/// one third of the text width after the space, wide
/// column two thirds — the widths the engine preset
/// stores), so a custom unequal split from a file is
/// never checked as Left/Right and clicking Left/Right
/// really does replace it. `section_index` is
/// 0-based and only claimed for a body caret, where it is exact; in a
/// header/footer the engine owns the resolution and the
/// index is `None` rather than a guess. When a body
/// selection spans sections, the commands apply to every
/// touched section (`selected_sections` > 1) while the
/// values above describe the caret's — the panel must
/// say so before the click.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSetupState {
    pub page_w_pt: f32,
    pub page_h_pt: f32,
    pub landscape: bool,
    pub margin_top_pt: f32,
    pub margin_bottom_pt: f32,
    pub margin_left_pt: f32,
    pub margin_right_pt: f32,
    pub gutter_pt: f32,
    pub mirror_margins: bool,
    pub columns: u32,
    pub column_space_pt: f32,
    pub column_separator: bool,
    pub columns_unequal: bool,
    /// Stored per-column `[width, space after]` in
    /// points; empty for equal columns. The exact
    /// geometry a separator toggle must preserve and
    /// the Left/Right check is judged against.
    pub column_widths: Vec<[f32; 2]>,
    /// For the exact Left/Right gallery geometry,
    /// whether the narrow column is on the left
    /// (`None` for equal columns and for custom unequal
    /// splits), so the panel checks Left vs Right only
    /// when a click would change nothing.
    pub columns_narrow_left: Option<bool>,
    pub section_index: Option<usize>,
    pub section_count: usize,
    pub selected_sections: usize,
}

impl PageSetupState {
    /// The margin preset this section is set to, if any:
    /// margins within half a point of the preset and the
    /// mirror setting the preset would pick (Mirrored
    /// only with mirror margins on, the others only with
    /// it off) — the engine's own `margins_preset_at`
    /// rule, so the panel checkmark never claims a preset
    /// a click would still change.
    pub fn margin_preset(&self) -> Option<MarginPreset> {
        let margins = [
            self.margin_top_pt,
            self.margin_bottom_pt,
            self.margin_left_pt,
            self.margin_right_pt,
        ];
        MarginPreset::ALL.into_iter().find(|preset| {
            (*preset == MarginPreset::Mirrored) == self.mirror_margins
                && preset
                    .margins_pt()
                    .iter()
                    .zip(margins)
                    .all(|(want, have)| (want - have).abs() < 0.5)
        })
    }

    /// Width available to text and columns: page width
    /// less left/right margins and gutter, as the
    /// engine's `text_width` computes it (floored at
    /// 18 pt there; the fit checks use the raw value
    /// so an over-margined file section cannot pass).
    fn text_width_pt(&self) -> f32 {
        self.page_w_pt - self.margin_left_pt - self.margin_right_pt - self.gutter_pt
    }

    /// Whether this section's existing columns still
    /// fit a new text width — the preflight a margin or
    /// orientation change runs on every touched section
    /// before any command, so narrowing the text can
    /// never strand columns that no longer fit (the
    /// engine checks neither). Equal columns are
    /// derived from the text width, so each must keep
    /// the 18 pt minimum at the new width, space
    /// included. Stored widths are absolute geometry:
    /// they fit while each column keeps 18 pt, no gap
    /// is negative, and the whole row fits inside the
    /// new width (the
    /// engine's own 1 pt slack for stored widths) —
    /// shrinking the margins so the text widens past
    /// the stored row is fine, the row need not fill
    /// the width. The last column's stored space
    /// after is not geometry (the engine zeroes it),
    /// so it is neither counted nor judged.
    fn existing_columns_fit(&self, new_text_width_pt: f32) -> bool {
        if !new_text_width_pt.is_finite() {
            return false;
        }
        if !self.column_widths.is_empty() {
            let last = self.column_widths.len() - 1;
            let mut total = 0.0;
            for (i, [width, space_after]) in self.column_widths.iter().enumerate() {
                if !width.is_finite() || *width < 18.0 - 0.01 {
                    return false;
                }
                total += width;
                if i != last {
                    if !space_after.is_finite() || *space_after < 0.0 {
                        return false;
                    }
                    total += space_after;
                }
            }
            return total <= new_text_width_pt + 1.0;
        }
        let count = self.columns.max(1);
        if count > 1 && (!self.column_space_pt.is_finite() || self.column_space_pt < 0.0) {
            return false;
        }
        new_text_width_pt - (count - 1) as f32 * self.column_space_pt >= 18.0 * count as f32 - 0.01
    }

    /// Whether the stored widths are exactly the
    /// engine's Left/Right preset geometry for this
    /// section: narrow column `(text − space) / 3`,
    /// wide column twice that, the space after the
    /// first column and none after the second. Half a
    /// point of slack, the margin-preset rule, covers
    /// `.docx` twip rounding; a custom split differs
    /// by far more and matches neither side.
    fn unequal_preset(&self, narrow_left: bool) -> bool {
        if self.columns != 2 || !self.column_space_pt.is_finite() {
            return false;
        }
        let usable = self.text_width_pt().max(18.0) - self.column_space_pt;
        let (narrow, wide) = (usable / 3.0, usable * 2.0 / 3.0);
        let want = if narrow_left {
            [[narrow, self.column_space_pt], [wide, 0.0]]
        } else {
            [[wide, self.column_space_pt], [narrow, 0.0]]
        };
        self.column_widths.len() == 2
            && self.column_widths.iter().zip(want).all(|(have, want)| {
                (have[0] - want[0]).abs() < 0.5 && (have[1] - want[1]).abs() < 0.5
            })
    }

    /// The exact Left/Right side, if this section is
    /// set to one of those presets (see
    /// [`Self::unequal_preset`]).
    fn unequal_preset_side(&self) -> Option<bool> {
        if self.unequal_preset(true) {
            Some(true)
        } else if self.unequal_preset(false) {
            Some(false)
        } else {
            None
        }
    }

    /// Whether two sections share the exact column
    /// geometry a separator/space apply must preserve
    /// (count, stored widths, and — per the flags —
    /// space and separator). The engine clones one
    /// columns value onto every touched section, so a
    /// mixed selection can only be refused, never
    /// silently homogenized to the caret section's.
    fn same_column_geometry(&self, other: &PageSetupState, space: bool, separator: bool) -> bool {
        self.columns == other.columns
            && self.column_widths.len() == other.column_widths.len()
            && self
                .column_widths
                .iter()
                .zip(&other.column_widths)
                .all(|(a, b)| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01)
            && (!space || (self.column_space_pt - other.column_space_pt).abs() < 0.01)
            && (!separator || self.column_separator == other.column_separator)
    }
}

/// Interop format of a file name (batch 14). `.docx` stays
/// the primary, lossless working format: it is the Save As
/// default, the autosave/recovery format, and the only
/// format that round-trips everything the engine holds.
/// Markdown (`.md` / `.markdown`) opens and saves as a
/// working format but is lossy (fonts, colors, underline,
/// page setup, headers/footers, protection, … do not
/// survive), and PDF is export-only — the engine writes it
/// (`io::save_bytes` → craft-pdf) but cannot open it back,
/// so a PDF export never becomes the document's path and
/// never clears its dirty flag. Detection is by extension,
/// case-insensitive; anything else is refused honestly
/// instead of being handed to the engine's wider format
/// dispatch, so the dialog filter and the bridge agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocFormat {
    Docx,
    Markdown,
    Pdf,
}

impl DocFormat {
    /// Format named by a path's extension, if it is one of
    /// the three interop formats.
    pub fn from_path(path: &Path) -> Option<Self> {
        Self::from_name(&path.file_name()?.to_string_lossy())
    }

    /// Format named by a file name's extension.
    pub fn from_name(name: &str) -> Option<Self> {
        let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
        match ext.as_str() {
            "docx" => Some(Self::Docx),
            "md" | "markdown" => Some(Self::Markdown),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Docx => "Word document (.docx)",
            Self::Markdown => "Markdown (.md)",
            Self::Pdf => "PDF (.pdf)",
        }
    }

    /// Whether writing this format can drop document
    /// content the engine holds. `.docx` is the lossless
    /// primary; Markdown and PDF are not.
    pub fn is_lossy(self) -> bool {
        !matches!(self, Self::Docx)
    }

    /// Lossy-write warning for the shell's confirmation row,
    /// `None` for the lossless primary format. The shell
    /// must show this and get an explicit confirmation
    /// before the first Markdown save / PDF export of a
    /// document state — never write lossily in silence.
    pub fn lossy_warning(self) -> Option<&'static str> {
        match self {
            Self::Docx => None,
            Self::Markdown => Some(
                "Markdown is lossy: fonts, colors, underline, page setup, \
                 headers/footers and protection do not survive. \
                 .docx stays the primary format.",
            ),
            Self::Pdf => Some(
                "PDF is a fixed-layout export: it cannot be reopened for \
                 editing here, and exporting does not save the document. \
                 .docx stays the primary format.",
            ),
        }
    }
}

/// Opaque selection snapshot for Esc-closes-find-bar: the
/// exact selection plus the content revision it belongs to.
/// Restoring after an edit (replace) would point into changed
/// text, so restore only applies at the same content
/// revision. A paint-only change (spellcheck toggle) does
/// not invalidate it (Dot PR #34 P3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSelection {
    selection: Selection,
    content_revision: u64,
}

/// Unit grabbed by a double/triple click: dragging after it
/// extends the selection a whole word/paragraph at a time
/// (Word behavior), anchored on the originally clicked unit.
#[derive(Clone, Debug)]
struct DragUnit {
    start: Pos,
    end: Pos,
    paragraph: bool,
}

/// One armed mouse-drag gesture (Dot PR #26 P2): the raw
/// anchor/unit `Pos` values are only meaningful at the
/// content revision where the press landed. The gesture is
/// fenced to that revision — any mutation (typing, toolbar
/// formatting, undo, …) cancels it, and `drag_to` refuses to
/// extend a selection from stale positions if a content bump
/// ever bypasses the explicit cancellation in `run`. A
/// paint-only change (spellcheck toggle) moves no text, so
/// it neither cancels nor fences the gesture (Dot PR #34 P3).
#[derive(Clone, Debug)]
struct DragGesture {
    content_revision: u64,
    unit: Option<DragUnit>,
}

/// Exact version of a recovery file (inode + length +
/// timestamps): a rename promotion onto the same path
/// changes it, so stale ownership can be told apart from
/// the copy this session actually wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RecoveryIdentity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    #[cfg(unix)]
    ctime: (i64, i64),
    modified: Option<std::time::SystemTime>,
}

fn recovery_identity(path: &Path) -> Option<RecoveryIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Some(RecoveryIdentity {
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

/// Uncached pages the unsupported-element scan may extract per
/// call (batch 15). Visible pages are already cached by the
/// paint path, so this bounds only off-screen work per repaint.
pub const UNSUPPORTED_SCAN_BUDGET: usize = 4;

/// Result of one incremental unsupported-element scan step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnsupportedScan {
    /// (label, count) over the pages scanned so far at the
    /// current revision. Exact document-wide only when
    /// `complete` is true.
    pub counts: Vec<(String, usize)>,
    pub scanned_pages: usize,
    pub total_pages: usize,
    pub complete: bool,
}

struct UnsupportedScanState {
    /// Content revision the counts describe: raster slots
    /// are a content property, so a paint-only spellcheck
    /// toggle does not restart the scan (Dot PR #34 P3).
    content_revision: u64,
    next_page: usize,
    counts: Vec<(String, usize)>,
}

/// Which table-of-contents action shared-paragraph
/// preservation serves (batch 23): the shapes that are
/// safe to split differ per action, and the unsafe
/// ones refuse instead of losing text or a section
/// break. See `preserve_shared_toc_text`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TocAction {
    Update,
    Replace,
    Remove,
}

/// One selection endpoint tracked through a
/// generated-list rebuild (see
/// `DocumentView::probe_selection`): whether it is
/// the anchor, its probe bookmark's name, and the
/// position to keep when no probe was placed.
type SelProbe = (bool, Option<String>, Option<Pos>);

pub struct DocumentView {
    /// Process-unique identity, kept for #11: future IME
    /// composition binds to it so it can never leak into a
    /// newly opened document. Composition is currently deferred.
    id: u64,
    session: Session,
    layout: Arc<DocLayout>,
    bridge: FontBridge,
    cache: SceneCache,
    /// Paint generation (Dot PR #34 P3): bumped whenever the
    /// extracted scenes may change — every content mutation
    /// AND paint-only view changes (spellcheck squiggles).
    /// Keys the scene cache and nothing else; it must never
    /// fence content-keyed state (confirmations, consent,
    /// autosave, find, drag), or toggling spellcheck would
    /// silently disarm a discard confirmation / re-arm a
    /// lossy-save warning for unchanged content.
    paint_generation: u64,
    /// Content revision (Dot PR #34 P3): bumped only when
    /// the document itself changes (mutating command, undo,
    /// redo, replace). Keys everything that describes the
    /// document's content: discard/lossy confirmations in
    /// the shell, autosave identity, find-match staleness,
    /// drag/selection fences, word-count and unsupported
    /// caches.
    content_revision: u64,
    /// Incremental unsupported-element scan (batch 15): the
    /// banner counts hybrid slots document-wide, but extracting
    /// every page on every keystroke made typing pay for pages
    /// nobody is looking at. The scan walks pages across
    /// repaints with a per-call extract budget; counts are
    /// exact once `complete`, and honestly partial before that.
    unsupported_scan: Option<UnsupportedScanState>,
    /// Word count cached per revision (batch 15): the engine
    /// recounts the whole body, and the shell asks on every
    /// repaint (caret blink included).
    word_count_cache: Option<(u64, usize)>,
    pub name: String,
    path: Option<PathBuf>,
    /// Targets already backed up this session: first overwrite
    /// of EACH target gets a `.bak`, not just the first target.
    backed_up: HashSet<PathBuf>,
    /// Recovery copies offered to the user but not yet decided
    /// (Dot PR #21 round 2): save cleanup must never delete
    /// them, and they are never valid save targets.
    protected_recovery: Vec<PathBuf>,
    /// Recovery copies THIS session wrote (autosave) or the user
    /// explicitly recovered from: the only ones save cleanup may
    /// delete. A pre-existing recovery copy for a Save As target
    /// (Dot PR #21 round 3 P1) is not ours and survives.
    /// Identity of the exact file version this session owns
    /// at each path (Dot PR #21 round 9 P1): ownership by path
    /// alone let A's Save delete B's later promotion onto the
    /// same main recovery path. Cleanup deletes only the
    /// recorded version, under the operation lock.
    own_recovery: HashMap<PathBuf, Option<RecoveryIdentity>>,
    edits_since_save: u64,
    edits_since_autosave: u64,
    last_autosaved_content_revision: Option<u64>,
    /// Armed drag gesture from the last successful `click`
    /// (plain, shift, or double/triple unit drag), fenced to
    /// the content revision at press time. Cleared by mouse-up /
    /// focus loss (`cancel_drag`), by any mutation, and by a
    /// direct `hit`.
    drag: Option<DragGesture>,
    /// Find-bar matches (batch 11): body-story match ranges
    /// from the last engine search, fenced to the content
    /// revision they were computed at. Any mutation bumps
    /// it, which makes these stale (`find_stale`) until
    /// the shell refreshes them — stale ranges are never
    /// painted.
    find_matches: Vec<(Pos, Pos)>,
    /// Matches in every shown story at `find_content_revision`
    /// (Replace All scope; `find_matches` is body-only).
    find_total: usize,
    find_query: String,
    find_match_case: bool,
    find_content_revision: u64,
    /// Custom dictionary file wired by the host (batch
    /// 18), if any: where "Add to Dictionary" persists.
    /// `None` means added words live only in this
    /// process's memory — the shell says so honestly
    /// instead of claiming they were saved.
    custom_dictionary: Option<PathBuf>,
    /// The wired dictionary file's words
    /// as last verified on disk (batch
    /// 49, Dot PR #66 P2): the baseline
    /// that tells an external change
    /// (disk moved since) from a local
    /// unsaved delta (memory moved since
    /// a save that could not land), so a
    /// sync keeps the one and follows
    /// the other. `None` unwired or the
    /// file last read undecodable.
    dictionary_disk_words: Option<HashSet<String>>,
    /// Test-only fault injection (batch 50, Dot
    /// PR #66 P3): while above zero, each
    /// dictionary reconciliation read fails
    /// transiently — the file and its writer stay
    /// usable, so a save attempted anyway would
    /// land and be seen. Never compiled into the
    /// shipped bridge.
    #[cfg(test)]
    dictionary_read_faults: usize,
    /// Test-only count of dictionary persistence
    /// commands run (batch 50, Dot PR #66 P3):
    /// the unknown-state acts must run zero.
    #[cfg(test)]
    dictionary_save_calls: usize,
    /// Navigated tracked-change identity (batch 22, Dot
    /// PR #39 P2): see [`ChangeTarget`].
    change_target: Option<ChangeTarget>,
    /// Preview record at each undo-history position
    /// (batch 29, Dot PR #46): see [`MergePreviewAt`].
    /// Noted before and after every command the
    /// bridge runs and at every finished mutation, so
    /// the position undo/redo lands on names the
    /// record its document shows; a branched history
    /// overwrites the positions it revisits before
    /// redo can reach them.
    merge_preview_history: HashMap<u64, MergePreviewAt>,
    /// Recipient-list generation (batch 29): bumped
    /// on every loaded list, so a preview restored
    /// across a reload knows its shown results came
    /// from a list that no longer stands.
    merge_recipients_generation: u64,
    /// Version-snapshot identity (batch 36, Dot PR
    /// #53 P2): the rows (label, date) and stable
    /// ids of the snapshot list as last reconciled
    /// by the bridge, in engine order. `None`
    /// until first read, and after any change the
    /// bridge did not itself perform (a raw
    /// `file.versions` save/restore through `run`,
    /// a compare that clears the list, or a read
    /// whose rows no longer match): the next read
    /// then re-identifies every row under a bumped
    /// generation, so no earlier row can restore.
    version_rows: Option<Vec<(String, String)>>,
    version_ids: Vec<u64>,
    next_version_id: u64,
    versions_generation: u64,
    /// True only while the bridge's own typed
    /// save/restore is inside `run`, so `run` does
    /// not treat it as an outside change above.
    version_op_internal: bool,
}

/// What [`DocumentView::generated_scan`] found: the
/// reachable main-text lists and the two blockers.
struct GeneratedScan {
    figures: Vec<String>,
    index_present: bool,
    bibliography: usize,
    authorities: usize,
    unreachable: bool,
    locked: bool,
}

impl DocumentView {
    pub fn sample() -> Self {
        Self::from_session(Session::new(sample::sample_document()), "Sample".into())
    }

    /// Wrap an already-built engine document (bench harness,
    /// batch 15: the 46-page fixture is constructed as a
    /// `Document`, and the bench must measure this view's
    /// typing/scroll path, not a reimplementation of it).
    pub fn from_document(doc: wordcraft_engine::doc::Document, name: String) -> Self {
        Self::from_session(Session::new(doc), name)
    }

    /// Open a `.docx` (primary) or Markdown file. PDF is
    /// export-only and every other extension is refused
    /// before the engine sees it, so what the Open dialog
    /// offers is exactly what opens (batch 14).
    pub fn open_path(path: &Path) -> Result<Self, String> {
        match DocFormat::from_path(path) {
            Some(DocFormat::Docx | DocFormat::Markdown) => {}
            Some(DocFormat::Pdf) => {
                return Err(
                    "PDF is export-only here — it cannot be opened for editing; \
                     open the .docx or .md instead"
                        .into(),
                );
            }
            None => {
                return Err(format!(
                    "{}: unsupported format — open a .docx or .md file",
                    path.display()
                ));
            }
        }
        let doc = io::open_path(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let mut view = Self::from_session(Session::new(doc), name);
        view.path = Some(path.to_path_buf());
        Ok(view)
    }

    fn from_session(mut session: Session, name: String) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let layout = session.layout();
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            session,
            layout,
            bridge: FontBridge::new(),
            cache: SceneCache::new(),
            paint_generation: 1,
            content_revision: 1,
            unsupported_scan: None,
            word_count_cache: None,
            name,
            path: None,
            backed_up: HashSet::new(),
            protected_recovery: Vec::new(),
            own_recovery: HashMap::new(),
            edits_since_save: 0,
            edits_since_autosave: 0,
            last_autosaved_content_revision: None,
            drag: None,
            find_matches: Vec::new(),
            find_total: 0,
            find_query: String::new(),
            find_match_case: false,
            find_content_revision: 0,
            custom_dictionary: None,
            dictionary_disk_words: None,
            #[cfg(test)]
            dictionary_read_faults: 0,
            #[cfg(test)]
            dictionary_save_calls: 0,
            change_target: None,
            merge_preview_history: HashMap::new(),
            merge_recipients_generation: 0,
            version_rows: None,
            version_ids: Vec::new(),
            next_version_id: 1,
            versions_generation: 1,
            version_op_internal: false,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn page_hint(&self) -> usize {
        self.session.page_hint
    }

    /// Opaque identity of the caret paragraph (story + path).
    pub fn paragraph_key(&self) -> String {
        let focus = &self.session.sel.focus;
        format!("{:?}:{}", focus.story, focus.path)
    }

    pub fn page_count(&self) -> usize {
        self.layout.pages.len()
    }

    /// (width, height) in page points.
    pub fn page_size(&self, page: usize) -> (f32, f32) {
        self.layout
            .pages
            .get(page)
            .map(|p| (p.w, p.h))
            .unwrap_or((612.0, 792.0))
    }

    pub fn word_count(&mut self) -> usize {
        if let Some((rev, count)) = self.word_count_cache
            && rev == self.content_revision
        {
            return count;
        }
        let count = self.session.word_count();
        self.word_count_cache = Some((self.content_revision, count));
        count
    }

    /// Exact word count only if already computed for the
    /// current revision (batch 15): recounting a 46-page
    /// document costs ~1.5ms, so the shell defers the recount
    /// to idle and marks the status-bar count stale (`~`)
    /// instead of paying it per keystroke or showing a stale
    /// number as exact.
    pub fn word_count_if_cached(&self) -> Option<usize> {
        match self.word_count_cache {
            Some((rev, count)) if rev == self.content_revision => Some(count),
            _ => None,
        }
    }

    /// Most recent computed word count, whatever revision it
    /// describes — for the shell's stale-marked display while
    /// a recount is deferred. `None` before the first count.
    pub fn last_word_count(&self) -> Option<usize> {
        self.word_count_cache.map(|(_, count)| count)
    }

    /// Insert a text box holding `text` at the
    /// caret (engine `insert.textBox`, batch 35):
    /// the statistics fixture and tests need a box
    /// whose words the include preference can
    /// count or exclude, and the shell has no
    /// JSON of its own to run the command with.
    /// Undoable; the protected guard applies.
    pub fn insert_text_box(&mut self, text: &str) -> Result<(), String> {
        self.run("insert.textBox", serde_json::json!({ "text": text }))?;
        Ok(())
    }

    /// Document statistics (batch 35): run the
    /// engine's pure `review.wordCount` and parse
    /// its answer strictly — a missing or mistyped
    /// field is an error, never a quiet zero the
    /// panel would present as a count. Reading
    /// mutates nothing: no undo step, no dirty
    /// flag, no revision bump.
    pub fn document_statistics(&mut self) -> Result<DocumentStatistics, String> {
        self.statistics(None)
    }

    /// Flip the include-text-boxes preference
    /// (batch 35) and recount: the engine stores it
    /// as its standing `count_notes` preference, so
    /// the status-bar word count follows the same
    /// choice, like Word's checkbox. It is a
    /// preference, not an edit — no undo step and
    /// no dirty flag — but the bridge's cached
    /// status-bar count describes the old scope,
    /// so it is dropped rather than shown stale
    /// under the new one.
    pub fn set_statistics_include_text_boxes(
        &mut self,
        include: bool,
    ) -> Result<DocumentStatistics, String> {
        let stats = self.statistics(Some(include));
        // Dropped even on failure: the engine sets
        // the preference before counting, so a
        // failed recount may still have moved it.
        self.word_count_cache = None;
        stats
    }

    fn statistics(
        &mut self,
        include_text_boxes: Option<bool>,
    ) -> Result<DocumentStatistics, String> {
        // The scope the engine will count, decided
        // before the command runs: a collapsed caret
        // or a selected drawing object counts the
        // document; any other selection counts
        // itself. Mirrors the engine's own condition
        // (`object_selection` is not public), so the
        // panel's label and the numbers cannot
        // disagree about what was counted.
        let selection = !self.session.sel.is_collapsed() && !self.drawing_object_selected();
        let params = match include_text_boxes {
            Some(include) => serde_json::json!({ "includeTextBoxes": include }),
            None => serde_json::json!({}),
        };
        let value = self.run("review.wordCount", params)?;
        let count = |field: &str| -> Result<usize, String> {
            value
                .get(field)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("engine word count omitted {field}"))
        };
        Ok(DocumentStatistics {
            pages: count("pages")?,
            words: count("words")?,
            characters: count("characters")?,
            characters_with_spaces: count("charactersWithSpaces")?,
            paragraphs: count("paragraphs")?,
            lines: count("lines")?,
            include_text_boxes: value
                .get("includeTextBoxes")
                .and_then(serde_json::Value::as_bool)
                .ok_or_else(|| "engine word count omitted includeTextBoxes".to_string())?,
            selection,
        })
    }

    /// The session author (batch 36): who new
    /// revisions and comments are labelled with,
    /// and the compare panel's prefilled label.
    pub fn author(&self) -> &str {
        &self.session.author
    }

    /// Saved version snapshots (batch 36): the
    /// engine's pure `file.versions` list, parsed
    /// strictly — a missing or mistyped field, or
    /// an index out of sequence, is an error the
    /// panel shows, never a row it invents.
    /// Reading mutates nothing. Each row carries
    /// the stable id the bridge gave that snapshot
    /// (see [`DocumentVersion`]): ids stand across
    /// reads while the list stands, and a list
    /// that changed behind the bridge's back is
    /// re-identified whole under a new generation,
    /// so rows shown before it can no longer
    /// restore — reload shows the list as it is.
    pub fn document_versions(&mut self) -> Result<Vec<DocumentVersion>, String> {
        let value = self.run("file.versions", serde_json::json!({}))?;
        let rows = Self::parse_version_rows(&value)?;
        Ok(self.reconcile_versions(rows))
    }

    /// The engine's rows as (label, date) pairs,
    /// strictly: the engine's own index must run
    /// in sequence, so a row's position is its
    /// index and nothing is taken on trust.
    fn parse_version_rows(value: &serde_json::Value) -> Result<Vec<(String, String)>, String> {
        let rows = value
            .as_array()
            .ok_or_else(|| "engine versions answer was not a list".to_string())?;
        rows.iter()
            .enumerate()
            .map(|(position, row)| {
                let index = row
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| "engine version omitted index".to_string())?;
                if index != position {
                    return Err(format!(
                        "engine version index {index} out of sequence at {position}"
                    ));
                }
                let text = |field: &str| -> Result<String, String> {
                    row.get(field)
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| format!("engine version omitted {field}"))
                };
                Ok((text("label")?, text("date")?))
            })
            .collect()
    }

    /// Stamp `rows` with snapshot ids. The list as
    /// last reconciled standing unchanged keeps
    /// its ids; anything else — first read, a
    /// clear, a change made outside the typed
    /// save/restore — is a new generation of rows
    /// with fresh ids, because label+date twins
    /// cannot prove which snapshot is which after
    /// an unobserved shift.
    fn reconcile_versions(&mut self, rows: Vec<(String, String)>) -> Vec<DocumentVersion> {
        if self.version_rows.as_ref() != Some(&rows) {
            if self.version_rows.is_some() {
                self.versions_generation += 1;
            }
            self.version_ids = rows.iter().map(|_| self.fresh_version_id()).collect();
            self.version_rows = Some(rows);
        }
        self.version_list()
    }

    /// Forget snapshot identity after a change the
    /// bridge did not itself reconcile (see
    /// `version_rows`): the next read re-identifies
    /// every row under a bumped generation.
    fn invalidate_versions_identity(&mut self) {
        if self.version_rows.take().is_some() {
            self.versions_generation += 1;
        }
        self.version_ids.clear();
    }

    fn fresh_version_id(&mut self) -> u64 {
        let id = self.next_version_id;
        self.next_version_id += 1;
        id
    }

    /// The reconciled list as shown rows.
    fn version_list(&self) -> Vec<DocumentVersion> {
        let rows = self.version_rows.as_deref().unwrap_or(&[]);
        rows.iter()
            .enumerate()
            .map(|(index, (label, date))| DocumentVersion {
                id: self.version_ids[index],
                generation: self.versions_generation,
                index,
                label: label.clone(),
                date: date.clone(),
            })
            .collect()
    }

    /// Save the document as it stands as a version
    /// snapshot (batch 36) under `label`. The
    /// snapshot is session-only: saving one is not
    /// an edit — no undo step, no dirty flag, no
    /// revision bump — and it is not written into
    /// the document file. Past fifty snapshots the
    /// engine drops the oldest; the outcome says
    /// when it did. The bridge watches this save
    /// happen, so surviving snapshots keep their
    /// ids across the eviction's index shift and
    /// the new snapshot takes a fresh one — a row
    /// shown before the eviction can never alias
    /// the twin that slid into its index.
    pub fn save_document_version(&mut self, label: &str) -> Result<VersionSaveOutcome, String> {
        let label = label.trim();
        if label.is_empty() {
            return Err("type a version label first".into());
        }
        let before = self.document_versions()?;
        let evicted_oldest = before.len() >= 50;
        self.version_op_internal = true;
        let value = self.run("file.versions", serde_json::json!({ "save": label }));
        self.version_op_internal = false;
        let rows = Self::parse_version_rows(&value?)?;
        // The save the bridge just performed appends
        // one row and, at the cap, drops the oldest:
        // the survivors must stand exactly so, or
        // identity cannot be carried over and the
        // list is re-identified whole instead.
        let kept = if evicted_oldest { 1 } else { 0 };
        let carried = rows.len() == before.len() + 1 - kept
            && before[kept..]
                .iter()
                .zip(&rows)
                .all(|(old, (label, date))| &old.label == label && &old.date == date);
        let versions = if carried {
            let mut ids: Vec<u64> = before[kept..].iter().map(|row| row.id).collect();
            ids.push(self.fresh_version_id());
            self.version_ids = ids;
            self.version_rows = Some(rows);
            self.version_list()
        } else {
            self.invalidate_versions_identity();
            self.reconcile_versions(rows)
        };
        Ok(VersionSaveOutcome {
            versions,
            evicted_oldest,
        })
    }

    /// Restore a saved version (batch 36): the
    /// whole document becomes the snapshot, as one
    /// undoable, dirty-making edit — Undo returns
    /// to the document as it stood, and the
    /// snapshot list itself stands unchanged. The
    /// row the panel showed is verified whole —
    /// stable id and generation included — against
    /// the list as it now stands first, so a stale
    /// row can never restore a different version
    /// than the one clicked, not even a same-label,
    /// same-second twin that eviction slid into
    /// its index. A protected document refuses
    /// through the engine: restoring must not go
    /// around its protection.
    pub fn restore_document_version(
        &mut self,
        expected: &DocumentVersion,
    ) -> Result<Vec<DocumentVersion>, String> {
        let current = self.document_versions()?;
        match current.get(expected.index) {
            Some(row) if row == expected => {}
            _ => {
                return Err(
                    "that version no longer stands as shown — reload the list first".into(),
                );
            }
        }
        self.version_op_internal = true;
        let value = self.run(
            "file.versions",
            serde_json::json!({ "restore": expected.index }),
        );
        self.version_op_internal = false;
        let versions = self.reconcile_versions(Self::parse_version_rows(&value?)?);
        // `file.versions` is a pure command, so `run`
        // did no mutation bookkeeping — but the
        // document was replaced whole: layout, scene
        // cache, and the content revision must move
        // with it, like undo/redo.
        self.change_target = None;
        self.finish_mutation();
        Ok(versions)
    }

    /// Compare this document (the original, unsaved
    /// changes included) with the revised document
    /// in `path` (batch 36, engine
    /// `review.compare`): the differences stand as
    /// tracked insertions, deletions, and
    /// formatting changes. Only the formats this
    /// frontend opens are offered — `.docx` and
    /// Markdown; a PDF is export-only and anything
    /// else is refused before the engine sees it.
    pub fn compare_with_path(
        &mut self,
        path: &Path,
        settings: &CompareSettings,
    ) -> Result<CompareOutcome, String> {
        match DocFormat::from_path(path) {
            Some(DocFormat::Docx | DocFormat::Markdown) => {}
            Some(DocFormat::Pdf) => {
                return Err("PDF is export-only here — compare with a .docx or .md file".into());
            }
            None => {
                return Err(format!(
                    "{}: unsupported format — compare with a .docx or .md file",
                    path.display()
                ));
            }
        }
        let Some(path) = path.to_str() else {
            return Err(format!(
                "{} has a non-UTF-8 path and cannot be compared — \
                 choose a different file name and try again",
                path.display()
            ));
        };
        self.compare(serde_json::json!({ "path": path }), settings)
    }

    /// Compare this document with revised plain
    /// text (batch 36): the engine's `text` side.
    /// Plain text carries no formatting of its own,
    /// so no formatting differences are taken from
    /// it — the panel compares files; this serves
    /// tests and the fixture.
    pub fn compare_with_text(
        &mut self,
        text: &str,
        settings: &CompareSettings,
    ) -> Result<CompareOutcome, String> {
        self.compare(serde_json::json!({ "text": text }), settings)
    }

    fn compare(
        &mut self,
        mut params: serde_json::Value,
        settings: &CompareSettings,
    ) -> Result<CompareOutcome, String> {
        // Only honoured options are sent: the engine
        // lists moves/comments/headersFooters/
        // textBoxes/fields in `notHonoured` merely
        // for being present, so sending them — even
        // off — would report a limitation the user
        // never asked about.
        params["author"] = serde_json::json!(settings.author.trim());
        params["caseChanges"] = serde_json::json!(settings.case_changes);
        params["whiteSpace"] = serde_json::json!(settings.white_space);
        params["formatting"] = serde_json::json!(settings.formatting);
        params["level"] = serde_json::json!(if settings.character_level {
            "character"
        } else {
            "word"
        });
        params["footnotes"] = serde_json::json!(settings.footnotes);
        params["showIn"] = serde_json::json!(settings.show_in.value());
        let value = self.run("review.compare", params)?;
        // The comparison has replaced the document
        // whether or not its answer parses below, so
        // identity moves first (see the untitled
        // note at the end): a malformed answer must
        // not leave Ctrl+S aimed at the original
        // file over a compared document.
        let untitled = settings.show_in != CompareShowIn::Original;
        if untitled {
            self.path = None;
            self.name = "Comparison".into();
        }
        self.change_target = None;
        // Parse strictly: a malformed answer is an
        // error, never a quiet zero dressed as "no
        // differences".
        let count = |field: &str| -> Result<usize, String> {
            value
                .get(field)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("engine compare omitted {field}"))
        };
        let changes = count("changes")?;
        let character_fallback = count("characterFallback")?;
        let author = value
            .get("author")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "engine compare omitted author".to_string())?;
        let not_honoured = value
            .get("notHonoured")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| "engine compare omitted notHonoured".to_string())?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "engine compare notHonoured was not text".to_string())
            })
            .collect::<Result<Vec<String>, String>>()?;
        // A new-document result is untitled: the
        // engine clears its own path, and the
        // bridge's path cleared with it above or
        // Ctrl+S would overwrite the original file
        // with the comparison. The saved versions
        // belonged to the original document and the
        // engine has already cleared them. Undo
        // restores the pre-compare content but stays
        // untitled — Save As names it again.
        Ok(CompareOutcome {
            changes,
            author,
            not_honoured,
            character_fallback,
            show_in: settings.show_in,
            untitled,
        })
    }

    /// Whether the selection is exactly one drawing
    /// object (picture, shape, text box) — the
    /// engine's `object_selection` condition,
    /// mirrored: same story and paragraph, spanning
    /// exactly the object marker, and the object
    /// there is a drawing.
    fn drawing_object_selected(&self) -> bool {
        let (a, b) = self.session.sel.ordered();
        if a.story != b.story
            || a.path != b.path
            || b.off != a.off + wordcraft_engine::doc::para::OBJ.len_utf8()
        {
            return false;
        }
        self.session
            .doc
            .para_at(&a)
            .and_then(|para| para.object_at(a.off))
            .is_some_and(|object| object.is_drawing())
    }

    /// How the page paints (batches 45–47):
    /// the formatting marks the user chose
    /// to always show stand in the draw
    /// list, and Show/Hide ¶ (the view
    /// flag, no toolbar control here yet)
    /// would show them all; tracked
    /// revisions and comments paint under
    /// the user's Track Changes Options
    /// whole — the exposed toggles, marks,
    /// colours, and move marks, and a
    /// restored record's unexposed values
    /// (ink, comment display)
    /// with them — never the display
    /// defaults. The screen layout
    /// beside it already leaves hidden
    /// deletions out under the same record
    /// (the engine's revision layout
    /// options), so scene and layout agree.
    fn display_options(&self) -> DisplayOptions {
        DisplayOptions {
            marks: self.session.view.marks,
            always: self.session.prefs.marks,
            revisions: self.session.prefs.markup.clone(),
            ..DisplayOptions::default()
        }
    }

    /// Extracted scene for a page (Arc-cached per paint
    /// generation; every mutating command and every paint-only
    /// view change bumps it, invalidating stale scenes).
    /// The cache is checked BEFORE `page_display` (batch 15):
    /// building the draw list first made every repaint — scroll,
    /// caret blink, pure navigation — pay display extraction
    /// for pages whose scene was already cached.
    pub fn scene(&mut self, page: usize) -> Option<Arc<PageScene>> {
        if page >= self.layout.pages.len() {
            return None;
        }
        if let Some(scene) = self.cache.get(page, self.paint_generation) {
            return Some(scene);
        }
        let page_layout = &self.layout.pages[page];
        let draws = page_display(&self.session.doc, page_layout, &self.display_options());
        Some(
            self.cache
                .get_or_extract(page, self.paint_generation, &draws, &mut self.bridge),
        )
    }

    /// Scene-cache hit/miss accounting (bench + tests).
    pub fn scene_cache_stats(&self) -> SceneCacheStats {
        self.cache.stats()
    }

    /// Unsupported/hybrid elements across all pages (#13): raster
    /// slot kinds GPUI cannot paint natively, counted. Empty +
    /// complete means fully native; empty + incomplete means
    /// "not known yet" and the banner must say so.
    ///
    /// Batch 15: the scan is incremental. Pages whose scene is
    /// already cached are counted for free; at most
    /// [`UNSUPPORTED_SCAN_BUDGET`] uncached pages are extracted
    /// per call, so a keystroke on page 20 of 46 never extracts
    /// the other 45 just to refresh the banner. A revision bump
    /// restarts the scan — partial counts from a stale revision
    /// are never reported.
    pub fn unsupported_elements(&mut self) -> UnsupportedScan {
        self.unsupported_elements_with_budget(UNSUPPORTED_SCAN_BUDGET)
    }

    /// Scan step with an explicit extract budget. The shell
    /// passes 0 while the user is actively typing (the scan
    /// restarts on every revision, so extracting off-screen
    /// pages mid-burst is pure waste) and the default budget
    /// once typing pauses; the banner reports the partial
    /// state honestly either way.
    pub fn unsupported_elements_with_budget(&mut self, budget: usize) -> UnsupportedScan {
        let total_pages = self.page_count();
        let stale = self
            .unsupported_scan
            .as_ref()
            .is_none_or(|scan| scan.content_revision != self.content_revision);
        if stale {
            self.unsupported_scan = Some(UnsupportedScanState {
                content_revision: self.content_revision,
                next_page: 0,
                counts: Vec::new(),
            });
        }
        let mut extracts = 0usize;
        loop {
            let (next_page, done) = {
                let scan = self.unsupported_scan.as_ref().expect("scan state");
                (scan.next_page, scan.next_page >= total_pages)
            };
            if done {
                break;
            }
            let cached = self.cache.peek(next_page, self.paint_generation);
            let scene = match cached {
                Some(scene) => Some(scene),
                None if extracts < budget => {
                    extracts += 1;
                    self.scene(next_page)
                }
                None => None,
            };
            let Some(scene) = scene else {
                break; // budget spent; resume next repaint
            };
            let scan = self.unsupported_scan.as_mut().expect("scan state");
            for slot in scene.raster_slots() {
                let label = match slot.kind {
                    SlotKind::FallbackRun => "fallback text runs",
                    SlotKind::Rotated => "rotated content",
                    SlotKind::Image => "images",
                    SlotKind::Shape => "shapes",
                    SlotKind::Ink => "ink",
                    SlotKind::Path => "paths",
                    SlotKind::Art => "art",
                    SlotKind::Mark => "marks",
                };
                if let Some(e) = scan.counts.iter_mut().find(|(l, _)| l == label) {
                    e.1 += 1;
                } else {
                    scan.counts.push((label.into(), 1));
                }
            }
            scan.next_page += 1;
        }
        let scan = self.unsupported_scan.as_ref().expect("scan state");
        UnsupportedScan {
            counts: scan.counts.clone(),
            scanned_pages: scan.next_page.min(total_pages),
            total_pages,
            complete: scan.next_page >= total_pages,
        }
    }

    /// Paint generation: changes whenever scenes may differ
    /// (content mutation or paint-only view change such as
    /// the spellcheck toggle). For repaint/scene purposes
    /// only — never bind a confirmation, consent, or autosave
    /// identity to it; that is [`Self::content_revision`]
    /// (Dot PR #34 P3).
    pub fn paint_generation(&self) -> u64 {
        self.paint_generation
    }

    /// Content revision: changes only when the document
    /// itself changes. Confirmations, lossy-save consent,
    /// autosave identity, and content caches bind to this,
    /// so a paint-only spellcheck toggle neither disarms nor
    /// re-arms them (Dot PR #34 P3).
    pub fn content_revision(&self) -> u64 {
        self.content_revision
    }

    /// Legacy alias for [`Self::paint_generation`], kept for
    /// the many tests that pin "mutation bumps, navigation /
    /// refusal does not". New code must pick paint vs content
    /// explicitly.
    pub fn revision(&self) -> u64 {
        self.paint_generation
    }

    pub fn dirty(&self) -> bool {
        self.session.dirty
    }

    pub fn has_selection(&self) -> bool {
        !self.session.sel.is_collapsed()
    }

    /// Click/drag hit-test: page points -> engine position. Without
    /// `extend` the selection collapses to the hit; with it the anchor
    /// stays and only the focus moves (drag selection). A direct
    /// `hit` ends any armed drag gesture.
    pub fn hit(&mut self, page: usize, x: f32, y: f32, extend: bool) -> bool {
        self.drag = None;
        self.hit_inner(page, x, y, extend)
    }

    /// End the armed drag gesture without touching the
    /// selection: mouse-up, focus/window-activation loss, or
    /// an editing key while the button is held (Dot PR #26
    /// P2). Later `drag_to` calls are refused until the next
    /// successful `click` arms a fresh gesture.
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Whether a drag gesture is currently armed (shell/test
    /// observability; the revision fence still applies).
    pub fn drag_active(&self) -> bool {
        self.drag.is_some()
    }

    /// Story mouse hit-testing targets (batch 19): the
    /// header/footer story while the caret is editing
    /// one, so clicks and drags reposition inside it
    /// instead of jumping back to the body; the body
    /// otherwise (entering a header/footer is the
    /// toolbar's job, leaving it Close / Esc).
    fn hit_story(&self) -> StoryRef {
        if self.header_footer_kind().is_some() {
            self.session.sel.focus.story
        } else {
            StoryRef::Body
        }
    }

    fn hit_inner(&mut self, page: usize, x: f32, y: f32, extend: bool) -> bool {
        let Some(pos) = self.layout.hit(page, x, y, self.hit_story()) else {
            return false;
        };
        self.session.page_hint = page;
        let before = self.session.sel.clone();
        if extend {
            self.session.sel.focus = pos;
        } else {
            self.session.sel = Selection::caret(pos);
        }
        if self.session.sel != before {
            self.change_target = None;
        }
        true
    }

    /// Mouse press (batch 9): single click places the caret,
    /// double-click selects the word, triple-click (and beyond)
    /// the paragraph — engine `select.word`/`select.paragraph`
    /// at the hit position. Shift-click extends from the anchor
    /// regardless of click count. A unit click arms unit-wise
    /// drag extension (`drag_to`).
    pub fn click(&mut self, page: usize, x: f32, y: f32, click_count: usize, shift: bool) -> bool {
        self.drag = None;
        if shift {
            if !self.hit_inner(page, x, y, true) {
                return false;
            }
            self.arm_drag(None);
            return true;
        }
        if !self.hit_inner(page, x, y, false) {
            return false;
        }
        let paragraph = match click_count {
            0 | 1 => {
                self.arm_drag(None);
                return true;
            }
            2 => false,
            _ => true,
        };
        let selected = if paragraph {
            self.select_paragraph()
        } else {
            self.select_word()
        };
        let unit = if selected.is_ok() && self.has_selection() {
            let (start, end) = self.session.sel.ordered();
            Some(DragUnit {
                start,
                end,
                paragraph,
            })
        } else {
            None
        };
        self.arm_drag(unit);
        true
    }

    /// Arm a drag gesture fenced to the current content
    /// revision. `select.word`/`select.paragraph` are pure
    /// commands, so the revision captured here is the one the
    /// anchor/unit positions were computed against.
    fn arm_drag(&mut self, unit: Option<DragUnit>) {
        self.drag = Some(DragGesture {
            content_revision: self.content_revision,
            unit,
        });
    }

    /// Drag motion while the button is held. After a plain
    /// click this is character-wise extension; after a
    /// double/triple click the selection grows a whole
    /// word/paragraph at a time from the clicked unit, in
    /// either direction, and shrinks back to exactly that
    /// unit when the pointer returns inside it.
    pub fn drag_to(&mut self, page: usize, x: f32, y: f32) -> bool {
        // Revision fence (Dot PR #26 P2): no armed gesture, or
        // the document mutated since the press (edit while the
        // button was held), means the anchor/unit positions
        // are stale. Refuse and disarm — never extend a
        // selection from positions computed against other text.
        let Some(gesture) = self.drag.clone() else {
            return false;
        };
        if gesture.content_revision != self.content_revision {
            self.drag = None;
            return false;
        }
        let Some(pos) = self.layout.hit(page, x, y, self.hit_story()) else {
            // Pointer outside the text area: gesture stays
            // armed and resumes when it re-enters, unlike a
            // fence refusal above which disarms for good.
            return true;
        };
        self.session.page_hint = page;
        let Some(unit) = gesture.unit else {
            let before = self.session.sel.clone();
            self.session.sel.focus = pos;
            if self.session.sel != before {
                self.change_target = None;
            }
            return true;
        };
        // Engine `select.dragUnit` owns the unit semantics
        // (anchor at the clicked unit's start/end by drag
        // direction, whole units only).
        let params = serde_json::json!({
            "unit": if unit.paragraph { "paragraph" } else { "word" },
            "start": serde_json::to_value(&unit.start).unwrap_or_default(),
            "end": serde_json::to_value(&unit.end).unwrap_or_default(),
            "pos": serde_json::to_value(&pos).unwrap_or_default(),
        });
        let _ = self.run("select.dragUnit", params);
        true
    }

    /// Read-only hit probe for `character_index_for_point`:
    /// (paragraph key, paragraph plain text, byte offset) at the
    /// point. The key lets the shell reject offsets into a paragraph
    /// other than the caret paragraph (the input model is caret-
    /// paragraph-relative). Takes `&self` — selection and page hint
    /// cannot move.
    pub fn hit_probe(&self, page: usize, x: f32, y: f32) -> Option<(String, String, usize)> {
        let pos = self.layout.hit(page, x, y, self.hit_story())?;
        let text = self
            .session
            .doc
            .para_at(&pos)
            .map(|p| p.plain_text())
            .unwrap_or_default();
        Some((format!("{:?}:{}", pos.story, pos.path), text, pos.off))
    }

    /// Caret geometry (page, rect in page points); width may be 0 for
    /// upright text — the shell paints a 2px bar.
    pub fn caret_rect(&self) -> Option<(usize, Rect)> {
        let c = self
            .layout
            .caret_on(&self.session.sel.focus, self.session.page_hint)?;
        Some((
            c.page,
            Rect {
                x: c.x,
                y: c.top,
                w: c.width,
                h: c.height,
            },
        ))
    }

    /// Selection highlight rects (page, rect in page points).
    /// Whole-cell selections (batch 13: Select Cell / Row /
    /// Column / Table) shade the picked cells themselves —
    /// empty cells included, and never the cells between the
    /// corners of a column selection, which a stream
    /// highlight would paint. A stream selection shades its
    /// text, with any table row it takes whole shaded as
    /// cells (engine `table_mouse` geometry, the same the
    /// upstream frontend paints). A selected empty cell is
    /// a collapsed stream selection, so the cell range is
    /// checked before the collapsed shortcut.
    pub fn selection_rects(&self) -> Vec<(usize, Rect)> {
        let rects = if let Some(range) = self.session.cell_range() {
            wordcraft_engine::cmd::table_mouse::cell_rects(&self.layout, &self.session.doc, range)
        } else if self.session.sel.is_collapsed() {
            return Vec::new();
        } else {
            let (a, b) = self.session.sel.ordered();
            wordcraft_engine::cmd::table_mouse::selection_rects(
                &self.layout,
                &self.session.doc,
                &a,
                &b,
                self.session.page_hint,
            )
        };
        rects
            .into_iter()
            .map(|(page, r)| {
                (
                    page,
                    Rect {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    },
                )
            })
            .collect()
    }

    /// Run an engine command. Mutating commands refresh layout and
    /// bump the scene revision; pure navigation does neither.
    pub fn run(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        // Test-only oracle (batch 50, Dot PR #66
        // P3): count the commands that persist the
        // custom dictionary, so an unknown-state
        // act can assert it ran zero of them while
        // the writer stood usable.
        #[cfg(test)]
        if id == "review.addToDictionary"
            || (id == "file.options"
                && (params.get("addWords").is_some() || params.get("removeWords").is_some()))
        {
            self.dictionary_save_calls += 1;
        }
        let mutates = self
            .session
            .registry
            .get(id)
            .map(|spec| spec.mutates)
            .unwrap_or(true);
        let before_sel = self.session.sel.clone();
        // The preview record standing at this history
        // position, before the command moves either:
        // undo back to here restores it (batch 29,
        // Dot PR #46). Noted for pure commands too —
        // a recipients load or a preview flip that
        // changes no field result still changes what
        // this position's document shows.
        self.note_merge_preview_history();
        let out = match self.session.run(id, &params) {
            Ok(out) => out,
            Err(e) => {
                // A refused command that still moved the
                // selection ends the navigated change,
                // like any other selection move.
                if self.session.sel != before_sel {
                    self.change_target = None;
                }
                return Err(e.to_string());
            }
        };
        // Version-snapshot identity (batch 36, Dot PR
        // #53 P2): a save/restore driven through this
        // raw route, or a compare whose result clears
        // the snapshots, changes the list where the
        // typed save/restore cannot watch it happen —
        // label+date twins make the shift unprovable
        // after the fact, so identity is forgotten
        // and the next read re-identifies every row
        // under a new generation. The typed operations
        // set `version_op_internal` and reconcile
        // themselves; a plain list read changes
        // nothing.
        let versions_changed_outside = match id {
            "file.versions" => {
                !self.version_op_internal
                    && ["save", "restore"]
                        .iter()
                        .any(|key| params.get(key).is_some_and(|v| !v.is_null()))
            }
            "review.compare" => {
                params.get("showIn").and_then(serde_json::Value::as_str) != Some("original")
                    || params.get("original").is_some_and(|v| !v.is_null())
            }
            _ => false,
        };
        if versions_changed_outside {
            self.invalidate_versions_identity();
        }
        // The navigated tracked change (batch 22) is for
        // the Accept/Reject that follows it: any other
        // command that edits or moves the selection
        // forgets it, mirroring the engine's own target.
        // Change navigation and Accept/Reject set or end
        // it themselves; reading the change list keeps it.
        if !matches!(
            id,
            "review.nextChange"
                | "review.previousChange"
                | "review.accept"
                | "review.reject"
                | "review.acceptAndNext"
                | "review.rejectAndNext"
                | "review.changes"
        ) && (mutates || self.session.sel != before_sel)
        {
            self.change_target = None;
        }
        if mutates {
            self.finish_mutation();
        }
        // Undo/redo swapped the document; the preview
        // record standing at the position landed on
        // swaps with it, so body, heading, and a
        // current-record Finish name one recipient
        // (batch 29, Dot PR #46). The bridge's own
        // undo/redo finish the mutation after this,
        // noting the restored record at its position.
        if matches!(id, "edit.undo" | "edit.redo") {
            self.restore_merge_preview_history();
        } else if id.starts_with("mailings.") {
            // Pure mailings commands (start, recipients
            // by this route, check) move no history
            // position but can move the record standing
            // at it.
            self.note_merge_preview_history();
        }
        Ok(out)
    }

    /// Bookkeeping after a mutation reaches its final state:
    /// cancel any armed drag gesture (its anchor/unit
    /// positions describe the pre-edit text, Dot PR #26 P2),
    /// lay out the final document, and bump the scene
    /// revision so revision-keyed caches re-extract. Callers
    /// that still have to correct the document after an
    /// engine command must do so *before* this — the engine
    /// layout cache is keyed by session revision, so laying
    /// out an intermediate state caches it under the
    /// revision the corrected document then inherits
    /// (Dot PR #27 round 3 P2).
    fn finish_mutation(&mut self) {
        self.drag = None;
        self.layout = self.session.layout();
        // A content change is also a paint change: both
        // generations advance together here, and only here
        // (plus undo/redo/replace, which funnel through this).
        self.paint_generation += 1;
        self.content_revision += 1;
        self.edits_since_save += 1;
        self.edits_since_autosave += 1;
        // The preview record standing at the history
        // position this mutation landed on (batch 29,
        // Dot PR #46): redo back to here restores it.
        self.note_merge_preview_history();
    }

    // --- Editing (#11): every mutation is an engine command, so
    // undo/dirty/layout stay engine-owned. `run` bumps revision.

    pub fn insert_text(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        if text.contains('\n') || text.contains('\r') {
            self.run("edit.pasteText", serde_json::json!({ "text": text }))?;
        } else {
            self.run("text.insert", serde_json::json!({ "text": text }))?;
        }
        Ok(())
    }

    pub fn backspace(&mut self) -> Result<(), String> {
        self.run("text.backspace", serde_json::json!({}))?;
        Ok(())
    }

    pub fn delete_forward(&mut self) -> Result<(), String> {
        self.run("text.delete", serde_json::json!({}))?;
        Ok(())
    }

    pub fn new_paragraph(&mut self) -> Result<(), String> {
        self.run("text.newParagraph", serde_json::json!({}))?;
        Ok(())
    }

    /// Insert a page break at the caret (batch 30,
    /// for the print fixture): the engine's
    /// `insert.pageBreak`, replacing the selection
    /// as Word does.
    pub fn insert_page_break(&mut self) -> Result<(), String> {
        self.run("insert.pageBreak", serde_json::json!({}))?;
        Ok(())
    }

    /// Tab (engine `text.tab`): in a table, move to the
    /// next cell and select its content, adding a row after
    /// the last cell (Word behavior, one undo step for the
    /// added row); in a list item at its start, demote;
    /// elsewhere insert a tab character / indent. The shell
    /// routes list Tab through `indent` for the style-only
    /// normalization, but a table cell always wins over the
    /// list rule (see the shell key handler).
    ///
    /// Pure cell navigation is not an edit: it adds no undo
    /// step, does not clear the redo stack, and does not
    /// dirty the document (Word behavior). The engine
    /// command is mutating (it can add the row / demote /
    /// type a tab), and its checkpoint counts a selection
    /// change as a change, so navigation runs it under a
    /// snapshot and restores the history/dirty state,
    /// keeping only the new selection — see
    /// `navigate_table`.
    pub fn tab(&mut self) -> Result<(), String> {
        if self.table_state().is_some() && !self.in_last_cell() {
            return self.navigate_table("text.tab");
        }
        self.run("text.tab", serde_json::json!({}))?;
        Ok(())
    }

    /// Shift+Tab (engine `text.backTab`): in a table, move
    /// to the previous cell (a no-op in the first cell,
    /// navigation only — no undo step, redo preserved, as
    /// with [`Self::tab`]); in a list item, promote;
    /// elsewhere outdent. The shell only calls this in a
    /// table or a list, so Shift+Tab on a plain paragraph
    /// stays a no-op there.
    pub fn back_tab(&mut self) -> Result<(), String> {
        if self.table_state().is_some() {
            return self.navigate_table("text.backTab");
        }
        self.run("text.backTab", serde_json::json!({}))?;
        Ok(())
    }

    /// Whether the caret is in the last cell of the last
    /// row of its innermost table — where Tab adds a row
    /// instead of only navigating.
    fn in_last_cell(&self) -> bool {
        let focus = &self.session.sel.focus;
        let Some((table_path, row, col)) = focus.path.cell() else {
            return false;
        };
        let Some(table) = self.session.doc.table(focus.story, &table_path) else {
            return false;
        };
        row + 1 >= table.rows.len()
            && table
                .rows
                .get(row)
                .is_some_and(|r| col + 1 >= r.cells.len())
    }

    /// Run a cell-navigation command (`text.tab` /
    /// `text.backTab`) keeping only its selection: the
    /// snapshot restore puts back the document (unchanged
    /// by navigation), undo/redo stacks, and dirty flag
    /// the mutating command's checkpoint would otherwise
    /// consume, then the new selection is re-applied.
    /// Typing is closed so text typed in the next cell is
    /// its own undo step, never joined to the previous
    /// cell's. No bridge revision bump: the document and
    /// its scenes did not change, only the selection.
    fn navigate_table(&mut self, command: &str) -> Result<(), String> {
        self.drag = None;
        let snapshot = self.session.edit_snapshot();
        match self.session.run(command, &serde_json::json!({})) {
            Ok(_) => {
                let selection = self.session.sel.clone();
                self.session.restore(snapshot);
                if self.session.sel != selection {
                    self.change_target = None;
                }
                self.session.sel = selection;
                self.session.close_typing();
                if let Some((page, _)) = self.caret_rect() {
                    self.session.page_hint = page;
                }
                Ok(())
            }
            Err(e) => {
                self.session.restore(snapshot);
                Err(e.to_string())
            }
        }
    }

    // --- Tables (batch 13): every mutation is an engine
    // command (`insert.table`, `table.insertRow*`,
    // `table.insertColumn*`, `table.deleteRow/Column`,
    // `table.select*`), so undo grouping, the protected
    // guard, merged-cell handling, and .docx round-trip
    // are the engine's own.

    /// Table state at the caret, or `None` outside a table
    /// (see [`TableState`]). Read-only.
    pub fn table_state(&self) -> Option<TableState> {
        let focus = &self.session.sel.focus;
        let (table_path, row, col) = focus.path.cell()?;
        let table = self.session.doc.table(focus.story, &table_path)?;
        Some(TableState {
            rows: table.rows.len(),
            cols: table.cols(),
            row,
            // Grid column, not cell index (see TableState).
            col: table.grid_col(row, col),
            col_span: table
                .rows
                .get(row)
                .and_then(|r| r.cells.get(col))
                .map(|c| c.span())
                .unwrap_or(1),
        })
    }

    /// Insert a `rows` × `cols` table at the caret (engine
    /// `insert.table`): it replaces the selection, splits
    /// the caret paragraph as Word does, keeps a paragraph
    /// after the table, and leaves the caret in the first
    /// cell. Inside a cell it inserts a nested table.
    /// Sizes outside `1..=MAX_TABLE_ROWS` ×
    /// `1..=MAX_TABLE_COLS` are refused before any command
    /// runs — no dirty flag, revision bump, or undo step —
    /// rather than silently clamped to a different size
    /// than picked. Undoable; a protected document refuses
    /// through the engine guard with no mutation.
    pub fn insert_table(&mut self, rows: usize, cols: usize) -> Result<(), String> {
        if !(1..=MAX_TABLE_ROWS).contains(&rows) || !(1..=MAX_TABLE_COLS).contains(&cols) {
            return Err(format!(
                "table size must be 1–{MAX_TABLE_ROWS} rows × 1–{MAX_TABLE_COLS} columns"
            ));
        }
        self.run(
            "insert.table",
            serde_json::json!({ "rows": rows, "cols": cols }),
        )?;
        Ok(())
    }

    /// Insert a picture from a file at the caret (engine
    /// `insert.picture`, batch 18): inline, natural size
    /// at 96 ppi fitted to the text column, replacing
    /// the selection, caret after it. The engine probes
    /// the file's magic bytes (PNG, JPEG, GIF, WebP, BMP,
    /// TIFF, WMF, EMF) and refuses anything else — the
    /// extension is never trusted. A missing/non-file
    /// path and a file over the engine's 200 MB cap are
    /// refused here before any command runs, so no
    /// dirty flag, revision bump, or undo step. A
    /// non-UTF-8 path is refused too: the engine command
    /// takes a JSON string, and a lossy conversion would
    /// collapse distinct paths (differing only in invalid
    /// bytes) onto one replacement-character path, which
    /// could insert a different file than the one picked
    /// (Dot PR #35 P2). The file name becomes the alt
    /// text. Undoable; a protected document refuses
    /// through the engine guard.
    pub fn insert_image(&mut self, path: &Path) -> Result<(), String> {
        let Some(path_str) = path.to_str() else {
            return Err(format!(
                "picture {} has a non-UTF-8 path and cannot be inserted — rename it and try again",
                path.display()
            ));
        };
        let meta = std::fs::metadata(path)
            .map_err(|e| format!("picture {} cannot be read: {e}", path.display()))?;
        if !meta.is_file() {
            return Err(format!("picture {} is not a file", path.display()));
        }
        if meta.len() > 200 << 20 {
            return Err(format!("picture {} is larger than 200 MB", path.display()));
        }
        // The whole path is UTF-8 (checked above), so the
        // file name is too — no lossy alt text either.
        let alt = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        self.run(
            "insert.picture",
            serde_json::json!({ "path": path_str, "alt": alt }),
        )?;
        Ok(())
    }

    /// The picture the panel may resize / re-describe
    /// (batch 19, see [`PictureState`]). Read-only: the
    /// scan mirrors engine `selected()` targeting — the
    /// drawings in the selection range, or at / just
    /// before a collapsed caret — and reports a state
    /// only for exactly one targeted drawing that is a
    /// picture, so what the panel shows is exactly what
    /// `picture.size` / `picture.altText` would change.
    pub fn picture_state(&self) -> Option<PictureState> {
        use wordcraft_engine::doc::InlineObject;
        let (a, b) = self.session.sel.ordered();
        let story = a.story;
        let paths = if a == b {
            vec![a.path.clone()]
        } else {
            self.session.doc.paths_between(&a, &b)
        };
        let mut found: Option<PictureState> = None;
        for path in paths {
            let Some(para) = self.session.doc.para(story, &path) else {
                continue;
            };
            for off in para.object_offsets() {
                let inside = if a == b {
                    // Just before the caret wins over at the
                    // caret, as in the engine: offsets ascend,
                    // so the earlier object is seen first and
                    // a second one means "not exactly one".
                    off + wordcraft_engine::doc::para::OBJ.len_utf8() == a.off || off == a.off
                } else {
                    (path != a.path || off >= a.off) && (path != b.path || off < b.off)
                };
                if !inside {
                    continue;
                }
                let Some(object) = para.object_at(off).filter(|o| o.is_drawing()) else {
                    continue;
                };
                if found.is_some() {
                    // A collapsed caret between two pictures
                    // targets the one before it, as in the
                    // engine; a range over two drawings
                    // targets both and reports neither.
                    return if a == b { found } else { None };
                }
                match object {
                    InlineObject::Image {
                        w, h, alt, float, ..
                    } => {
                        // Effective frame (Dot PR #36 P2): a
                        // picture sized as a share of the page
                        // or a margin (`rel_w` / `rel_h`) is
                        // drawn — and resized by the engine,
                        // which plans from the drawn frame —
                        // at the layout size, not its stored
                        // `w` / `h`. Report what is shown, so
                        // the panel heading and the exact-width
                        // preflight use the same geometry the
                        // engine will. No layout occurrence
                        // (hidden / unplaced) falls back to the
                        // stored frame, as the engine does.
                        let (width_pt, height_pt) =
                            if float.rel_w.is_some() || float.rel_h.is_some() {
                                let pos = Pos {
                                    story,
                                    path: path.clone(),
                                    off,
                                };
                                self.layout
                                    .object(&pos, self.session.page_hint)
                                    .map_or((*w, *h), |hit| (hit.rect.w, hit.rect.h))
                            } else {
                                (*w, *h)
                            };
                        found = Some(PictureState {
                            width_pt,
                            height_pt,
                            alt: alt.clone(),
                        });
                    }
                    // The one targeted drawing is not a
                    // picture: the panel has nothing to do.
                    _ => return None,
                }
            }
        }
        found
    }

    /// Resize the panel picture to `percent` of its
    /// current size (engine `picture.size` `scale`,
    /// batch 19), proportions kept. Refused before any
    /// command runs — no dirty flag, revision bump, or
    /// undo step — when no picture is targeted, the
    /// percent is not finite or outside 1–1000, or it
    /// is exactly 100 (a no-op must not checkpoint).
    /// The engine still fits the result into its
    /// 1–4000 pt frame limits, proportions kept.
    /// Undoable; protected guard applies.
    pub fn resize_picture_percent(&mut self, percent: f32) -> Result<(), String> {
        if self.picture_state().is_none() {
            return Err("select a picture first".into());
        }
        if !percent.is_finite() || !(1.0..=1000.0).contains(&percent) {
            return Err("picture scale must be 1–1000%".into());
        }
        if percent == 100.0 {
            return Ok(());
        }
        self.run("picture.size", serde_json::json!({ "scale": percent }))?;
        Ok(())
    }

    /// Resize the panel picture to `width_pt` points
    /// wide (engine `picture.size` `width`, batch 19),
    /// height following the proportions. Refused
    /// before any command runs — geometry, revision,
    /// dirty flag, and undo history all untouched, the
    /// reason returned for the status bar — when no
    /// picture is targeted, the width is not finite or
    /// outside the engine's 1–4000 pt frame limits, or
    /// the height the proportions imply is outside
    /// those limits (Dot PR #36 P2): the engine fits an
    /// out-of-range frame by scaling both sides, so it
    /// would silently deliver a different width than
    /// typed. The preflight uses the effective frame
    /// [`Self::picture_state`] reports (a page/margin
    /// share sizes the picture, not its stored frame),
    /// exactly as the engine plans the resize. Already
    /// being that width is a no-op with no checkpoint.
    /// Undoable; protected guard applies.
    pub fn resize_picture_width(&mut self, width_pt: f32) -> Result<(), String> {
        let Some(state) = self.picture_state() else {
            return Err("select a picture first".into());
        };
        if !width_pt.is_finite() || !(1.0..=4000.0).contains(&width_pt) {
            return Err("picture width must be 1–4000 pt".into());
        }
        if (width_pt - state.width_pt).abs() < 0.01 {
            return Ok(());
        }
        let height_pt = state.height_pt * width_pt / state.width_pt;
        if !height_pt.is_finite() || !(1.0..=4000.0).contains(&height_pt) {
            return Err(format!(
                "picture width {width_pt:.1} pt would make its height {height_pt:.1} pt, outside 1–4000 pt"
            ));
        }
        self.run("picture.size", serde_json::json!({ "width": width_pt }))?;
        Ok(())
    }

    /// Restore the panel picture to its original size
    /// (engine `picture.size` `original`, batch 19):
    /// its pixels at 96 ppi less what is cropped.
    /// Refused before any command runs when no picture
    /// is targeted; a picture whose image cannot be
    /// read is refused by the engine. Undoable;
    /// protected guard applies.
    pub fn reset_picture_size(&mut self) -> Result<(), String> {
        if self.picture_state().is_none() {
            return Err("select a picture first".into());
        }
        self.run("picture.size", serde_json::json!({ "original": true }))?;
        Ok(())
    }

    /// Set the panel picture's alt text (engine
    /// `picture.altText`, batch 19). The text is stored
    /// verbatim except the engine's own 10,000-character
    /// cap; longer text is refused here instead of
    /// being silently truncated to a description the
    /// user did not write. Setting the text it already
    /// has is a no-op with no checkpoint. Refused
    /// before any command runs when no picture is
    /// targeted. Undoable; protected guard applies;
    /// round-trips in .docx (`wp:docPr/@descr`).
    pub fn set_picture_alt(&mut self, text: &str) -> Result<(), String> {
        let Some(state) = self.picture_state() else {
            return Err("select a picture first".into());
        };
        if text.chars().count() > 10_000 {
            return Err("alt text is longer than 10,000 characters".into());
        }
        if text == state.alt {
            return Ok(());
        }
        self.run("picture.altText", serde_json::json!({ "text": text }))?;
        Ok(())
    }

    /// Which header/footer story the caret is in
    /// (batch 19), if any. Read-only.
    pub fn header_footer_kind(&self) -> Option<HeaderFooterKind> {
        use wordcraft_engine::doc::PartKind;
        let StoryRef::Part(id) = self.session.sel.focus.story else {
            return None;
        };
        match self.session.doc.parts.get(&id).map(|part| part.kind) {
            Some(PartKind::Header) => Some(HeaderFooterKind::Header),
            Some(PartKind::Footer) => Some(HeaderFooterKind::Footer),
            _ => None,
        }
    }

    /// Edit the header or footer the caret's page shows
    /// (engine `insert.editHeader` / `insert.editFooter`,
    /// batch 19): the caret moves into that story —
    /// created empty first when the page shows none —
    /// and typing then edits it like body text. Close
    /// with [`Self::close_header_footer`] to return to
    /// the body selection the user left.
    ///
    /// Entering an existing header/footer is pure
    /// navigation: no dirty flag, no content-revision
    /// bump, no undo step (the engine command touches
    /// its dirty flag on entry; that is restored here
    /// when nothing was created). Creating one is a
    /// real, undoable edit and bumps like any other —
    /// detected by the undo mark, because the engine
    /// marks the edit command pure and creates the
    /// part in a nested mutating command.
    ///
    /// Switching straight from one story to the other
    /// (Header while editing the footer, or the reverse)
    /// preserves the page being edited (Dot PR #36 P2):
    /// without an explicit page the engine falls back to
    /// the *default* slot when the caret is not in the
    /// body, so a first-page header would switch to the
    /// default footer — creating it if absent — instead
    /// of the first-page footer that page shows. The
    /// page hint names the page whose story is open; it
    /// is clamped in case the document shrank under it.
    /// From the body no page is passed: the engine uses
    /// the caret's own page. Either way the saved body
    /// selection is untouched, so Close still returns
    /// to exactly where the user left the body.
    pub fn edit_header_footer(&mut self, kind: HeaderFooterKind) -> Result<(), String> {
        let command = match kind {
            HeaderFooterKind::Header => "insert.editHeader",
            HeaderFooterKind::Footer => "insert.editFooter",
        };
        let params = if self.header_footer_kind().is_some() {
            let page = self
                .session
                .page_hint
                .min(self.layout.pages.len().saturating_sub(1));
            serde_json::json!({ "page": page })
        } else {
            serde_json::json!({})
        };
        self.run_header_footer(command, params)
    }

    /// Close header/footer editing (engine
    /// `insert.closeHeader`, batch 19): back to the
    /// body selection the user left. A header/footer
    /// created by [`Self::edit_header_footer`] and left
    /// empty is removed again (the engine's own undo
    /// step, so the content revision bumps); one with
    /// text stays. Outside a header/footer this is a
    /// total no-op — no command, no bump.
    pub fn close_header_footer(&mut self) -> Result<(), String> {
        if self.header_footer_kind().is_none() {
            return Ok(());
        }
        self.run_header_footer("insert.closeHeader", serde_json::json!({}))
    }

    /// Run one header/footer command and bookkeep what
    /// it actually did: the engine marks these commands
    /// pure, yet creating a part (edit with none shown)
    /// and removing a still-empty created part (close)
    /// are nested mutating commands with undo steps.
    /// An undo-mark move is therefore a content
    /// mutation and finishes like one; without it the
    /// command only moved the caret, so the dirty flag
    /// the engine touches on entry is restored and
    /// neither revision moves.
    fn run_header_footer(
        &mut self,
        command: &str,
        params: serde_json::Value,
    ) -> Result<(), String> {
        let dirty_before = self.session.dirty;
        let undo_mark_before = self.session.undo_mark();
        self.run(command, params)?;
        if self.session.undo_mark() != undo_mark_before {
            self.finish_mutation();
        } else {
            self.session.dirty = dirty_before;
            self.drag = None;
        }
        // The hint must keep naming the page whose story
        // is open (or the body page Close returned to),
        // creation included: a header/footer switch
        // preserves exactly this page. `caret_rect`
        // prefers the hinted occurrence, so a story shown
        // on many pages keeps the page being edited.
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(())
    }

    // --- Notes and comments (batch 21): footnotes,
    // endnotes, and comments are engine commands
    // (`references.footnote` / `references.endnote` /
    // `references.notes` / `references.nextFootnote`,
    // `review.newComment` / `review.reply` /
    // `review.editComment` / `review.deleteComment` /
    // `review.resolveComment` / `review.comments` /
    // `review.nextComment` / `review.previousComment`),
    // so numbering, note placement, comment threading,
    // the protected guard, undo grouping, and .docx
    // round-trip are the engine's own. The editor layout
    // carries no comment balloons (the engine shows
    // comments in a pane), so the shell lists comments
    // in a panel; footnotes/endnotes lay out on the
    // page itself.

    /// Which note story the caret is in (batch 21), if
    /// any. Read-only.
    pub fn note_kind_at_caret(&self) -> Option<NoteKind> {
        use wordcraft_engine::doc::PartKind;
        let StoryRef::Part(id) = self.session.sel.focus.story else {
            return None;
        };
        match self.session.doc.parts.get(&id).map(|part| part.kind) {
            Some(PartKind::Footnote) => Some(NoteKind::Footnote),
            Some(PartKind::Endnote) => Some(NoteKind::Endnote),
            _ => None,
        }
    }

    /// Insert a footnote/endnote at the caret (engine
    /// `references.footnote` / `references.endnote`,
    /// batch 21): the reference mark lands in the body
    /// and, like Word, the caret moves into the new
    /// note so typing writes it; return with
    /// [`Self::return_to_body`]. A selection is never
    /// deleted by the insert: the engine command
    /// replaces the selection with the mark, so the
    /// bridge first collapses a selection to its end —
    /// the mark lands after the selected text, which
    /// stays. Only from the body: a note reference
    /// inside a header, footer, note, comment, or text
    /// box is refused before any command runs (the
    /// engine's note navigation and numbering are
    /// body-anchored), and the refusal changes nothing.
    /// A refusal by the protected guard also changes
    /// nothing — in particular the selection the bridge
    /// collapsed for the insert is restored exactly,
    /// backward selections included (Dot PR #38 P2:
    /// collapsing first and then refusing silently ate
    /// the user's selection). Undoable; the protected
    /// guard applies.
    pub fn insert_note(&mut self, kind: NoteKind) -> Result<(), String> {
        if self.session.sel.focus.story != StoryRef::Body {
            return Err(format!(
                "insert a {} from the body text — the caret is not in the body",
                kind.label()
            ));
        }
        // Snapshot before collapsing: a refused insert
        // restores document, history, dirty flag, and
        // the exact selection (anchor and focus, so a
        // backward selection stays backward).
        let snapshot = self.session.edit_snapshot();
        let (_, end) = self.session.sel.ordered();
        self.session.sel = Selection::caret(end);
        let command = match kind {
            NoteKind::Footnote => "references.footnote",
            NoteKind::Endnote => "references.endnote",
        };
        if let Err(e) = self.run(command, serde_json::json!({})) {
            self.session.restore(snapshot);
            return Err(e);
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(())
    }

    /// Return from a note to the body (batch 21): the
    /// caret lands just after this note's reference
    /// mark in the body — found by scanning for the
    /// mark itself, so it is right for a note the user
    /// clicked into as well as one just inserted, and
    /// stays right however the note text was edited.
    /// A note whose mark is gone (an orphaned part from
    /// a file) returns to the document start instead of
    /// stranding the caret. Outside a note this is a
    /// total no-op. Pure navigation: no dirty flag, no
    /// content-revision bump, no undo step.
    pub fn return_to_body(&mut self) -> bool {
        use wordcraft_engine::doc::InlineObject;
        let StoryRef::Part(id) = self.session.sel.focus.story else {
            return false;
        };
        if self.note_kind_at_caret().is_none() {
            return false;
        }
        let mut target = None;
        for path in self.session.doc.para_paths(StoryRef::Body) {
            let Some(para) = self.session.doc.para(StoryRef::Body, &path) else {
                continue;
            };
            for off in para.object_offsets() {
                if let Some(InlineObject::NoteRef { id: mark, .. }) = para.object_at(off)
                    && *mark == id
                {
                    target = Some(Pos {
                        story: StoryRef::Body,
                        path: path.clone(),
                        off: off + wordcraft_engine::doc::para::OBJ.len_utf8(),
                    });
                    break;
                }
            }
            if target.is_some() {
                break;
            }
        }
        self.drag = None;
        let target = target.unwrap_or_else(|| Pos {
            story: StoryRef::Body,
            path: self
                .session
                .doc
                .para_paths(StoryRef::Body)
                .into_iter()
                .next()
                .unwrap_or_default(),
            off: 0,
        });
        let before = self.session.sel.clone();
        self.session.sel = Selection::caret(target);
        if self.session.sel != before {
            self.change_target = None;
        }
        self.session.close_typing();
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        true
    }

    /// Every footnote/endnote (see [`NoteEntry`]), from
    /// the engine's pure `references.notes`. Read-only:
    /// no dirty flag, no revision bump.
    pub fn notes(&mut self) -> Vec<NoteEntry> {
        let value = self
            .run("references.notes", serde_json::json!({}))
            .unwrap_or_default();
        let Some(list) = value.as_array() else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|entry| {
                let kind = match entry.get("kind")?.as_str()? {
                    "footnote" => NoteKind::Footnote,
                    "endnote" => NoteKind::Endnote,
                    _ => return None,
                };
                Some(NoteEntry {
                    id: u32::try_from(entry.get("id")?.as_u64()?).ok()?,
                    kind,
                    text: entry
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                })
            })
            .collect()
    }

    /// Move the caret to the next footnote reference in
    /// the body, wrapping to the first (engine
    /// `references.nextFootnote`, batch 21). Returns
    /// whether the caret actually moved — with no
    /// footnotes it stays and this is false, so the
    /// shell never claims a jump that did not happen.
    /// Endnotes have no engine next command; that gap
    /// is stated, not papered over. Pure navigation.
    pub fn next_footnote(&mut self) -> Result<bool, String> {
        let before = self.session.sel.clone();
        self.run("references.nextFootnote", serde_json::json!({}))?;
        let moved = self.session.sel != before;
        if moved {
            self.drag = None;
            self.session.close_typing();
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
        }
        Ok(moved)
    }

    /// Every comment and reply in reading order (see
    /// [`CommentEntry`]), from the engine's pure
    /// `review.comments`. Read-only.
    pub fn comments(&mut self) -> Vec<CommentEntry> {
        let value = self
            .run("review.comments", serde_json::json!({}))
            .unwrap_or_default();
        let Some(list) = value.as_array() else {
            return Vec::new();
        };
        let mut entries: Vec<CommentEntry> = list
            .iter()
            .filter_map(|entry| {
                Some(CommentEntry {
                    id: u32::try_from(entry.get("id")?.as_u64()?).ok()?,
                    author: entry
                        .get("author")
                        .and_then(|a| a.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    date: entry
                        .get("date")
                        .and_then(|d| d.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    resolved: entry
                        .get("resolved")
                        .and_then(|r| r.as_bool())
                        .unwrap_or(false),
                    parent: entry
                        .get("parent")
                        .and_then(|p| p.as_u64())
                        .and_then(|p| u32::try_from(p).ok()),
                    text: entry
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    thread_resolved: false,
                    anchored: entry.get("anchor").is_some_and(|a| !a.is_null()),
                })
            })
            .collect();
        // Effective status per row (see CommentEntry):
        // a legacy mixed thread's unresolved nested
        // reply under a resolved root is resolved for
        // every label, guard, and toggle.
        let by_id: HashMap<u32, &CommentEntry> =
            entries.iter().map(|entry| (entry.id, entry)).collect();
        let effective: Vec<bool> = entries
            .iter()
            .map(|entry| Self::comment_branch_resolved(&by_id, entry.id))
            .collect();
        for (entry, thread_resolved) in entries.iter_mut().zip(effective) {
            entry.thread_resolved = thread_resolved;
        }
        entries
    }

    /// The comment text this bridge will hand the
    /// engine: trimmed, non-empty, at most 10,000
    /// characters (the alt-text cap). An empty comment
    /// is refused before any command runs — the panel
    /// field is the comment, and an accidental Enter on
    /// an empty field must not anchor a blank thread
    /// the user then has to hunt down and delete.
    fn comment_text(text: &str) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("comment text is empty — type the comment first".into());
        }
        if text.chars().count() > 10_000 {
            return Err("comment text is longer than 10,000 characters".into());
        }
        Ok(text.to_string())
    }

    /// Add a comment on the selection (engine
    /// `review.newComment`, batch 21), returning its
    /// id. At a collapsed caret the engine anchors the
    /// word at the caret, as Word does. The selection
    /// itself does not move. Refused inside a comment
    /// story (there is no caret path there in this
    /// frontend, and anchoring a comment inside a
    /// comment is not a thing Word offers); the
    /// protected guard is the engine's — a document
    /// protected for comments still accepts them, a
    /// read-only one refuses.
    pub fn add_comment(&mut self, text: &str) -> Result<u32, String> {
        use wordcraft_engine::doc::PartKind;
        if let StoryRef::Part(id) = self.session.sel.focus.story
            && self
                .session
                .doc
                .parts
                .get(&id)
                .is_some_and(|part| part.kind == PartKind::Comment)
        {
            return Err("the caret is inside a comment — reply to it instead".into());
        }
        let text = Self::comment_text(text)?;
        let value = self.run("review.newComment", serde_json::json!({ "text": text }))?;
        value
            .get("id")
            .and_then(|id| id.as_u64())
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(|| "the engine added the comment without an id".to_string())
    }

    /// Whether comment `id` or any ancestor above it
    /// is resolved, walking the parent chain (a cycle
    /// or a missing parent in a hostile file ends the
    /// walk). This is the effective thread status
    /// `comments()` stamps on every row: policy judges
    /// the branch, not just the target row — in a
    /// mixed-state file whose root is resolved,
    /// replying to its one unresolved reply would still
    /// add to a resolved thread.
    fn comment_branch_resolved(by_id: &HashMap<u32, &CommentEntry>, id: u32) -> bool {
        let mut seen = HashSet::new();
        let mut at = Some(id);
        while let Some(current) = at {
            if !seen.insert(current) {
                break;
            }
            let Some(entry) = by_id.get(&current) else {
                break;
            };
            if entry.resolved {
                return true;
            }
            at = entry.parent;
        }
        false
    }

    /// Reply to a comment (engine `review.reply`,
    /// batch 21), returning the reply's id. The reply
    /// joins the target's thread; replying to a reply
    /// nests under it, as the engine records it. A
    /// resolved thread refuses replies until it is
    /// reopened (Dot PR #38 P2): the engine would add
    /// the reply unresolved under a resolved root —
    /// a mixed thread whose heading counts it
    /// resolved, whose rows disagree, and which
    /// save/reopen preserves exactly — so the bridge
    /// refuses before any command runs and changes
    /// nothing, the same policy as editing a resolved
    /// comment. Reopen first, then reply; the panel
    /// keeps the typed field across the reopen.
    pub fn reply_comment(&mut self, id: u32, text: &str) -> Result<u32, String> {
        let text = Self::comment_text(text)?;
        let entries = self.comments();
        let Some(target) = entries.iter().find(|entry| entry.id == id) else {
            return Err(format!("no comment {id} — it may have been deleted"));
        };
        if target.thread_resolved {
            return Err("comment thread is resolved — reopen it before replying".into());
        }
        let value = self.run(
            "review.reply",
            serde_json::json!({ "id": id, "text": text }),
        )?;
        value
            .get("id")
            .and_then(|id| id.as_u64())
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(|| "the engine added the reply without an id".to_string())
    }

    /// Replace a comment's or reply's text (engine
    /// `review.editComment`, batch 21). Re-applying the
    /// text it already holds is a no-op with no
    /// checkpoint, judged on the entry the engine
    /// reports — the same honesty as the picture alt
    /// text. An unknown id refuses before any command,
    /// and a resolved thread refuses edits until it is
    /// reopened, the same policy as replies (see
    /// [`Self::reply_comment`]).
    pub fn edit_comment(&mut self, id: u32, text: &str) -> Result<(), String> {
        let text = Self::comment_text(text)?;
        let entries = self.comments();
        let current = entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| format!("no comment {id} — it may have been deleted"))?;
        if current.text.trim() == text {
            return Ok(());
        }
        if current.thread_resolved {
            return Err("comment thread is resolved — reopen it before editing".into());
        }
        self.run(
            "review.editComment",
            serde_json::json!({ "id": id, "text": text }),
        )?;
        Ok(())
    }

    /// Delete a comment and every reply below it
    /// (engine `review.deleteComment`, batch 21): the
    /// anchor marks go with it, the anchored text
    /// stays. Deleting a reply deletes only its own
    /// sub-thread. An unknown id refuses before any
    /// command — the engine would delete nothing and
    /// still checkpoint, so the bridge checks first.
    pub fn delete_comment(&mut self, id: u32) -> Result<(), String> {
        if !self.comments().iter().any(|entry| entry.id == id) {
            return Err(format!("no comment {id} — it may have been deleted"));
        }
        self.run("review.deleteComment", serde_json::json!({ "id": id }))?;
        Ok(())
    }

    /// Resolve or reopen a comment's whole thread
    /// (engine `review.resolveComment`, batch 21),
    /// returning the thread's new resolved state. The
    /// toggle is judged on the effective thread status
    /// (Dot PR #38 r2), not the target row's own flag:
    /// a legacy mixed thread's unresolved nested reply
    /// under a resolved root reads resolved, its button
    /// says Reopen, and one click reopens the whole
    /// thread so reply/edit work again — judging the
    /// row alone would first re-resolve the thread and
    /// need a second click. An unknown id refuses
    /// before any command.
    pub fn toggle_comment_resolved(&mut self, id: u32) -> Result<bool, String> {
        let current = self
            .comments()
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| format!("no comment {id} — it may have been deleted"))?;
        let resolved = !current.thread_resolved;
        self.run(
            "review.resolveComment",
            serde_json::json!({ "id": id, "value": resolved }),
        )?;
        Ok(resolved)
    }

    /// Move the caret to the next/previous comment
    /// anchor in reading order, wrapping (engine
    /// `review.nextComment` / `review.previousComment`,
    /// batch 21). Returns whether the caret actually
    /// moved — with no anchored comments it stays and
    /// this is false. Pure navigation: no dirty flag,
    /// no content-revision bump, no undo step.
    pub fn navigate_comment(&mut self, forward: bool) -> Result<bool, String> {
        let before = self.session.sel.clone();
        let command = if forward {
            "review.nextComment"
        } else {
            "review.previousComment"
        };
        self.run(command, serde_json::json!({}))?;
        let moved = self.session.sel != before;
        if moved {
            self.drag = None;
            self.session.close_typing();
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
        }
        Ok(moved)
    }

    // --- Track changes (batch 22): the engine's
    // `review.trackChanges` / `review.changes` /
    // `review.nextChange` / `review.previousChange` /
    // `review.accept` / `review.reject` /
    // `review.acceptAll` / `review.rejectAll`. Recording
    // insertions, deletions, moves, and formatting while
    // tracking is on, the markup layout, the protected
    // guard (a document protected for tracked changes
    // refuses Accept/Reject and turning tracking off —
    // its changes stay tracked), undo grouping, and
    // `.docx` round-trip are the engine's.

    /// Whether Track Changes is on for this document
    /// (the document setting, saved with it). Read-only.
    pub fn track_changes_enabled(&self) -> bool {
        self.session.doc.settings.track_changes
    }

    /// Turn Track Changes on or off (engine
    /// `review.trackChanges`, batch 22), returning the
    /// new state. Re-applying the current state is a
    /// no-op with no checkpoint — the engine command
    /// would still count as a mutation here. A real
    /// toggle is a document edit: dirty, undoable, and
    /// refused by the protected guard like any other.
    pub fn set_track_changes(&mut self, enabled: bool) -> Result<bool, String> {
        if self.track_changes_enabled() == enabled {
            return Ok(enabled);
        }
        self.run(
            "review.trackChanges",
            serde_json::json!({ "value": enabled }),
        )?;
        Ok(self.track_changes_enabled())
    }

    /// Every tracked change in the body (see
    /// [`TrackedChange`]), from the engine's pure
    /// `review.changes`. Read-only: no dirty flag, no
    /// revision bump.
    pub fn tracked_changes(&mut self) -> Vec<TrackedChange> {
        let value = self
            .run("review.changes", serde_json::json!({}))
            .unwrap_or_default();
        let Some(list) = value.as_array() else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|entry| {
                let kind = match entry.get("kind")?.as_str()? {
                    "insert" => TrackedChangeKind::Insert,
                    "delete" => TrackedChangeKind::Delete,
                    "format" => TrackedChangeKind::Format,
                    "moveFrom" => TrackedChangeKind::MoveFrom,
                    "moveTo" => TrackedChangeKind::MoveTo,
                    "cellMerge" => TrackedChangeKind::CellMerge,
                    "cellSplit" => TrackedChangeKind::CellSplit,
                    other => TrackedChangeKind::Other(other.to_string()),
                };
                Some(TrackedChange {
                    kind,
                    author: entry
                        .get("author")
                        .and_then(|a| a.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    date: entry
                        .get("date")
                        .and_then(|d| d.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    text: entry
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    description: entry
                        .get("description")
                        .and_then(|d| d.as_str())
                        .map(str::to_string),
                    start: entry
                        .get("start")
                        .and_then(|p| serde_json::from_value(p.clone()).ok())
                        .unwrap_or_default(),
                    end: entry
                        .get("end")
                        .and_then(|p| serde_json::from_value(p.clone()).ok())
                        .unwrap_or_default(),
                })
            })
            .collect()
    }

    /// Which entry of [`Self::tracked_changes`] the
    /// navigated-change target names (batch 22, Dot
    /// PR #39 P2), when one is armed and still describes
    /// the exact content revision and selection it was
    /// armed at. `None` for an ordinary caret — even one
    /// sitting at the document start where every style
    /// revision anchors — and for a ranged change, whose
    /// selection already says which change it is. The
    /// shell marks this row in the changes panel and
    /// pins it, so two style revisions at the same
    /// anchor are never confused.
    pub fn tracked_change_target(&self) -> Option<usize> {
        self.change_target
            .as_ref()
            .filter(|t| {
                t.content_revision == self.content_revision && t.selection == self.session.sel
            })
            .map(|t| t.index)
    }

    /// The armed target's index, validated against the
    /// current change list as well as the revision and
    /// selection fences.
    fn valid_change_target(&self, list: &[TrackedChange]) -> Option<usize> {
        let target = self.change_target.as_ref()?;
        (target.content_revision == self.content_revision
            && target.selection == self.session.sel
            && list.get(target.index) == Some(&target.entry))
        .then_some(target.index)
    }

    /// Record `list[index]` as the navigated change when
    /// its range is collapsed at the selection — the
    /// only case the selection cannot identify it — and
    /// forget any target otherwise. Returns the armed
    /// index.
    fn arm_change_target(&mut self, list: &[TrackedChange], index: Option<usize>) -> Option<usize> {
        self.change_target = None;
        let index = index?;
        let entry = list.get(index)?;
        let (a, b) = self.session.sel.ordered();
        if entry.start != entry.end || a != entry.start || b != entry.end {
            return None;
        }
        self.change_target = Some(ChangeTarget {
            index,
            entry: entry.clone(),
            selection: self.session.sel.clone(),
            content_revision: self.content_revision,
        });
        Some(index)
    }

    /// Which change Next/Previous lands on from a
    /// selection with no armed target: the engine's
    /// reading-order pick over its own list — the first
    /// change starting at or after the selection end
    /// (skipping one the selection already covers),
    /// wrapping to the first; mirrored for Previous.
    /// Only the identity is computed here; the engine
    /// command still makes the move and arms its own
    /// target.
    fn change_nav_pick(
        list: &[TrackedChange],
        selection: &Selection,
        forward: bool,
    ) -> Option<usize> {
        if list.is_empty() {
            return None;
        }
        let (a, b) = selection.ordered();
        if forward {
            list.iter()
                .position(|c| c.start >= b && (c.start > a || c.end > b))
                .or(Some(0))
        } else {
            list.iter()
                .rposition(|c| c.end <= a && (c.end < b || c.start < a))
                .or(Some(list.len() - 1))
        }
    }

    /// Select the next/previous tracked change in
    /// reading order, wrapping (engine
    /// `review.nextChange` / `review.previousChange`,
    /// batch 22). Returns whether the targeted change
    /// actually changed: the selection moved, or — for
    /// collapsed-anchor changes like two style revisions
    /// at the document start, where the selection cannot
    /// move — the navigated identity advanced to another
    /// revision. With no changes, or already on the only
    /// one, it stays and this is false. Pure navigation:
    /// no dirty flag, no content-revision bump, no undo
    /// step. The engine remembers a navigated style or
    /// table change so the Accept/Reject that follows
    /// resolves that one alone; any other selection move
    /// forgets it, which is why this goes through the
    /// engine command rather than setting a selection.
    pub fn navigate_change(&mut self, forward: bool) -> Result<bool, String> {
        let list = self.tracked_changes();
        if list.is_empty() {
            self.change_target = None;
            return Ok(false);
        }
        let before = self.session.sel.clone();
        let prior = self.valid_change_target(&list);
        // From an armed collapsed-anchor target, the
        // neighbouring entry in the list (wrapping) —
        // they share their anchor, so a position pick
        // would land on the same one forever.
        let expected = match prior {
            Some(index) if forward => Some((index + 1) % list.len()),
            Some(index) => Some((index + list.len() - 1) % list.len()),
            None => Self::change_nav_pick(&list, &before, forward),
        };
        let command = if forward {
            "review.nextChange"
        } else {
            "review.previousChange"
        };
        self.run(command, serde_json::json!({}))?;
        // Self-check: the engine's landing selection must
        // be the expected entry's range. Collapsed
        // same-anchor entries share that range, so their
        // identity comes from the sequence above; a
        // landing anywhere else means the mirror and the
        // engine disagree, and no target is claimed.
        let landed = expected.filter(|&index| {
            let entry = &list[index];
            self.session.sel.ordered() == (entry.start.clone(), entry.end.clone())
        });
        let target = self.arm_change_target(&list, landed);
        let moved = self.session.sel != before || target != prior;
        if moved {
            self.drag = None;
            self.session.close_typing();
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
        }
        Ok(moved)
    }

    /// Accept (`accept = true`) or reject the tracked
    /// change at the selection (engine `review.accept` /
    /// `review.reject`, batch 22); with `next`, the next
    /// change is selected afterwards, as Word's Accept
    /// and Move to Next. A ranged selection resolves
    /// every change inside it; a collapsed caret
    /// resolves the change around it. With no change at
    /// the selection the engine only moves to the next
    /// change — that move is reported as
    /// [`TrackedResolve::MovedToChange`] and kept pure:
    /// the engine command is mutating, so a move-only
    /// run would checkpoint, dirty the document, and eat
    /// the redo stack for a navigation. The bridge
    /// snapshots first, and a run that left the document
    /// content identical is rolled back to the snapshot
    /// (history, dirty flag, and redo exactly as they
    /// were), keeping only the selection the move made
    /// and the navigated-change target it armed — the
    /// snapshot does not cover that target, so it
    /// survives the rollback for the Accept that
    /// follows. That includes a move onto a style
    /// revision at the document start from a caret
    /// already there, where the selection does not move
    /// at all but the targeted revision is new (Dot
    /// PR #39 P2): re-running navigation there would
    /// advance to the *next* revision instead. `next`
    /// only controls the move after a resolution: a
    /// caret with no change around it moves to the next
    /// change either way (the engine's Word behavior),
    /// while a ranged selection with no change inside
    /// it and `next = false` is not navigation at all —
    /// the engine merely collapses it to its start.
    /// That collapse, like resolving nothing at all, is
    /// [`TrackedResolve::NoChange`] and changes
    /// nothing: the exact selection (backward included),
    /// targeted change, dirty flag, and undo/redo
    /// stacks are restored, so a panel pinned to the
    /// selection stays current (Dot PR #39 r2 P2). The
    /// protected guard is the engine's.
    pub fn resolve_change(&mut self, accept: bool, next: bool) -> Result<TrackedResolve, String> {
        let command = if accept {
            "review.accept"
        } else {
            "review.reject"
        };
        self.resolve_tracked(command, serde_json::json!({ "next": next }), Some(next))
    }

    /// Accept or reject every tracked change in the
    /// document (engine `review.acceptAll` /
    /// `review.rejectAll`, batch 22) — every story, not
    /// only the body changes [`Self::tracked_changes`]
    /// lists. Tracking itself stays as it is (Word's
    /// Accept All and Stop Tracking is a separate
    /// choice this does not make silently). With nothing
    /// to resolve anywhere this is
    /// [`TrackedResolve::NoChange`] and changes nothing,
    /// redo included (see [`Self::resolve_change`]).
    pub fn resolve_all_changes(&mut self, accept: bool) -> Result<TrackedResolve, String> {
        let command = if accept {
            "review.acceptAll"
        } else {
            "review.rejectAll"
        };
        self.resolve_tracked(command, serde_json::json!({}), None)
    }

    /// Run one mutating resolve command, keeping a
    /// move-only or empty run pure (see
    /// [`Self::resolve_change`]). `next` is the
    /// move-to-next choice for a single resolve, `None`
    /// for Accept/Reject All. A run that changed the
    /// document content gets the normal mutation
    /// bookkeeping and records which change the engine
    /// selected next; one that did not is rolled back —
    /// keeping only a genuine navigation onto a change
    /// and the target it armed, and restoring the exact
    /// prior state when it did not even navigate.
    fn resolve_tracked(
        &mut self,
        command: &str,
        params: serde_json::Value,
        next: Option<bool>,
    ) -> Result<TrackedResolve, String> {
        let list = self.tracked_changes();
        let prior_target = self.valid_change_target(&list);
        let snapshot = self.session.edit_snapshot();
        let before_doc = self.session.doc.clone();
        let before_sel = self.session.sel.clone();
        // Direct session run, not `run`: whether this is
        // a mutation at all is exactly what is being
        // judged, and `run` would bump the content
        // revision before the judgement.
        if let Err(e) = self.session.run(command, &params) {
            if self.session.sel != before_sel {
                self.change_target = None;
            }
            return Err(e.to_string());
        }
        if !before_doc.same_content(&self.session.doc) {
            self.finish_mutation();
            // Which change Accept-and-next selected: the
            // first at or after the caret the resolution
            // left, wrapping — the engine's own pick over
            // the new list. Only a collapsed-anchor entry
            // needs the identity recorded; a ranged
            // selection already says which change it is.
            // Without `next`, and for All, no target is
            // armed.
            self.change_target = None;
            if next == Some(true) {
                let after = self.tracked_changes();
                let caret = self.session.sel.ordered().0;
                let index = after
                    .iter()
                    .position(|c| c.start >= caret)
                    .or(if after.is_empty() { None } else { Some(0) });
                self.arm_change_target(&after, index);
            }
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
            return Ok(TrackedResolve::Resolved);
        }
        // Nothing resolved. That is navigation only if
        // the command actually landed on a change: a
        // caret with no change around it moves to the
        // next one whatever `next` says (it only governs
        // the move after a resolution), and a ranged
        // selection with no change inside it collapses
        // to its start and then selects the first change
        // at or after it — but only with `next`. Without
        // `next` that ranged run is a bare collapse, and
        // with no changes at all (or All resolving
        // nothing) the same collapse is all that
        // happened. Reporting either as a move would
        // claim navigation that never occurred while
        // silently eating the selection — backward
        // selections included — and stranding any panel
        // pinned to it (Dot PR #39 r2 P2).
        let after_sel = self.session.sel.clone();
        let expected = if list.is_empty() || next.is_none() {
            None
        } else if before_sel.is_collapsed() {
            Self::change_nav_pick(&list, &before_sel, true)
        } else if next == Some(true) {
            let start = before_sel.ordered().0;
            list.iter().position(|c| c.start >= start).or(Some(0))
        } else {
            None
        };
        // The landing must be the expected entry's
        // range, and something must actually have
        // navigated: the selection moved onto it, or a
        // change collapsed at the caret (a style
        // revision at the document start, Dot PR #39 P2)
        // was newly armed in place — reporting NoChange
        // there would claim the click did nothing while
        // the next click resolves a revision the user
        // was never told was targeted. An unchanged
        // selection already covering a ranged entry, or
        // already targeting the collapsed one, navigated
        // nowhere.
        let landed = expected.filter(|&index| {
            let entry = &list[index];
            after_sel.ordered() == (entry.start.clone(), entry.end.clone())
                && (after_sel != before_sel
                    || (entry.start == entry.end && prior_target != Some(index)))
        });
        // Roll history, dirty flag, redo, and selection
        // back to the snapshot either way. The engine's
        // navigated target is not part of the snapshot,
        // so the one a genuine move armed stays armed
        // for the Accept that follows; a bare collapse
        // armed none (the engine only arms on selecting
        // a change), so restoring the prior selection
        // and bridge target makes NoChange exact.
        self.session.restore(snapshot);
        let Some(landed) = landed else {
            return Ok(TrackedResolve::NoChange);
        };
        self.session.sel = after_sel;
        self.arm_change_target(&list, Some(landed));
        self.drag = None;
        self.session.close_typing();
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(TrackedResolve::MovedToChange)
    }

    // --- Hyperlinks, bookmarks, table of contents
    // (batch 23): the engine's `insert.link` /
    // `insert.removeLink` / `link.targets` /
    // `insert.bookmark` / `insert.deleteBookmark` /
    // `edit.goto` / `references.toc` /
    // `references.updateToc` / `references.removeToc`.
    // Link formatting and the Hyperlink style, display
    // text retyping, bookmark marks, heading `_Toc`
    // bookmarks, TOC entries with page numbers and
    // PAGEREF fields, undo grouping, the protected
    // guard, and `.docx` round-trip are the engine's.

    /// Headings and visible bookmarks a link can point
    /// at (see [`LinkTargets`]), from the engine's pure
    /// `link.targets`. Read-only: no dirty flag, no
    /// revision bump.
    pub fn link_targets(&mut self) -> LinkTargets {
        let value = self
            .run("link.targets", serde_json::json!({}))
            .unwrap_or_default();
        let headings = value
            .get("headings")
            .and_then(|h| h.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|entry| {
                        Some(HeadingTarget {
                            block: usize::try_from(entry.get("block")?.as_u64()?).ok()?,
                            level: u8::try_from(entry.get("level")?.as_u64()?)
                                .ok()
                                .filter(|level| (1..=9).contains(level))?,
                            text: entry
                                .get("text")
                                .and_then(|t| t.as_str())
                                .unwrap_or_default()
                                .to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let bookmarks = value
            .get("bookmarks")
            .and_then(|b| b.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|name| name.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        LinkTargets {
            headings,
            bookmarks,
        }
    }

    /// The visible bookmarks in the body, in document
    /// order (see [`LinkTargets`]). Read-only.
    pub fn bookmarks(&mut self) -> Vec<String> {
        self.link_targets().bookmarks
    }

    /// The hyperlink on the selection (see
    /// [`LinkState`]). Read-only.
    pub fn link_state(&self) -> LinkState {
        let (a, b) = self.session.sel.ordered();
        if a.story != b.story {
            return LinkState::Mixed;
        }
        let doc = &self.session.doc;
        // A collapsed caret reports the character at it,
        // else the one just before it — Ctrl+K with the
        // caret inside (or right after) a link shows
        // that link, as Word's dialog does.
        if a == b {
            let Some(para) = doc.para(a.story, &a.path) else {
                return LinkState::None;
            };
            let obj = wordcraft_engine::doc::para::OBJ;
            let at = |off: usize| {
                para.text
                    .get(off..)
                    .and_then(|rest| rest.chars().next())
                    .filter(|c| *c != obj)
                    .and_then(|_| para.props_of_char(off).link.clone())
            };
            let before = para.text.get(..a.off.min(para.len())).and_then(|head| {
                head.char_indices()
                    .next_back()
                    .map(|(off, _)| off)
                    .and_then(at)
            });
            return match at(a.off).or(before) {
                Some(url) => LinkState::One(url),
                None => LinkState::None,
            };
        }
        let mut found: Option<Option<String>> = None;
        for path in doc.para_paths_in(&a, &b) {
            let Some(para) = doc.para(a.story, &path) else {
                continue;
            };
            let from = if path == a.path { a.off } else { 0 };
            let to = if path == b.path { b.off } else { para.len() };
            let mut start = 0usize;
            for run in &para.runs {
                let end = start + run.len;
                if end > from && start < to {
                    // A run of only inline objects (a
                    // bookmark mark, a picture) carries no
                    // link text and does not make the
                    // selection mixed.
                    let slice = para
                        .text
                        .get(start.max(from)..end.min(to))
                        .unwrap_or_default();
                    if slice.chars().any(|c| c != wordcraft_engine::doc::para::OBJ) {
                        match &found {
                            None => found = Some(run.props.link.clone()),
                            Some(previous) if *previous != run.props.link => {
                                return LinkState::Mixed;
                            }
                            _ => {}
                        }
                    }
                }
                start = end;
            }
        }
        match found {
            Some(Some(url)) => LinkState::One(url),
            _ => LinkState::None,
        }
    }

    /// Insert a hyperlink at the caret, or link the
    /// selection (engine `insert.link`, batch 23).
    /// `text` is the display text: at a caret it is
    /// inserted linked (the address, bookmark name,
    /// heading text, or "Top of the Document" when
    /// `None`/empty); over a one-line selection a
    /// different `text` retypes it, as Word does; over
    /// a selection that cannot be retyped (several
    /// paragraphs, breaks, pictures, a field result)
    /// the selection keeps its own text and the
    /// engine's warning is returned instead of silently
    /// claiming the display text was applied.
    /// Re-applying the address the selection already
    /// uniformly carries, with its own text, is a no-op
    /// with no checkpoint. Display text is literal:
    /// leading/trailing spaces are preserved, never
    /// trimmed (Dot PR #40 P2) — an unedited prefill of
    /// a selection that includes its spaces compares
    /// equal to that selection and stays the no-op
    /// above, while spaces the user added around the
    /// selection's text are an edit that retypes it.
    /// Only an empty text means "keep the selection /
    /// use the address"; a spaces-only text is literal
    /// display text. A bad address or display text is
    /// refused before any command runs.
    pub fn insert_link(
        &mut self,
        destination: &LinkDestination,
        text: Option<&str>,
    ) -> Result<Option<String>, String> {
        let text = text.filter(|t| !t.is_empty());
        if let Some(text) = text
            && (text.len() > 4096 || text.chars().any(|c| c.is_control()))
        {
            return Err("link text must be one line of at most 4096 bytes".into());
        }
        let mut params = match destination {
            LinkDestination::Url(url) => {
                let url = url.trim();
                if url.is_empty()
                    || url.len() > 4096
                    || url.chars().any(|c| c.is_control() || c == ' ')
                {
                    return Err("link address must be non-empty, without spaces, \
                         and at most 4096 bytes"
                        .into());
                }
                serde_json::json!({ "url": url })
            }
            LinkDestination::Top => serde_json::json!({ "top": true }),
            LinkDestination::Bookmark(name) => {
                let name = name.trim();
                if name.is_empty() {
                    return Err("bookmark name must not be empty".into());
                }
                serde_json::json!({ "bookmark": name })
            }
            LinkDestination::Heading(block) => {
                serde_json::json!({ "heading": block })
            }
        };
        // No-op honesty: the selection already carries
        // exactly this address and keeps its own text.
        // A heading destination always runs — the engine
        // may still have to create its `_Toc` bookmark.
        if !self.session.sel.is_collapsed()
            && let Some(address) = destination.address()
            && self.link_state() == LinkState::One(address)
            && text.is_none_or(|t| t == self.selected_text())
        {
            return Ok(None);
        }
        if let Some(text) = text {
            params["text"] = serde_json::json!(text);
        }
        let out = self.run("insert.link", params)?;
        Ok(out
            .get("warning")
            .and_then(|w| w.as_str())
            .map(str::to_string))
    }

    /// Remove the hyperlink from the selection (engine
    /// `insert.removeLink`, batch 23), keeping its text
    /// and other formatting. With no link on the
    /// selection this is `Ok(false)` and changes
    /// nothing — no checkpoint, redo kept. At a
    /// collapsed caret the engine's word targeting
    /// applies, as with the other format commands.
    pub fn remove_link(&mut self) -> Result<bool, String> {
        if self.link_state() == LinkState::None {
            return Ok(false);
        }
        self.run("insert.removeLink", serde_json::json!({}))?;
        Ok(true)
    }

    /// The text range bookmark `name` covers in the
    /// body, mirroring the engine's `bookmark_span`:
    /// from just after its start mark to its end mark
    /// (the start again when it has no end).
    fn bookmark_range(&self, name: &str) -> Option<(Pos, Pos)> {
        use wordcraft_engine::doc::InlineObject;
        let doc = &self.session.doc;
        let (_, start) = doc.bookmarks().into_iter().find(|(n, _)| n == name)?;
        let mark = wordcraft_engine::doc::para::OBJ.len_utf8();
        let from = Pos {
            off: start.off.saturating_add(mark),
            ..start.clone()
        };
        let end = doc
            .para_paths(start.story)
            .into_iter()
            .skip_while(|path| *path != start.path)
            .find_map(|path| {
                let para = doc.para(start.story, &path)?;
                let off = para.object_offsets().into_iter().find(|off| {
                    (path != start.path || *off > start.off)
                        && matches!(
                            para.object_at(*off),
                            Some(InlineObject::BookmarkEnd { name: n }) if n == name
                        )
                })?;
                Some(Pos {
                    story: start.story,
                    path,
                    off,
                })
            })
            .unwrap_or_else(|| from.clone());
        Some((from, end))
    }

    /// Bookmark the selection under `name` (engine
    /// `insert.bookmark`, batch 23), replacing an
    /// existing bookmark of the same name, as Word
    /// does. Re-adding the name over the exact range it
    /// already covers is `Ok(false)` and changes
    /// nothing. Names starting with `_` are the
    /// engine's hidden bookmarks (`_Toc`, `_Ref`) and
    /// are refused here; a caret outside the body is
    /// refused too, because the engine's bookmark list
    /// and Go To are body-anchored — a header bookmark
    /// would be created where nothing could list or
    /// jump to it. An invalid name is the engine's
    /// refusal, unchanged.
    pub fn add_bookmark(&mut self, name: &str) -> Result<bool, String> {
        let name = name.trim();
        if name.starts_with('_') {
            return Err("bookmark names starting with _ are reserved for hidden \
                 bookmarks (table of contents, cross-references)"
                .into());
        }
        if self.session.sel.focus.story != StoryRef::Body
            || self.session.sel.anchor.story != StoryRef::Body
        {
            return Err("add a bookmark from the body text — bookmarks in headers, \
                 footers, and notes cannot be listed or jumped to"
                .into());
        }
        if self.bookmark_range(name) == Some(self.session.sel.ordered()) {
            return Ok(false);
        }
        let backward = self.session.sel.anchor > self.session.sel.focus;
        self.run("insert.bookmark", serde_json::json!({ "name": name }))?;
        // The marks land inside the selection's offsets,
        // so the raw selection would cover only part of
        // the text it covered before. Put it back on the
        // bookmarked range (direction kept), as Word
        // leaves it — which also makes re-adding the
        // same name over it the no-op above.
        if let Some((from, to)) = self.bookmark_range(name) {
            self.session.sel = if backward {
                Selection {
                    anchor: to,
                    focus: from,
                }
            } else {
                Selection {
                    anchor: from,
                    focus: to,
                }
            };
        }
        Ok(true)
    }

    /// Delete bookmark `name`'s marks, keeping its text
    /// (engine `insert.deleteBookmark`, batch 23).
    /// Hidden bookmarks are refused (see
    /// [`Self::add_bookmark`]); a name that does not
    /// exist is the engine's refusal.
    pub fn delete_bookmark(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.starts_with('_') {
            return Err("hidden bookmarks (table of contents, cross-references) \
                 cannot be deleted here"
                .into());
        }
        self.run("insert.deleteBookmark", serde_json::json!({ "name": name }))?;
        Ok(())
    }

    /// Jump to bookmark `name`, selecting its text as
    /// Word's Go To does (engine `edit.goto`, pure).
    /// Returns whether the selection actually moved.
    /// No dirty flag, no revision bump, redo kept.
    pub fn goto_bookmark(&mut self, name: &str) -> Result<bool, String> {
        let before = self.session.sel.clone();
        self.run("edit.goto", serde_json::json!({ "bookmark": name.trim() }))?;
        let moved = self.session.sel != before;
        if moved {
            self.drag = None;
            self.session.close_typing();
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
        }
        Ok(moved)
    }

    // --- Captions and cross-references (batch 24):
    // the engine's `references.caption` /
    // `insert.crossReference` / `references.updateFields`,
    // with target and label lists read through the
    // engine's own `ref_targets` / `caption_labels`
    // (the list form of `insert.crossReference` is a
    // mutating command spec, so listing through `run`
    // would bump the revision for a read). Caption
    // style, `SEQ` numbering and renumbering, chapter
    // `STYLEREF`, hidden `_Ref` bookmarks, `REF` /
    // `PAGEREF` fields, undo grouping, the protected
    // guard, and `.docx` round-trip are the engine's.

    /// The labels the body's captions use, first seen
    /// first (batch 24), from the engine's own
    /// `caption_labels`. Read-only: no dirty flag, no
    /// revision bump.
    pub fn caption_labels(&self) -> Vec<String> {
        wordcraft_engine::cmd::citations::caption_labels(&self.session)
    }

    /// Insert a caption below (or above) the caret
    /// paragraph, table, or selected object (engine
    /// `references.caption`, batch 24), returning the
    /// inserted caption's text with its number — the
    /// caret lands at its end, as Word leaves it, and
    /// following captions of the label renumber. The
    /// selection's text is kept (only the caret moves).
    /// A caret outside the body is refused: `SEQ`
    /// numbering and cross-reference targets are
    /// body-anchored, so a header/note caption would
    /// stand unnumbered and unlistable. A label or
    /// text the engine would silently rewrite (over
    /// 40 label characters, quotes/backslashes/control
    /// characters it strips, an empty label it replaces
    /// with Figure) is refused here instead, so what
    /// the panel showed is what lands.
    pub fn insert_caption(&mut self, options: &CaptionOptions) -> Result<String, String> {
        if self.session.sel.focus.story != StoryRef::Body
            || self.session.sel.anchor.story != StoryRef::Body
        {
            return Err(
                "insert a caption from the body text — captions in headers, \
                 footers, and notes cannot be numbered or cross-referenced"
                    .into(),
            );
        }
        let label = options.label.trim();
        if label.is_empty()
            || label.chars().count() > 40
            || label
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err("caption label must be 1–40 characters without quotes, \
                 backslashes, or control characters"
                .into());
        }
        if options.text.len() > 4096 || options.text.chars().any(|c| c.is_control()) {
            return Err("caption text must be one line of at most 4096 bytes".into());
        }
        if let Some(chapter) = options.chapter
            && !(1..=9).contains(&chapter)
        {
            return Err("caption chapter level must be 1–9".into());
        }
        if options.chapter.is_some()
            && !matches!(options.separator.as_str(), "-" | "." | ":" | "—" | "–")
        {
            return Err("caption chapter separator must be one of - . : — –".into());
        }
        let mut params = serde_json::json!({
            "label": label,
            "text": options.text,
            "position": if options.above { "above" } else { "below" },
            "excludeLabel": options.exclude_label,
            "format": options.format.value(),
        });
        if let Some(chapter) = options.chapter {
            params["chapter"] = serde_json::json!(chapter);
            params["separator"] = serde_json::json!(options.separator);
        }
        self.run("references.caption", params)?;
        Ok(self.paragraph_text())
    }

    /// Cross-reference targets of one kind, in document
    /// order (batch 24), from the engine's own
    /// `ref_targets`: heading texts, visible bookmark
    /// names (hidden `_Toc`/`_Ref` names are the
    /// engine's own and never listed), or caption
    /// texts using exactly that label. Read-only.
    pub fn cross_ref_targets(&self, kind: &CrossRefKind) -> Vec<String> {
        wordcraft_engine::cmd::citations::ref_targets(&self.session, &kind.value())
            .into_iter()
            .map(|(text, _)| text)
            .filter(|text| kind != &CrossRefKind::Bookmark || !text.starts_with('_'))
            .collect()
    }

    /// Whether `target` in `targets` is one the engine
    /// would resolve to exactly that entry (batch 24).
    /// The engine finds a target by exact text *or
    /// prefix*, first match wins, so a duplicated text
    /// (two identical headings/captions) or an earlier
    /// entry the target is a prefix of (`Alpha beta`
    /// standing before `Alpha`) would silently point
    /// at the wrong place. Those refuse instead of
    /// inserting a reference to a different target
    /// than the row that was picked.
    pub fn cross_ref_target_unambiguous(targets: &[String], target: &str) -> bool {
        let mut exact = 0;
        for entry in targets {
            if entry == target {
                exact += 1;
            } else if exact == 0 && entry.starts_with(target) {
                return false;
            }
        }
        exact == 1
    }

    /// Insert a cross-reference field at the caret,
    /// replacing the selection (engine
    /// `insert.crossReference`, batch 24), returning
    /// the text it shows. `target` must be one exact
    /// entry of [`Self::cross_ref_targets`] for the
    /// kind — a missing, duplicated, or
    /// prefix-shadowed target refuses and changes
    /// nothing (see `cross_ref_target_unambiguous`),
    /// as does a caret/selection inside the target
    /// itself (the field would stand inside the
    /// bookmark it points at), label-and-number for
    /// a heading/bookmark (the engine would show the
    /// text before its first colon, which is not a
    /// number there), label-and-number for a caption
    /// whose label and number the engine's first-colon
    /// cut would truncate or overrun (a chapter
    /// separator of `:`, say — see
    /// `label_number_mismatch`), and a selection whose
    /// deletion would change which entry the engine's
    /// second target lookup finds (see
    /// `selection_deletion_shifts_target`). Every
    /// refusal mutates nothing.
    pub fn insert_cross_reference(
        &mut self,
        kind: &CrossRefKind,
        target: &str,
        show: CrossRefShow,
    ) -> Result<String, String> {
        if show == CrossRefShow::Number && !matches!(kind, CrossRefKind::Caption(_)) {
            return Err("only label and number is for captions — headings and \
                 bookmarks show their text or page number"
                .into());
        }
        if kind == &CrossRefKind::Bookmark && target.starts_with('_') {
            return Err("hidden bookmarks (table of contents, cross-references) \
                 cannot be cross-referenced here"
                .into());
        }
        let entries = wordcraft_engine::cmd::citations::ref_targets(&self.session, &kind.value());
        let targets: Vec<String> = entries
            .iter()
            .map(|(text, _)| text.clone())
            .filter(|text| kind != &CrossRefKind::Bookmark || !text.starts_with('_'))
            .collect();
        if !targets.iter().any(|entry| entry == target) {
            return Err(format!(
                "no {} `{target}` in this document",
                kind.label().to_lowercase()
            ));
        }
        if !Self::cross_ref_target_unambiguous(&targets, target) {
            return Err(format!(
                "`{target}` matches more than one {} — rename or edit one so the \
                 cross-reference points at exactly the one picked",
                kind.label().to_lowercase()
            ));
        }
        // The caret/selection must not stand inside the
        // target: the field would land inside the
        // `_Ref` bookmark (or the named bookmark) it
        // points at, and replacing a selection there
        // would rewrite the target the result was read
        // from.
        let (from, to) = self.session.sel.ordered();
        let inside = if kind == &CrossRefKind::Bookmark {
            self.bookmark_range(target).is_some_and(|(start, end)| {
                from.story == StoryRef::Body
                    && to.story == StoryRef::Body
                    && from <= end
                    && start <= to
            })
        } else {
            entries
                .iter()
                .find(|(text, _)| text == target)
                .is_some_and(|(_, pos)| {
                    from.story == StoryRef::Body
                        && to.story == StoryRef::Body
                        && from.path <= pos.path
                        && pos.path <= to.path
                })
        };
        if inside {
            return Err(format!(
                "the caret is inside `{target}` — move it outside the target \
                 before inserting a cross-reference to it"
            ));
        }
        let target_pos = entries
            .iter()
            .find(|(text, _)| text == target)
            .map(|(_, pos)| pos.clone());
        if show == CrossRefShow::Number
            && let Some(pos) = &target_pos
            && self.label_number_mismatch(pos, target)
        {
            return Err(format!(
                "only label and number would not show `{target}` whole — its \
                 label and number contain a colon or no colon follows them; \
                 show the entire caption or its page number instead"
            ));
        }
        if kind != &CrossRefKind::Bookmark
            && from != to
            && let Some(pos) = &target_pos
            && self.selection_deletion_shifts_target(kind, target, pos, &from, &to)
        {
            return Err(format!(
                "replacing the selection would change which {} `{target}` \
                 points at — collapse the selection or delete it first, then \
                 insert the cross-reference",
                kind.label().to_lowercase()
            ));
        }
        let out = self.run(
            "insert.crossReference",
            serde_json::json!({
                "to": kind.value(),
                "target": target,
                "show": show.value(),
            }),
        )?;
        Ok(out
            .get("inserted")
            .and_then(|text| text.as_str())
            .unwrap_or_default()
            .to_string())
    }

    /// Whether the engine's label-and-number for the
    /// caption at `pos` would differ from the label
    /// and number the caption actually carries (Dot
    /// PR #41 P2). The engine cuts at the caption's
    /// first colon, for both the field result and the
    /// `_Ref` bookmark's end, so a chapter separator
    /// of `:` ("Figure 2:3: Overview") truncates to
    /// "Figure 2", a colon in the label truncates
    /// likewise, and a caption with no colon after
    /// its number overruns into the caption text. The
    /// true boundary is the end of the caption's
    /// `SEQ` field (inline, or an imported range
    /// field's end): where the first-colon cut and
    /// that boundary disagree, label-and-number
    /// refuses instead of showing a truncated number
    /// that an update would keep. A caption with no
    /// `SEQ` field has no boundary to disagree with —
    /// its first colon is its separator, as typed.
    fn label_number_mismatch(&self, pos: &Pos, target: &str) -> bool {
        use wordcraft_engine::doc::InlineObject;
        let Some(para) = self.session.doc.para(StoryRef::Body, &pos.path) else {
            return true;
        };
        let is_seq = |instr: &str| {
            instr
                .split_whitespace()
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("SEQ"))
        };
        let engine_cut = target.split(':').next().unwrap_or(target).trim();
        let mut plain = String::new();
        let mut objects = para.objects.iter();
        // Depth inside an imported `SEQ` range field,
        // so a field nested in its result cannot end
        // the boundary early.
        let mut seq_range_depth = 0usize;
        for c in para.text.chars() {
            if c != wordcraft_engine::doc::para::OBJ {
                plain.push(c);
                continue;
            }
            let Some(object) = objects.next() else {
                break;
            };
            plain.push_str(object.plain_text());
            match object {
                InlineObject::Field { instr, .. } if seq_range_depth == 0 && is_seq(instr) => {
                    return plain.trim() != engine_cut;
                }
                InlineObject::FieldStart { instr, .. } if seq_range_depth > 0 || is_seq(instr) => {
                    seq_range_depth += 1;
                }
                InlineObject::FieldEnd if seq_range_depth > 0 => {
                    seq_range_depth -= 1;
                    if seq_range_depth == 0 {
                        return plain.trim() != engine_cut;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Whether deleting the selection `from..to` —
    /// which the engine does before it looks a
    /// heading/caption target up a second time, by
    /// exact text or prefix, first match wins — would
    /// make that second lookup land on a different
    /// paragraph than the `target` picked (Dot PR
    /// #41 P2). Deleting "Extra" from an earlier
    /// "ExtraAlpha beta" heading, say, leaves "Alpha
    /// beta" prefix-matching a picked "Alpha", and
    /// the `_Ref` bookmark would go on the earlier
    /// heading while the field showed "Alpha" until
    /// the next update exposed it. The deletion is
    /// simulated on a clone of the document with a
    /// probe bookmark marking the picked paragraph,
    /// so identity is bound through the deletion
    /// itself, duplicates created by it included; a
    /// simulation that cannot prove the same
    /// paragraph is found refuses. The simulation is
    /// the engine's own `delete_selection` on the
    /// clone, under the real session's author, so
    /// Track Changes is simulated exactly as the
    /// engine deletes (Dot PR #41 round 2 P2): text
    /// this author inserted is physically removed —
    /// a same-author inserted "Extra" shifts the
    /// lookup exactly as an untracked deletion
    /// would — other text is marked deleted and
    /// stands, and paragraph marks join or stand
    /// likewise. Bookmarks need no simulation (the
    /// engine points at the name, never re-looks it
    /// up) — the caller skips those. The real
    /// document, its selection, and its revision
    /// log are never touched here.
    fn selection_deletion_shifts_target(
        &self,
        kind: &CrossRefKind,
        target: &str,
        target_pos: &Pos,
        from: &Pos,
        to: &Pos,
    ) -> bool {
        use wordcraft_engine::doc::InlineObject;
        let mut doc = self.session.doc.clone();
        let taken: HashSet<String> = doc.bookmarks().into_iter().map(|(name, _)| name).collect();
        let mut probe = "_BridgeXrefProbe".to_string();
        let mut n = 0;
        while taken.contains(&probe) {
            n += 1;
            probe = format!("_BridgeXrefProbe{n}");
        }
        // The probe stands at the target paragraph's
        // start, which the inside-target refusal has
        // already kept the selection out of, so
        // inserting it cannot move the selection's
        // offsets in the clone.
        if doc
            .insert_object(
                target_pos,
                InlineObject::BookmarkStart {
                    name: probe.clone(),
                },
                &wordcraft_engine::doc::props::CharProps::default(),
            )
            .is_err()
        {
            return true;
        }
        // The engine's own selection deletion, under
        // the real author: untracked it removes the
        // range, tracked it physically removes this
        // author's insertions and marks the rest
        // deleted (see above). A deletion the engine
        // itself would refuse (a content control, a
        // canvas member) cannot prove the target
        // stands, so it refuses here too.
        let mut scratch = Session::new(doc);
        scratch.author = self.session.author.clone();
        scratch.sel = Selection {
            anchor: from.clone(),
            focus: to.clone(),
        };
        if wordcraft_engine::cmd::delete_selection(&mut scratch).is_err() {
            return true;
        }
        let Some((_, probe_pos)) = scratch
            .doc
            .bookmarks()
            .into_iter()
            .find(|(name, _)| name == &probe)
        else {
            return true;
        };
        let found = wordcraft_engine::cmd::citations::ref_targets(&scratch, &kind.value())
            .into_iter()
            .find(|(text, _)| text == target || text.starts_with(target));
        found.is_none_or(|(_, pos)| pos.path != probe_pos.path)
    }

    /// Update the document's fields — caption `SEQ`
    /// numbers, cross-reference `REF`/`PAGEREF`
    /// results, table-of-contents entries — wherever
    /// the caret is (engine `references.updateFields`
    /// with `all`, batch 24), as Word's Ctrl+A, F9.
    /// Generated lists (table of figures, index,
    /// bibliography, table of authorities) are not
    /// rebuilt by the engine's field update; their
    /// own insert/update commands rebuild them
    /// (batch 25), and the panels say so instead of
    /// this button claiming every field.
    /// The engine's field update regenerates the
    /// table of contents exactly as Update Table
    /// does, so it runs the same TOC preflight
    /// first (Dot PR #41 P2): text sharing an
    /// imported TOC range's paragraph is split off
    /// and preserved, and a shape no update can keep
    /// honest — a second inline table sharing the
    /// carrier paragraph, whose cache the regenerate
    /// would clear before computing page numbers, or
    /// a table inside the first one's entries —
    /// refuses and mutates nothing, on this path
    /// exactly as on [`Self::update_toc`]. Any
    /// refusal restores everything exactly, the
    /// split included.
    ///
    /// Ordering (Dot PR #41 round 2 P2): the engine
    /// computes `PAGEREF` page numbers from the
    /// layout before it regenerates the table of
    /// contents at the end of its field update, so a
    /// table that grows — headings added since its
    /// entries were built — would push a target to a
    /// later page while its `PAGEREF` kept the page
    /// from before the growth, stale until a second
    /// update. So the table is regenerated first
    /// (the engine's own `references.updateToc`,
    /// after the preflight above), and only then do
    /// the fields update, against the table's final
    /// size; the field update's own closing
    /// regenerate rebuilds that same-size table.
    /// Only the table runs ahead — the fields
    /// themselves run once, so no date, property,
    /// or citation side effect is doubled. The
    /// split, the table, and the fields are one
    /// undo step, with layout/revision bookkeeping
    /// once, on the final state.
    pub fn update_fields(&mut self) -> Result<(), String> {
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let preserved =
            match self.preserve_shared_toc_text(Some("Update Fields"), TocAction::Update) {
                Ok(preserved) => preserved,
                Err(e) => {
                    self.session.restore(snapshot);
                    self.change_target = change_target;
                    return Err(e);
                }
            };
        // Run on the session directly, not through
        // `run`, so bookkeeping happens once, on the
        // final state (`finish_mutation` below), as
        // in `remove_toc`'s convert-then-remove.
        let result = (|| -> Result<(), String> {
            if self.has_toc() {
                if preserved {
                    self.session.join_next_undo();
                }
                self.session
                    .run("references.updateToc", &serde_json::json!({}))
                    .map_err(|e| e.to_string())?;
                self.session.join_next_undo();
            } else if preserved {
                self.session.join_next_undo();
            }
            // One general pass, then PAGEREF-only
            // passes (Dot PR #41 rounds 3-5 P2):
            // PAGEREF pages are snapshotted before
            // field results are written, so a field
            // that grows (TITLE in a heading, with
            // or without a TOC) can move its target
            // after the snapshot. Extra engine
            // passes recompute PAGEREF from the
            // final layout, but every non-PAGEREF
            // field result and the core properties
            // are restored from before the extra
            // pass, so setter/reader one-pass
            // semantics never re-run. Bounded;
            // unstable refuses with restore.
            for pass in 0..4 {
                if pass > 0 || self.has_toc() {
                    self.session.join_next_undo();
                }
                let before = self.session.doc.clone();
                // Extra passes lock every non-PAGEREF
                // field (TOC excluded: it must rebuild
                // from first-pass results) so setters
                // never re-run and no result is
                // restored by stale index after the
                // TOC structure changes.
                if pass > 0 {
                    self.session.touch();
                    Self::lock_non_pageref_fields(&mut self.session.doc);
                }
                let run = self.session.run(
                    "references.updateFields",
                    &serde_json::json!({ "all": true }),
                );
                if pass > 0 {
                    Self::unlock_non_pageref_fields(&mut self.session.doc);
                }
                run.map_err(|e| e.to_string())?;
                if pass > 0 && self.session.doc == before {
                    return Ok(());
                }
            }
            Err("Update Fields did not stabilize; nothing was changed".to_string())
        })();
        if let Err(e) = result {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        self.change_target = None;
        self.finish_mutation();
        Ok(())
    }

    // --- Table of figures and index (batch 25): the
    // engine's `references.tableOfFigures` /
    // `references.updateFigures` / `references.markEntry`
    // / `references.index` / `references.updateIndex`.
    // Caption collection, entry sorting and page
    // numbers, letter headings, columns, undo grouping,
    // the protected guard, and `.docx` round-trip are
    // the engine's. The bibliography and its source
    // manager are batch 26, below the index methods.
    //
    // Every one of these commands except Mark Entry
    // rebuilds *every* generated list in the main text
    // (the engine's `update_generated`: table of
    // figures, index, bibliography, table of
    // authorities), so the guards below are about all
    // of them, not only the list the button names: a
    // list the rebuild cannot reach would stand stale
    // behind a success claim, and a locked list in the
    // main text would have its result rewritten despite
    // the lock (the engine's rebuild does not check
    // `w:fldLock`). A locked list outside the main text
    // is frozen exactly as its lock asks and blocks
    // nothing.

    /// Whether `instr` is a generated list's field, by
    /// the engine rebuild's own detection: a table of
    /// figures by its `FieldCode` parse (`TOC \c`/`\a`),
    /// the others by the instruction prefix the engine's
    /// `list_kind` / `wrapped_list` match — so a field
    /// the rebuild would treat as a list is guarded as
    /// one here, never claimed as something else.
    fn is_generated_instr(instr: &str) -> bool {
        let trimmed = instr.trim_start();
        trimmed.starts_with("BIBLIOGRAPHY")
            || trimmed.starts_with("INDEX")
            || trimmed.starts_with("TOA")
            || wordcraft_engine::cmd::references::FieldCode::parse(instr).is_table_of_figures()
    }

    /// Scan the shown stories for generated lists (see
    /// [`FiguresState`]): main-text tables of figures,
    /// whether an index stands there, and how many
    /// bibliographies, plus the two blockers — a locked
    /// main-text list the rebuild would rewrite, and an
    /// unlocked list it cannot reach (outside the main
    /// text, nested in another generated list, sharing
    /// its paragraph with one, a range field following
    /// text in its paragraph, or an unbalanced range
    /// start). Read-only.
    fn generated_scan(&self) -> GeneratedScan {
        use wordcraft_engine::doc::InlineObject;
        let doc = &self.session.doc;
        let obj = wordcraft_engine::doc::para::OBJ;
        // Closed range fields per story, and the spans of
        // the generated ones in the body: an inline list
        // inside a generated range's result is deleted
        // with that result on rebuild, and a generated
        // range nested in one likewise.
        let mut closed: Vec<(
            StoryRef,
            wordcraft_engine::doc::Path,
            usize,
            wordcraft_engine::doc::Path,
        )> = Vec::new();
        let mut generated_spans: Vec<(
            wordcraft_engine::doc::Path,
            usize,
            wordcraft_engine::doc::Path,
            usize,
        )> = Vec::new();
        for story in doc.shown_stories() {
            for range in doc.field_ranges(story) {
                closed.push((
                    story,
                    range.start.path.clone(),
                    range.start.off,
                    range.end.path.clone(),
                ));
                if story == StoryRef::Body && Self::is_generated_instr(&range.instr) {
                    generated_spans.push((
                        range.start.path.clone(),
                        range.start.off,
                        range.end.path.clone(),
                        range.end.off,
                    ));
                }
            }
        }
        let in_generated_span = |path: &wordcraft_engine::doc::Path, off: usize| {
            generated_spans
                .iter()
                .any(|(start_path, start_off, end_path, end_off)| {
                    (path, off) > (start_path, *start_off) && (path, off) < (end_path, *end_off)
                })
        };
        let mut figures: Vec<(usize, usize, String)> = Vec::new();
        let mut index_present = false;
        let mut bibliography = 0usize;
        let mut authorities = 0usize;
        let mut unreachable = false;
        let mut locked = false;
        for story in doc.shown_stories() {
            for path in doc.para_paths(story) {
                let Some(para) = doc.para(story, &path) else {
                    continue;
                };
                let main = story == StoryRef::Body && path.depth() == 0;
                let lists: Vec<(usize, &str, bool, bool)> = para
                    .objects_with_offsets()
                    .filter_map(|(off, object)| match object {
                        InlineObject::Field { instr, locked, .. }
                            if Self::is_generated_instr(instr) =>
                        {
                            Some((off, instr.as_str(), *locked, false))
                        }
                        InlineObject::FieldStart { instr, locked, .. }
                            if Self::is_generated_instr(instr) =>
                        {
                            Some((off, instr.as_str(), *locked, true))
                        }
                        _ => None,
                    })
                    .collect();
                for (off, instr, field_locked, is_range) in &lists {
                    let field = wordcraft_engine::cmd::references::FieldCode::parse(instr);
                    let after_text = para
                        .text
                        .get(..*off)
                        .is_none_or(|t| !t.chars().all(|c| c.is_whitespace() || c == obj));
                    let reachable = main
                        && lists.len() == 1
                        && !in_generated_span(&path, *off)
                        && (!*is_range
                            || (!after_text
                                && closed.iter().any(|(closed_story, start, start_off, end)| {
                                    *closed_story == story
                                        && start == &path
                                        && start_off == off
                                        && end.depth() == 0
                                        // The engine searches
                                        // at most 10,000 blocks
                                        // for the closing field
                                        // end (`MAX_WRAPPED`):
                                        // a range closed beyond
                                        // that is never
                                        // converted, so its
                                        // cache would stand
                                        // stale behind an
                                        // update claim.
                                        && end.last() - path.last() < 10_000
                                })));
                    // A locked list in the main text
                    // blocks however it stands there: the
                    // rebuild does not check the lock, and
                    // a shared-paragraph carrier, a list
                    // nested in another's entries, or a
                    // range it converts all have their
                    // cached result cleared or deleted
                    // with the list it does reach (Dot
                    // PR #42 P2). A locked list inside a
                    // wrapped range's result blocks too,
                    // table cell included: the conversion
                    // deletes every block between the
                    // range's ends, table and locked field
                    // with it (Dot PR #42 round 2 P2).
                    // Only a locked list outside the main
                    // text and outside every range result
                    // — header, footer, note, independent
                    // table cell — is frozen as its lock
                    // asks and blocks nothing.
                    // Span identity includes the story:
                    // the spans are body ranges, so a
                    // header/footer/note field whose
                    // (path, offset) merely overlaps a
                    // body span's coordinates is not in
                    // it — the rebuild never touches that
                    // story (Dot PR #42 round 3 P2).
                    if *field_locked
                        && (main || (story == StoryRef::Body && in_generated_span(&path, *off)))
                    {
                        locked = true;
                    }
                    if reachable {
                        if field.is_table_of_figures() {
                            let label = field
                                .arg('c')
                                .or_else(|| field.arg('a'))
                                .unwrap_or("Figure")
                                .to_string();
                            figures.push((path.last(), *off, label));
                        }
                        if field.name == "INDEX" {
                            index_present = true;
                        }
                        // By the engine rebuild's own
                        // prefix, like `is_generated_instr`:
                        // a `BIBLIOGRAPHY…` instruction is
                        // rebuilt as one whatever follows.
                        if instr.trim_start().starts_with("BIBLIOGRAPHY") {
                            bibliography += 1;
                        }
                        if instr.trim_start().starts_with("TOA") {
                            authorities += 1;
                        }
                    } else if !*field_locked {
                        unreachable = true;
                    }
                }
            }
        }
        figures.sort();
        GeneratedScan {
            figures: figures.into_iter().map(|(_, _, label)| label).collect(),
            index_present,
            bibliography,
            authorities,
            unreachable,
            locked,
        }
    }

    /// The body spans a generated list's rebuild owns:
    /// a wrapped range field's result (start to end),
    /// and an inline carrier paragraph with the
    /// `ListEntry` entry paragraphs after it. Inserting
    /// a list — or marking an index entry — inside one
    /// puts the new field where the next rebuild
    /// deletes it with the old entries: inside a range
    /// the conversion deletes every block between its
    /// ends, new carrier included, and the insert would
    /// report success for a list that no longer stands
    /// (Dot PR #42 P2). Read-only.
    fn generated_regions(
        &self,
    ) -> Vec<(
        wordcraft_engine::doc::Path,
        usize,
        wordcraft_engine::doc::Path,
        usize,
    )> {
        use wordcraft_engine::doc::InlineObject;
        let doc = &self.session.doc;
        let mut regions: Vec<(
            wordcraft_engine::doc::Path,
            usize,
            wordcraft_engine::doc::Path,
            usize,
        )> = doc
            .field_ranges(StoryRef::Body)
            .into_iter()
            .filter(|range| Self::is_generated_instr(&range.instr))
            .map(|range| {
                (
                    range.start.path,
                    range.start.off,
                    range.end.path,
                    range.end.off,
                )
            })
            .collect();
        let mut carrier: Option<(
            wordcraft_engine::doc::Path,
            wordcraft_engine::doc::Path,
            usize,
        )> = None;
        for (index, block) in doc.body.iter().enumerate() {
            let Some(para) = block.as_para() else {
                if let Some((start, end_path, end_off)) = carrier.take() {
                    regions.push((start, 0, end_path, end_off));
                }
                continue;
            };
            let path = wordcraft_engine::doc::Path::top(index);
            let has_list = para.objects.iter().any(|object| {
                matches!(object, InlineObject::Field { instr, .. }
                    if Self::is_generated_instr(instr))
            });
            let is_entry = para.props.style.as_deref() == Some("ListEntry") && !has_list;
            if has_list {
                if let Some((start, end_path, end_off)) = carrier.take() {
                    regions.push((start, 0, end_path, end_off));
                }
                carrier = Some((path.clone(), path, para.len()));
            } else if is_entry && carrier.is_some() {
                let (_, end_path, end_off) = carrier.as_mut().unwrap();
                *end_path = path;
                *end_off = para.len();
            } else if let Some((start, end_path, end_off)) = carrier.take() {
                regions.push((start, 0, end_path, end_off));
            }
        }
        if let Some((start, end_path, end_off)) = carrier.take() {
            regions.push((start, 0, end_path, end_off));
        }
        regions
    }

    /// The reason inserting at the selection's end — or
    /// marking there — must refuse because the point
    /// stands inside a generated list's own span (see
    /// [`DocumentView::generated_regions`]), if any.
    fn generated_span_blocker(&self, what: &str) -> Option<String> {
        self.span_blocker(what, &self.generated_regions())
    }

    /// [`DocumentView::generated_span_blocker`] over
    /// given regions: the forms insert passes
    /// [`DocumentView::list_entry_regions`], whose
    /// spans also hold a table of contents' entries —
    /// a plain `TOC` is no batch-25/26/27 generated
    /// list, so the generated regions alone let a
    /// control into its entries, where the next TOC
    /// update deletes it with the old entries (Dot
    /// PR #49 P2).
    fn span_blocker(
        &self,
        what: &str,
        regions: &[(
            wordcraft_engine::doc::Path,
            usize,
            wordcraft_engine::doc::Path,
            usize,
        )],
    ) -> Option<String> {
        let (_, end) = self.session.sel.ordered();
        if end.story != StoryRef::Body {
            return None;
        }
        regions
            .iter()
            .any(|(start_path, start_off, end_path, end_off)| {
                (end.path.0.as_slice(), end.off) > (start_path.0.as_slice(), *start_off)
                    && (end.path.0.as_slice(), end.off) < (end_path.0.as_slice(), *end_off)
                    || end.path == *start_path && *start_off == 0
                    || end.path == *end_path && end.off <= *end_off && start_path != end_path
                    // At a single-paragraph range's end
                    // marker the insert still lands
                    // inside its result, before the
                    // marker.
                    || end.path == *end_path && end.off == *end_off && start_path == end_path
            })
            .then(|| {
                format!(
                    "{what} outside a generated list's entries — inside them                      the next update deletes it with the old entries; move the                      caret into the main text first"
                )
            })
    }

    /// The reason an operation that *replaces* the
    /// selection (inserting a citation) must refuse
    /// because the selection intersects a generated
    /// list's span (see
    /// [`DocumentView::generated_regions`]), if any.
    /// The point check above only sees the selection's
    /// end, so a selection starting inside a wrapped
    /// range's entries and ending in the text after its
    /// field end — or spanning the whole range — passed
    /// it, and replacing that selection deleted the
    /// field end (or the whole carrier) and corrupted
    /// the list behind a success claim (Dot PR #43 P2).
    /// A non-collapsed selection refuses when it crosses
    /// into, out of, or over a region, starts at the
    /// region's end marker, or ends at a region's start
    /// from an earlier paragraph (replacing it would
    /// merge that paragraph into the carrier). A
    /// selection wholly before or after a region, and a
    /// caret (the point check's business), pass.
    /// Operations that collapse the selection to its end
    /// or mark at its end do not replace it and keep the
    /// point check only.
    fn generated_replace_blocker(&self, what: &str) -> Option<String> {
        self.replace_blocker(what, &self.generated_regions())
    }

    /// [`DocumentView::generated_replace_blocker`]
    /// over given regions (see
    /// [`DocumentView::span_blocker`] for why the
    /// forms insert passes the wider list-entry
    /// regions, table of contents included).
    fn replace_blocker(
        &self,
        what: &str,
        regions: &[(
            wordcraft_engine::doc::Path,
            usize,
            wordcraft_engine::doc::Path,
            usize,
        )],
    ) -> Option<String> {
        let (start, end) = self.session.sel.ordered();
        if start == end || start.story != StoryRef::Body || end.story != StoryRef::Body {
            return None;
        }
        let sel_start = (start.path.0.as_slice(), start.off);
        let sel_end = (end.path.0.as_slice(), end.off);
        regions
            .iter()
            .any(|(start_path, start_off, end_path, end_off)| {
                let region_start = (start_path.0.as_slice(), *start_off);
                let region_end = (end_path.0.as_slice(), *end_off);
                (sel_start <= region_end && sel_end > region_start)
                    || (sel_end == region_start && start.path != *start_path)
            })
            .then(|| {
                format!(
                    "{what} with a selection outside a generated list's entries — \
                     this selection crosses the list, and replacing it would \
                     delete part of the list with the selected text; select \
                     text outside the list first"
                )
            })
    }

    /// How many `XE` marks stand inside a generated
    /// list's span, where the next rebuild deletes
    /// them with the old entries. Mark All searches
    /// the body and skips only `ListEntry`/TOC-styled
    /// paragraphs, so a match in an imported range's
    /// entries (Word styles) would land there; the
    /// mark path compares this count before/after and
    /// rolls back instead of reporting a mark the
    /// next update erases. Read-only.
    fn xe_in_generated_regions(&self) -> usize {
        use wordcraft_engine::doc::InlineObject;
        let regions = self.generated_regions();
        if regions.is_empty() {
            return 0;
        }
        self.session
            .doc
            .para_paths(StoryRef::Body)
            .iter()
            .filter_map(|path| {
                self.session
                    .doc
                    .para(StoryRef::Body, path)
                    .map(|para| (path, para))
            })
            .flat_map(|(path, para)| {
                para.objects_with_offsets()
                    .filter(|(_, object)| {
                        matches!(object, InlineObject::Field { instr, .. }
                            if wordcraft_engine::cmd::references::FieldCode::parse(instr)
                                .name
                                == "XE")
                    })
                    .map(move |(off, _)| (path.clone(), off))
            })
            .filter(|(path, off)| {
                regions
                    .iter()
                    .any(|(start_path, start_off, end_path, end_off)| {
                        (path.0.as_slice(), *off) > (start_path.0.as_slice(), *start_off)
                            && (path.0.as_slice(), *off) < (end_path.0.as_slice(), *end_off)
                    })
            })
            .count()
    }

    /// The reason an insert/update that rebuilds every
    /// generated list must refuse, if any (see the
    /// batch-25 note above): a locked main-text list
    /// first, then an unreachable one. `None` when every
    /// list stands where the rebuild reaches it.
    fn generated_list_blocker(&self) -> Option<String> {
        let GeneratedScan {
            unreachable,
            locked,
            ..
        } = self.generated_scan();
        if locked {
            Some(
                "a generated list (table of figures, index, bibliography, or table \
                 of authorities) is locked — unlock it before inserting or updating \
                 a list, so its result is not rewritten"
                    .into(),
            )
        } else if unreachable {
            Some(
                "a generated list (table of figures, index, bibliography, or table \
                 of authorities) is in a table, text box, header, footer, or note, \
                 nested in another list, sharing a paragraph with one, or follows \
                 text in its paragraph, where it can't be updated; move it into the \
                 main text in its own paragraph first"
                    .into(),
            )
        } else {
            None
        }
    }

    /// The tables of figures the document holds (see
    /// [`FiguresState`]). Read-only: no dirty flag, no
    /// revision bump.
    pub fn figures_state(&self) -> FiguresState {
        let scan = self.generated_scan();
        FiguresState {
            labels: scan.figures,
            unreachable: scan.unreachable,
            locked: scan.locked,
        }
    }

    /// The index the document holds and its marked
    /// entries (see [`IndexState`]). Read-only.
    pub fn index_state(&self) -> IndexState {
        use wordcraft_engine::doc::InlineObject;
        let scan = self.generated_scan();
        let (present, unreachable, locked) = (scan.index_present, scan.unreachable, scan.locked);
        let marked = self
            .session
            .doc
            .para_paths(StoryRef::Body)
            .iter()
            .filter_map(|path| self.session.doc.para(StoryRef::Body, path))
            .flat_map(|para| para.objects.iter())
            .filter(|object| {
                matches!(object, InlineObject::Field { instr, .. }
                    if wordcraft_engine::cmd::references::FieldCode::parse(instr).name
                        == "XE")
            })
            .count();
        IndexState {
            present,
            unreachable,
            locked,
            marked,
        }
    }

    /// Whether the selection stands in the main text
    /// (body, not in a table) — where a generated list
    /// goes. The engine command deletes the selection
    /// before checking, so this refusal runs first and
    /// mutates nothing.
    fn selection_in_main_text(&self) -> bool {
        let sel = &self.session.sel;
        sel.anchor.story == StoryRef::Body
            && sel.focus.story == StoryRef::Body
            && sel.anchor.path.depth() == 0
            && sel.focus.path.depth() == 0
    }

    /// Insert a table of figures at the caret (engine
    /// `references.tableOfFigures`, batch 25), listing
    /// the captions of the chosen label with their page
    /// numbers. Inserting again adds another table —
    /// a second label's table is legitimate, and the
    /// heading lists the tables that stand — it never
    /// replaces one. A selection is never deleted by
    /// the insert: it collapses to its end first, as
    /// with the table of contents, and a refusal
    /// restores it exactly. A label the engine would
    /// silently rewrite (empty replaced with Figure,
    /// over 40 characters, quotes/backslashes/control
    /// characters stripped) is refused before any
    /// command runs, so what the panel showed is what
    /// lands. The insert rebuilds every generated list,
    /// so a locked or unreachable one refuses it (see
    /// the batch-25 note above).
    pub fn insert_figures(&mut self, options: &FiguresOptions) -> Result<(), String> {
        let label = options.label.trim();
        if label.is_empty()
            || label.chars().count() > 40
            || label
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err("table of figures label must be 1–40 characters without \
                 quotes, backslashes, or control characters"
                .into());
        }
        if !self.selection_in_main_text() {
            return Err("insert a table of figures in the main text — a list in a \
                 table, header, footer, or note cannot be updated"
                .into());
        }
        if let Some(blocker) = self.generated_list_blocker() {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_span_blocker("insert a table of figures") {
            return Err(blocker);
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let (_, end) = self.session.sel.ordered();
        self.session.sel = Selection::caret(end);
        let params = serde_json::json!({
            "label": label,
            "includeLabel": options.include_label,
            "pageNumbers": options.page_numbers,
            "rightAlign": options.right_align,
            "tabLeader": options.leader.value(),
        });
        if let Err(e) = self.run("references.tableOfFigures", params) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(())
    }

    /// Rebuild the tables of figures' entries and page
    /// numbers (engine `references.updateFigures`,
    /// batch 25), wherever the caret is. With no table
    /// this is `Ok(false)` and changes nothing — the
    /// engine command would otherwise count as a
    /// mutation for a no-op. The rebuild covers every
    /// generated list, so a locked or unreachable one
    /// refuses and mutates nothing, even beside a
    /// table that could update.
    pub fn update_figures(&mut self) -> Result<bool, String> {
        if let Some(blocker) = self.generated_list_blocker() {
            return Err(blocker);
        }
        if self.figures_state().labels.is_empty() {
            return Ok(false);
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        if let Err(e) = self.run("references.updateFigures", serde_json::json!({})) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        Ok(true)
    }

    /// One index entry text the engine would silently
    /// rewrite — over 200 characters, quotes or control
    /// characters it strips, a backslash its field-code
    /// parse would read as an escape, a colon that
    /// would split it into another level than the
    /// panel's fields show — refused here instead.
    /// Leading/trailing spaces are trimmed, as the
    /// engine trims.
    fn index_entry_text(value: &str, what: &str, allow_colon: bool) -> Result<String, String> {
        let text = value.trim();
        if text.chars().count() > 200
            || text
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
            || (!allow_colon && text.contains(':'))
        {
            return Err(format!(
                "index {what} must be at most 200 characters without quotes, \
                 backslashes, or control characters{}",
                if allow_colon {
                    ""
                } else {
                    " or a colon (a colon starts another index level)"
                }
            ));
        }
        Ok(text.to_string())
    }

    /// Mark an index entry at the selection (engine
    /// `references.markEntry`, batch 25), returning how
    /// many `XE` marks landed — one, or under Mark All
    /// one per body paragraph carrying the text without
    /// this entry yet (zero is reported, never dressed
    /// as a mark). The selection's text is kept; the
    /// mark stands at its end, hidden as Word's. A
    /// caret outside the body is refused: the index
    /// collects body marks only, so a header/note mark
    /// would never be listed. A cross-reference and a
    /// page-range bookmark together refuse — the engine
    /// would silently drop the bookmark — as does a
    /// hidden or missing bookmark, and entry text the
    /// engine would silently rewrite.
    pub fn mark_index_entry(&mut self, options: &IndexEntryOptions) -> Result<usize, String> {
        if self.session.sel.focus.story != StoryRef::Body
            || self.session.sel.anchor.story != StoryRef::Body
        {
            return Err(
                "mark an index entry from the body text — marks in headers, \
                 footers, and notes are not collected into the index"
                    .into(),
            );
        }
        if let Some(blocker) = self.generated_span_blocker("mark an index entry") {
            return Err(blocker);
        }
        let entry = Self::index_entry_text(&options.entry, "entry", false)?;
        if entry.is_empty() {
            return Err("type an index entry, or select the text to mark".into());
        }
        let subentry = Self::index_entry_text(&options.subentry, "subentry", false)?;
        let cross_reference =
            Self::index_entry_text(&options.cross_reference, "cross-reference", true)?;
        let bookmark = options
            .bookmark
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if !cross_reference.is_empty() && bookmark.is_some() {
            return Err("an index entry shows a cross-reference or a bookmark page \
                 range, not both — clear one first"
                .into());
        }
        if let Some(name) = bookmark
            && (name.starts_with('_')
                || !self
                    .session
                    .doc
                    .bookmarks()
                    .iter()
                    .any(|(existing, _)| existing == name))
        {
            return Err(format!(
                "no visible bookmark `{name}` for the index page range"
            ));
        }
        let mut params = serde_json::json!({
            "entry": entry,
            "bold": options.bold,
            "italic": options.italic,
        });
        if !subentry.is_empty() {
            params["subentry"] = serde_json::json!(subentry);
        }
        if !cross_reference.is_empty() {
            params["crossReference"] = serde_json::json!(cross_reference);
        }
        if let Some(name) = bookmark {
            params["bookmark"] = serde_json::json!(name);
        }
        if options.all {
            // Mark All searches the selection's text, or
            // the entry itself at a caret (Word's dialog).
            // A selection spanning paragraphs or objects
            // can never match a paragraph, so it refuses
            // instead of reporting zero marks as success.
            let selected = self.selected_text();
            let search = selected.trim();
            if search.contains(['\n', '\r', '\u{fffc}']) {
                return Err("mark all needs a one-line selection, or a caret to \
                     search for the entry text"
                    .into());
            }
            params["all"] = serde_json::json!(true);
            params["text"] = serde_json::json!(if search.is_empty() {
                entry.as_str()
            } else {
                search
            });
        }
        let xe_inside_before = self.xe_in_generated_regions();
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        match self.run("references.markEntry", params) {
            Ok(out) => {
                if self.xe_in_generated_regions() > xe_inside_before {
                    self.session.restore(snapshot);
                    self.change_target = change_target;
                    return Err("mark an index entry outside a generated list's entries — \
                         a match inside them would be deleted with the old entries \
                         on the next update"
                        .into());
                }
                Ok(out
                    .get("marked")
                    .and_then(|marked| marked.as_u64())
                    .unwrap_or(0) as usize)
            }
            Err(e) => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                Err(e)
            }
        }
    }

    /// Insert the index at the caret, or give the
    /// index that stands these settings and rebuild it
    /// where it stands (engine `references.index`,
    /// batch 25), returning whether an existing index
    /// was re-set. A new index never deletes the
    /// selection: it collapses to its end first, as
    /// with the table of contents, and a refusal
    /// restores it exactly; re-setting an existing
    /// index leaves the selection where it is. A new
    /// index goes in the main text only. The insert
    /// rebuilds every generated list, so a locked or
    /// unreachable one refuses it.
    pub fn insert_index(&mut self, options: &IndexOptions) -> Result<bool, String> {
        if !(1..=4).contains(&options.columns) {
            return Err(format!(
                "index columns must be 1–4, not {}",
                options.columns
            ));
        }
        if let Some(blocker) = self.generated_list_blocker() {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_span_blocker("insert the index") {
            return Err(blocker);
        }
        let present = self.index_state().present;
        if !present && !self.selection_in_main_text() {
            return Err("insert the index in the main text — a list in a table, \
                 header, footer, or note cannot be updated"
                .into());
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        if !present {
            let (_, end) = self.session.sel.ordered();
            self.session.sel = Selection::caret(end);
        }
        let params = serde_json::json!({
            "type": options.kind.value(),
            "columns": options.columns,
            "rightAlign": options.right_align,
            "tabLeader": options.leader.value(),
            "headings": options.headings,
        });
        if let Err(e) = self.run("references.index", params) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(present)
    }

    /// Rebuild the index's entries and page numbers
    /// (engine `references.updateIndex`, batch 25),
    /// wherever the caret is. With no index this is
    /// `Ok(false)` and changes nothing. The rebuild
    /// covers every generated list, so a locked or
    /// unreachable one refuses and mutates nothing —
    /// the engine's own unreachable-index refusal,
    /// extended to the lists its rebuild would leave
    /// stale beside the index.
    pub fn update_index(&mut self) -> Result<bool, String> {
        if let Some(blocker) = self.generated_list_blocker() {
            return Err(blocker);
        }
        if !self.index_state().present {
            return Ok(false);
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        if let Err(e) = self.run("references.updateIndex", serde_json::json!({})) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        Ok(true)
    }

    /// The entry a `TA` mark field carries, parsed
    /// exactly as the engine's table-of-authorities
    /// rebuild parses it: a field whose instruction,
    /// trimmed, starts with `TA`, and its first quoted
    /// string (empty when it has none — the rebuild
    /// lists that as an empty entry, so the state
    /// counts it too instead of hiding it). `None`
    /// for any other field, range fields included:
    /// the rebuild collects inline `TA` fields only.
    fn ta_entry(instr: &str) -> Option<String> {
        let trimmed = instr.trim_start();
        trimmed
            .starts_with("TA")
            .then(|| trimmed.split('"').nth(1).unwrap_or("").to_string())
    }

    /// The table of authorities the document holds
    /// and its marked citations (see
    /// [`AuthoritiesState`]). Read-only.
    pub fn authorities_state(&self) -> AuthoritiesState {
        use wordcraft_engine::doc::InlineObject;
        let scan = self.generated_scan();
        let mut entries: Vec<(String, usize)> = Vec::new();
        let mut marked = 0usize;
        for path in self.session.doc.para_paths(StoryRef::Body) {
            let Some(para) = self.session.doc.para(StoryRef::Body, &path) else {
                continue;
            };
            for object in &para.objects {
                if let InlineObject::Field { instr, .. } = object
                    && let Some(entry) = Self::ta_entry(instr)
                {
                    marked += 1;
                    match entries.iter_mut().find(|(existing, _)| *existing == entry) {
                        Some((_, count)) => *count += 1,
                        None => entries.push((entry, 1)),
                    }
                }
            }
        }
        AuthoritiesState {
            present: scan.authorities,
            unreachable: scan.unreachable,
            locked: scan.locked,
            marked,
            entries,
        }
    }

    /// Mark a citation for the table of authorities
    /// at the selection (engine
    /// `references.markCitation`, batch 27), returning
    /// how many marks of this entry now stand in the
    /// body — marking the same authority again is how
    /// its page list grows, so the count is reported,
    /// never refused as a duplicate. The selection's
    /// text is kept; the hidden `TA` mark stands at
    /// its end, as Word's. A caret outside the body
    /// is refused: the table collects body marks
    /// only, so a header/note mark would never be
    /// listed (marking in a table cell works and is
    /// collected). Entry text the engine would
    /// silently rewrite — quotes it strips, a
    /// backslash its field parse would read as a
    /// switch, control characters, over 200
    /// characters — refuses before any command runs.
    /// Marking rebuilds nothing, so it still works
    /// beside a locked or unreachable generated list;
    /// a standing table lists the new mark only after
    /// Update, and the panel says so.
    pub fn mark_authority_citation(&mut self, entry: &str) -> Result<usize, String> {
        if self.session.sel.focus.story != StoryRef::Body
            || self.session.sel.anchor.story != StoryRef::Body
        {
            return Err("mark a citation from the body text — marks in headers, \
                 footers, and notes are not collected into the table of \
                 authorities"
                .into());
        }
        if let Some(blocker) = self.generated_span_blocker("mark a citation") {
            return Err(blocker);
        }
        let entry = entry.trim();
        if entry.is_empty() {
            return Err("type the citation to mark, or select it first".into());
        }
        if entry.chars().count() > 200
            || entry
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err("citation entry must be at most 200 characters without \
                 quotes, backslashes, or control characters"
                .into());
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        if let Err(e) = self.run(
            "references.markCitation",
            serde_json::json!({ "entry": entry }),
        ) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        Ok(self
            .authorities_state()
            .entries
            .into_iter()
            .find(|(existing, _)| existing == entry)
            .map(|(_, count)| count)
            .unwrap_or(0))
    }

    /// One selection endpoint tracked through a
    /// generated-list rebuild by a probe bookmark (see
    /// [`DocumentView::probe_selection`]): the probe's
    /// name, or the position to keep when no probe was
    /// placed (an endpoint outside the body, whose
    /// story the rebuild never shifts).
    fn probe_selection(
        &mut self,
        endpoints: &[(bool, Pos)],
        map_inside_entries: bool,
    ) -> Result<Vec<SelProbe>, String> {
        use wordcraft_engine::doc::InlineObject;
        // An endpoint inside a generated list's entries
        // has no paragraph to survive in: the rebuild
        // deletes the old entries. It moves to the
        // first paragraph after the list that is not
        // itself inside a list's entries — the text
        // following the table, or the first cell when
        // a table follows — so typing after an update
        // lands there, never in a stale entry the next
        // update deletes. When no such paragraph
        // stands after the list (the entries end the
        // document) there is no surviving position to
        // move to, and the update refuses before any
        // probe is placed rather than falling back to
        // the engine's pre-rebuild selection path,
        // which the rebuilt entries have shifted under
        // it (Dot PR #44, second P2 round).
        let regions = if map_inside_entries {
            self.generated_regions()
        } else {
            Vec::new()
        };
        let inside_entries = |path: &wordcraft_engine::doc::Path, off: usize| {
            regions
                .iter()
                .any(|(start_path, start_off, end_path, end_off)| {
                    (path.0.as_slice(), off) > (start_path.0.as_slice(), *start_off)
                        && (path.0.as_slice(), off) <= (end_path.0.as_slice(), *end_off)
                        && path != start_path
                })
        };
        let mapped = |pos: &Pos| -> Result<Pos, String> {
            if pos.story != StoryRef::Body || pos.path.depth() != 0 {
                return Ok(pos.clone());
            }
            for (start_path, start_off, end_path, end_off) in &regions {
                let inside = (pos.path.0.as_slice(), pos.off)
                    > (start_path.0.as_slice(), *start_off)
                    && (pos.path.0.as_slice(), pos.off) <= (end_path.0.as_slice(), *end_off)
                    && pos.path != *start_path;
                if inside {
                    let paths = self.session.doc.para_paths(StoryRef::Body);
                    let after = paths
                        .iter()
                        .position(|path| path == end_path)
                        .and_then(|end| {
                            paths[end + 1..]
                                .iter()
                                .find(|path| !inside_entries(path, 0))
                        });
                    return match after {
                        Some(path) => Ok(Pos {
                            story: StoryRef::Body,
                            path: path.clone(),
                            off: 0,
                        }),
                        None => Err("update the table with the caret outside its entries — \
                             the entries end the document, so there is no text \
                             after them for the caret to move to; move the caret \
                             into the main text first"
                            .into()),
                    };
                }
            }
            Ok(pos.clone())
        };
        let taken: HashSet<String> = self
            .session
            .doc
            .bookmarks()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let mut probes: Vec<SelProbe> = Vec::new();
        let mut to_insert: Vec<(usize, Pos, String)> = Vec::new();
        for (index, (is_anchor, pos)) in endpoints.iter().enumerate() {
            let pos = mapped(pos)?;
            if pos.story != StoryRef::Body {
                probes.push((*is_anchor, None, Some(pos)));
                continue;
            }
            let base = if *is_anchor {
                "_BridgeAuthProbeA"
            } else {
                "_BridgeAuthProbeF"
            };
            let mut name = base.to_string();
            let mut n = 0;
            while taken.contains(&name)
                || probes
                    .iter()
                    .any(|(_, used, _)| used.as_deref() == Some(name.as_str()))
            {
                n += 1;
                name = format!("{base}{n}");
            }
            to_insert.push((index, pos, name.clone()));
            probes.push((*is_anchor, Some(name), None));
        }
        // Later endpoints first, so inserting a probe
        // never shifts the offset an earlier probe is
        // placed at in the same paragraph.
        to_insert.sort_by(|a, b| {
            (b.1.path.0.as_slice(), b.1.off).cmp(&(a.1.path.0.as_slice(), a.1.off))
        });
        for (_, pos, name) in to_insert {
            self.session
                .doc
                .insert_object(
                    &pos,
                    InlineObject::BookmarkStart { name },
                    &wordcraft_engine::doc::props::CharProps::default(),
                )
                .map_err(|e| e.to_string())?;
        }
        self.session.touch();
        Ok(probes)
    }

    /// Put the selection back where the probes stand
    /// after a rebuild and take the probes out. A
    /// probe that did not survive the rebuild is an
    /// error, never a fallback to the engine's
    /// selection: that path still names the document
    /// as it stood before the rebuild, and clamping
    /// it into the rebuilt one lands the caret on
    /// whatever paragraph the shifted entries left
    /// there (Dot PR #44, second P2 round). The
    /// caller restores its snapshot, so the refusal
    /// changes nothing. Anchor and focus are restored
    /// independently, so a backward selection stays
    /// backward however the entries above it grew or
    /// shrank.
    fn restore_probed_selection(&mut self, probes: &[SelProbe]) -> Result<(), String> {
        let obj = wordcraft_engine::doc::para::OBJ.len_utf8();
        let bookmarks = self.session.doc.bookmarks();
        let mut found: Vec<(bool, Pos)> = Vec::new();
        let mut to_delete: Vec<Pos> = Vec::new();
        for (is_anchor, name, keep) in probes {
            let pos = match (name, keep) {
                (_, Some(keep)) => keep.clone(),
                (Some(name), None) => match bookmarks.iter().find(|(n, _)| n == name) {
                    Some((_, pos)) => {
                        to_delete.push(pos.clone());
                        pos.clone()
                    }
                    None => {
                        return Err("the table of authorities rebuild lost the selection — \
                             nothing was changed"
                            .into());
                    }
                },
                (None, None) => self.session.doc.clamp(&self.session.sel.focus),
            };
            found.push((*is_anchor, pos));
        }
        // Delete later probes first; an endpoint after
        // a deleted probe in its paragraph shifts back
        // by the probe object's width.
        to_delete.sort_by(|a, b| (b.path.0.as_slice(), b.off).cmp(&(a.path.0.as_slice(), a.off)));
        for pos in &to_delete {
            if let Ok(para) = self.session.doc.para_mut(pos.story, &pos.path) {
                let _ = para.delete(pos.off, pos.off + obj);
            }
            for (_, endpoint) in &mut found {
                if endpoint.story == pos.story
                    && endpoint.path == pos.path
                    && endpoint.off > pos.off
                {
                    endpoint.off -= obj;
                }
            }
        }
        let anchor = found
            .iter()
            .find(|(is_anchor, _)| *is_anchor)
            .map(|(_, pos)| pos.clone());
        let focus = found
            .iter()
            .find(|(is_anchor, _)| !*is_anchor)
            .map(|(_, pos)| pos.clone());
        if let Some(anchor) = anchor {
            self.session.sel.anchor = self.session.doc.clamp(&anchor);
        }
        // A collapsed selection probed once: both ends
        // stand where the one probe stood.
        let focus = focus.or_else(|| {
            found
                .iter()
                .find(|(is_anchor, _)| *is_anchor)
                .map(|(_, pos)| pos.clone())
        });
        if let Some(focus) = focus {
            self.session.sel.focus = self.session.doc.clamp(&focus);
        }
        self.session.touch();
        Ok(())
    }

    /// Body blocks carrying a generated list's field
    /// (table of authorities, table of figures, index,
    /// or bibliography), frozen ones included (see
    /// [`DocumentView::rebuild_generated_fixpoint`]), in
    /// document order. Only main-text lists stand here
    /// when the fixpoint runs: a locked or unreachable
    /// one refused the insert/update before it, and the
    /// engine rebuild that ran first converted every
    /// wrapped range list to this inline carrier form.
    fn generated_carriers(&self, frozen_prefix: &str) -> Vec<usize> {
        use wordcraft_engine::doc::InlineObject;
        self.session
            .doc
            .body
            .iter()
            .enumerate()
            .filter(|(_, block)| {
                block.as_para().is_some_and(|para| {
                    para.objects.iter().any(|object| {
                        matches!(object, InlineObject::Field { instr, .. }
                            if Self::is_generated_instr(instr)
                                || (!frozen_prefix.is_empty()
                                    && instr.starts_with(frozen_prefix)))
                    })
                })
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Whether `para` is a generated list's entry: a
    /// paragraph in `entry_style` carrying no list
    /// field of its own — a following list's carrier
    /// styled `ListEntry` (an imported table of
    /// figures or index standing immediately after
    /// this list's entries) is that list's heading,
    /// never this list's entry to placeholder or
    /// remove. A *frozen* carrier counts too: its
    /// prefixed instruction is no longer a generated
    /// list's field by
    /// [`DocumentView::is_generated_instr`], so
    /// without the frozen check this scan would run
    /// straight through the carrier and its entries,
    /// placeholdering them and stripping the frozen
    /// field with the placeholders (Dot PR #44 P2,
    /// frozen-carrier round). The engine rebuild has
    /// the same blind spot — its entry test is
    /// `ListEntry` with no recognized list field —
    /// so during the fixpoint every `ListEntry`
    /// paragraph in the main text wears one temporary
    /// clone of the style instead, carriers included
    /// (see
    /// [`DocumentView::rebuild_generated_fixpoint`]);
    /// the boundary must hold on both sides, and
    /// `entry_style` names whichever of the two the
    /// entries currently wear.
    fn is_generated_entry(
        para: &wordcraft_engine::doc::Paragraph,
        frozen_prefix: &str,
        entry_style: &str,
    ) -> bool {
        use wordcraft_engine::doc::InlineObject;
        para.props.style.as_deref() == Some(entry_style)
            && !para.objects.iter().any(|object| {
                matches!(object, InlineObject::Field { instr, .. }
                    if Self::is_generated_instr(instr)
                        || (!frozen_prefix.is_empty()
                            && instr
                                .strip_prefix(frozen_prefix)
                                .is_some_and(Self::is_generated_instr)))
            })
    }

    /// The entry texts of every generated list, list by
    /// list: the consecutive entry paragraphs after
    /// each carrier, exactly the paragraphs the
    /// engine rebuild removes and rewrites. Frozen
    /// carriers are carriers here too, so the lists
    /// line up whether or not a pass has frozen them.
    fn generated_entry_texts(&self, frozen_prefix: &str, entry_style: &str) -> Vec<Vec<String>> {
        self.generated_carriers(frozen_prefix)
            .into_iter()
            .map(|carrier| {
                self.session.doc.body[carrier + 1..]
                    .iter()
                    .map_while(|block| {
                        block.as_para().filter(|para| {
                            Self::is_generated_entry(para, frozen_prefix, entry_style)
                        })
                    })
                    .map(|para| para.text.clone())
                    .collect()
            })
            .collect()
    }

    /// Freeze every generated list in the main text
    /// except the carrier at `except` (or every one,
    /// with `None`) by prefixing its field instruction
    /// with a name the engine rebuild does not
    /// recognize, so a fixpoint pass rebuilds only the
    /// list it is correcting. The excepted carrier is
    /// unfrozen: an earlier pass froze it while
    /// correcting another list, and a pass that left
    /// its own list frozen would delete the
    /// placeholders and rebuild nothing in their
    /// place. Lists already frozen keep their single
    /// prefix.
    ///
    /// A frozen carrier styled `ListEntry` — an
    /// imported table of figures or index standing
    /// immediately after the entries of the list a
    /// pass is correcting — needs no restyling here:
    /// it already wears the fixpoint's temporary
    /// clone of `ListEntry`, as every `ListEntry`
    /// paragraph in the main text does while the
    /// fixpoint runs, so the engine rebuild — whose
    /// entry test is `ListEntry` with no recognized
    /// list field, and whose frozen instruction is
    /// unrecognized — cannot delete it as the
    /// preceding list's next entry. The clone holds
    /// the boundary on the engine side, as the frozen
    /// check in [`DocumentView::is_generated_entry`]
    /// holds it on the bridge side.
    fn freeze_generated_except(&mut self, prefix: &str, except: Option<usize>) {
        use wordcraft_engine::doc::InlineObject;
        for index in 0..self.session.doc.body.len() {
            let Ok(para) = self
                .session
                .doc
                .para_mut(StoryRef::Body, &wordcraft_engine::doc::Path::top(index))
            else {
                continue;
            };
            let mut changed = false;
            for object in &mut para.objects {
                let InlineObject::Field { instr, .. } = object else {
                    continue;
                };
                if except == Some(index) {
                    if let Some(rest) = instr.strip_prefix(prefix) {
                        *instr = rest.to_string();
                        changed = true;
                    }
                } else if Self::is_generated_instr(instr) {
                    *instr = format!("{prefix}{instr}");
                    changed = true;
                }
            }
            if changed {
                para.touch();
            }
        }
        self.session.touch();
    }

    /// Unfreeze every generated list exactly as it
    /// stood before
    /// [`DocumentView::freeze_generated_except`]:
    /// every prefixed instruction restored.
    fn unfreeze_generated(&mut self, prefix: &str) {
        use wordcraft_engine::doc::InlineObject;
        for index in 0..self.session.doc.body.len() {
            let Ok(para) = self
                .session
                .doc
                .para_mut(StoryRef::Body, &wordcraft_engine::doc::Path::top(index))
            else {
                continue;
            };
            let mut changed = false;
            for object in &mut para.objects {
                if let InlineObject::Field { instr, .. } = object
                    && let Some(rest) = instr.strip_prefix(prefix)
                {
                    *instr = rest.to_string();
                    changed = true;
                }
            }
            if changed {
                para.touch();
            }
        }
        self.session.touch();
    }

    /// Restyle every main-text paragraph wearing
    /// `from` to `to`, and nothing else. The fixpoint
    /// renames `ListEntry` to its temporary clone and
    /// back with this: one identity for every
    /// paragraph that stood in the entry style —
    /// entries, carriers styled as entries, and the
    /// user's own `ListEntry` paragraphs bounding
    /// them — so same-style adjacency in a pass
    /// layout is exactly the adjacency of the
    /// restored document.
    fn restyle_main_text(&mut self, from: &str, to: &str) {
        for index in 0..self.session.doc.body.len() {
            let Ok(para) = self
                .session
                .doc
                .para_mut(StoryRef::Body, &wordcraft_engine::doc::Path::top(index))
            else {
                continue;
            };
            if para.props.style.as_deref() == Some(from) {
                para.props.style = Some(to.to_string());
                para.touch();
            }
        }
        self.session.touch();
    }

    /// Rebuild every generated list until its page
    /// numbers are the pages its marks and captions
    /// stand on in the rebuilt document (Dot PR #44
    /// P2, both rounds). The engine reads a list's
    /// page numbers from a layout with that list's own
    /// entries removed, so a table inserted or grown
    /// above a mark lists the page the mark stood on
    /// before the entries pushed it on — repeating the
    /// engine update alone recomputes from that same
    /// entry-less layout and never converges on the
    /// true page. Correcting only the table of
    /// authorities is not enough either: a corrected
    /// entry in any list can wrap to another line (an
    /// index entry's comma page list gaining a page)
    /// or grow, and push a
    /// figure caption (or an index mark) across a page
    /// boundary, leaving a table of figures or index
    /// held still during the correction listing the
    /// page the caption stood on before the wrap. The
    /// bibliography carries no page numbers, but its
    /// entries stand in the same layout, so it is
    /// rebuilt and verified in the same sequence
    /// rather than assumed unchanged.
    ///
    /// Each pass therefore holds one list's entries in
    /// place as placeholders, with every other list
    /// frozen at the height it currently stands at,
    /// then deletes the placeholders the new entries
    /// stand in front of. The placeholders wear a
    /// temporary clone of the entry style, so the
    /// engine rebuild does not remove them and its
    /// page calculation includes their height — and
    /// so does every other main-text paragraph that
    /// stood in `ListEntry`, for the whole fixpoint:
    /// entries of frozen lists, a carrier styled as
    /// an entry, the user's own `ListEntry`
    /// paragraphs bounding a list. One clone identity
    /// for all of them is what makes a pass layout
    /// the restored document's layout. Layout drops a
    /// contextual-spacing gap only between paragraphs
    /// of the same style, so a placeholder or frozen
    /// carrier wearing its own clone id invented a
    /// gap at every same-style bound — the entry
    /// style's gap, where it carries one with
    /// contextual spacing — laid the marks out below
    /// height the restored document does not have,
    /// and listed a page after the one they stand on,
    /// stably, because every sequence recomputed the
    /// label from the same over-tall layout (Dot PR
    /// #44, 89/100 round). Renaming the whole style
    /// at once keeps every same-style bound
    /// same-style and every other bound different,
    /// exactly as restored; the new entries each pass
    /// writes in `ListEntry` join the clone before
    /// the next pass, and everything still wearing it
    /// is renamed back before this returns. A whole
    /// sequence corrects
    /// each list once in document order, and sequences
    /// repeat while any list's entry texts still
    /// change: the final, unchanged sequence is the
    /// proof, because every label in it was computed
    /// with placeholders and frozen lists at exactly
    /// the heights the document finally stands at. The
    /// sequence bound grows with the list count (a
    /// correction can propagate from list to list
    /// against document order), capped; past it the
    /// insert/update refuses with the caller's snapshot
    /// restored rather than leaving a stale label
    /// standing. Placeholders, frozen instructions,
    /// and the temporary style are all gone before
    /// this returns, and every engine pass joins the
    /// caller's undo step. A frozen carrier styled
    /// `ListEntry` standing immediately after the
    /// corrected list's entries is a boundary on both
    /// sides of the pass, never an entry of that
    /// list (see [`DocumentView::is_generated_entry`]
    /// and [`DocumentView::freeze_generated_except`]).
    fn rebuild_generated_fixpoint(&mut self) -> Result<(), String> {
        use wordcraft_engine::doc::InlineObject;
        if self
            .generated_entry_texts("", "ListEntry")
            .iter()
            .all(|entries| entries.is_empty())
        {
            return Ok(());
        }
        // Temporary names nothing in the document
        // already carries, so cleanup can never take
        // a user's style, field, or paragraph with it.
        let mut frozen_prefix = "_BridgeFrozenList ".to_string();
        let mut n = 0;
        while self.session.doc.body.iter().any(|block| {
            block.as_para().is_some_and(|para| {
                para.objects.iter().any(|object| {
                    matches!(object, InlineObject::Field { instr, .. }
                        if instr.starts_with(&frozen_prefix))
                })
            })
        }) {
            n += 1;
            frozen_prefix = format!("_BridgeFrozenList{n} ");
        }
        let mut placeholder_style = "_BridgeListPlaceholder".to_string();
        let mut n = 0;
        while self.session.doc.styles.get(&placeholder_style).is_some()
            || self.session.doc.body.iter().any(|block| {
                block
                    .as_para()
                    .is_some_and(|para| para.props.style.as_deref() == Some(&placeholder_style))
            })
        {
            n += 1;
            placeholder_style = format!("_BridgeListPlaceholder{n}");
        }
        let Some(entry_style) = self.session.doc.styles.get("ListEntry").cloned() else {
            // Entries stand under a style the document
            // does not define; there is no formatting
            // to clone for placeholders of the same
            // height, so leave the engine's rebuild as
            // it stands rather than guess.
            return Ok(());
        };
        let mut placeholder = entry_style;
        placeholder.id = placeholder_style.clone();
        placeholder.name = placeholder_style.clone();
        placeholder.next = None;
        placeholder.linked = None;
        std::sync::Arc::make_mut(&mut self.session.doc.styles).upsert(placeholder);
        // Every main-text `ListEntry` paragraph wears
        // the clone from here to the rename back
        // below, so style identity — and with it every
        // contextual-spacing bound — is the restored
        // document's in every pass layout.
        self.restyle_main_text("ListEntry", &placeholder_style);
        let lists = self.generated_carriers("").len();
        let max_sequences = (lists + 4).clamp(4, 12);
        let attempt = (|| -> Result<(), String> {
            for _sequence in 0..max_sequences {
                let before = self.generated_entry_texts(&frozen_prefix, &placeholder_style);
                for list in 0..lists {
                    let carriers = self.generated_carriers(&frozen_prefix);
                    let Some(&carrier) = carriers.get(list) else {
                        return Err("the generated-list rebuild lost a list — \
                             nothing was changed"
                            .into());
                    };
                    // Only this list rebuilds in its
                    // pass; the rest stand frozen at
                    // their current height, corrected
                    // lists included, so no pass counts
                    // another list's entries twice or
                    // rebuilds it entry-less again.
                    self.freeze_generated_except(&frozen_prefix, Some(carrier));
                    let is_index = self.session.doc.body[carrier]
                        .as_para()
                        .is_some_and(|para| {
                            para.objects.iter().any(|object| {
                                matches!(object, InlineObject::Field { instr, .. }
                                    if instr.trim_start().starts_with("INDEX"))
                            })
                        });
                    // The entries' tab leader is read by
                    // the engine from the first entry it
                    // is about to remove; placeholders
                    // hide it, and the rebuilt entries
                    // would fall back to a dot leader,
                    // losing a chosen hyphen or
                    // underscore. Capture it and put it
                    // back on the new entries below.
                    let leader = self.session.doc.body[carrier + 1..]
                        .iter()
                        .map_while(|block| {
                            block.as_para().filter(|para| {
                                Self::is_generated_entry(para, &frozen_prefix, &placeholder_style)
                            })
                        })
                        .find_map(|para| {
                            para.props
                                .tabs
                                .as_ref()
                                .and_then(|tabs| tabs.last().map(|tab| tab.leader))
                        });
                    // Hold this list's entries as
                    // placeholders: they already wear
                    // the clone, so holding them is
                    // stripping what the rebuild would
                    // delete with the old entries. The
                    // scan stops at a frozen carrier
                    // styled `ListEntry` standing
                    // immediately after them:
                    // placeholdering it would strip its
                    // frozen field and delete that list
                    // with the placeholders. Their
                    // inline objects go with them: a mark
                    // or bookmark inside an entry is
                    // deleted with the old entries by
                    // the rebuild, and counting it in
                    // this pass would list a mark whose
                    // text no longer stands.
                    let entry_count = self.session.doc.body[carrier + 1..]
                        .iter()
                        .take_while(|block| {
                            block.as_para().is_some_and(|para| {
                                Self::is_generated_entry(para, &frozen_prefix, &placeholder_style)
                            })
                        })
                        .count();
                    let mut placeholder_revs = Vec::with_capacity(entry_count);
                    for index in carrier + 1..=carrier + entry_count {
                        let para = self
                            .session
                            .doc
                            .para_mut(StoryRef::Body, &wordcraft_engine::doc::Path::top(index))
                            .map_err(|e| e.to_string())?;
                        if !is_index {
                            // The rebuilt entries carry no
                            // section break; a placeholder
                            // keeping one would paginate
                            // the pass differently from
                            // the document it stands in
                            // for. An index's last entry
                            // does carry its column
                            // section, which the rebuild
                            // reapplies to the new last
                            // entry, so its placeholders
                            // keep it and the pass lays
                            // the entries out in their
                            // columns.
                            para.section = None;
                        }
                        let offsets: Vec<usize> =
                            para.objects_with_offsets().map(|(off, _)| off).collect();
                        for off in offsets.into_iter().rev() {
                            para.delete(off, off + wordcraft_engine::doc::para::OBJ.len_utf8())
                                .map_err(|e| e.to_string())?;
                        }
                        para.touch();
                        placeholder_revs.push(para.rev);
                    }
                    self.session.touch();
                    self.session.join_next_undo();
                    self.session
                        .run("references.updateAuthorities", &serde_json::json!({}))
                        .map_err(|e| e.to_string())?;
                    // The new entries stand in front of
                    // the placeholders; take the
                    // placeholders out. They are found
                    // by the revision each was left at,
                    // not by the clone style: every
                    // `ListEntry` paragraph in the main
                    // text wears that style now, and a
                    // style scan would take frozen
                    // entries, carriers, and the user's
                    // own paragraphs with the
                    // placeholders. A placeholder the
                    // rebuild moved or rewrote is a
                    // lost list, refused rather than
                    // deleted by guess.
                    let placeholders: Vec<usize> = self
                        .session
                        .doc
                        .body
                        .iter()
                        .enumerate()
                        .filter(|(_, block)| {
                            block
                                .as_para()
                                .is_some_and(|para| placeholder_revs.contains(&para.rev))
                        })
                        .map(|(index, _)| index)
                        .collect();
                    if placeholders.len() != entry_count {
                        return Err("the generated-list rebuild lost a list — \
                             nothing was changed"
                            .into());
                    }
                    for index in placeholders.into_iter().rev() {
                        self.session
                            .doc
                            .remove_block(StoryRef::Body, &wordcraft_engine::doc::Path::top(index))
                            .map_err(|e| e.to_string())?;
                    }
                    self.session.touch();
                    // Put the captured leader back on
                    // the new entries and rename them
                    // into the clone — the engine wrote
                    // them in `ListEntry`, and a later
                    // pass laying them out under that
                    // id beside clone-wearing bounds
                    // would invent the contextual gap
                    // again — then freeze the corrected
                    // list for the rest of the sequence.
                    let carriers = self.generated_carriers(&frozen_prefix);
                    let Some(&carrier) = carriers.get(list) else {
                        return Err("the generated-list rebuild lost a list — \
                             nothing was changed"
                            .into());
                    };
                    let mut index = carrier + 1;
                    while self.session.doc.body.get(index).is_some_and(|block| {
                        block.as_para().is_some_and(|para| {
                            Self::is_generated_entry(para, &frozen_prefix, "ListEntry")
                        })
                    }) {
                        let para = self
                            .session
                            .doc
                            .para_mut(StoryRef::Body, &wordcraft_engine::doc::Path::top(index))
                            .map_err(|e| e.to_string())?;
                        if let Some(leader) = leader
                            && let Some(tab) =
                                para.props.tabs.as_mut().and_then(|tabs| tabs.last_mut())
                        {
                            tab.leader = leader;
                        }
                        para.props.style = Some(placeholder_style.clone());
                        para.touch();
                        index += 1;
                    }
                    self.session.touch();
                    self.freeze_generated_except(&frozen_prefix, None);
                }
                // Unfreeze every list exactly as it
                // stood, then judge stability on all
                // the entry texts the sequence
                // produced, not only the table of
                // authorities'.
                self.unfreeze_generated(&frozen_prefix);
                if self.generated_entry_texts(&frozen_prefix, &placeholder_style) == before {
                    return Ok(());
                }
            }
            Err("the generated-list page numbers did not stabilize — \
                 nothing was changed"
                .into())
        })();
        self.unfreeze_generated(&frozen_prefix);
        // Rename everything still wearing the clone
        // back to the entry style it stood in, then
        // take the clone itself out.
        self.restyle_main_text(&placeholder_style, "ListEntry");
        std::sync::Arc::make_mut(&mut self.session.doc.styles).remove(&placeholder_style);
        self.session.touch();
        attempt
    }

    /// Insert a table of authorities at the caret
    /// (engine `references.tableOfAuthorities`,
    /// batch 27), returning how many already stood —
    /// inserting again adds another, as with the
    /// bibliography, and the heading/status count
    /// them. The engine writes its fixed
    /// "Table of Authorities" heading, so no title is
    /// offered. A selection is never deleted by the
    /// insert: it collapses to its end first, and a
    /// refusal restores it exactly. The caret lands
    /// after the table, at the text the insert split
    /// from, however a list above it grew or shrank
    /// in the rebuild every insert runs (Dot PR #44
    /// P2) — a probe bookmark at the collapsed caret
    /// rides the split paragraph through the rebuild
    /// and is taken out before this returns. Every
    /// generated list's page numbers are rebuilt to
    /// the fixpoint the inserted entries repaginate
    /// to — a corrected entry that wraps can push a
    /// caption or index mark across a page, and those
    /// lists are recomputed on the final layout too,
    /// never left frozen at their pre-wrap labels
    /// (see
    /// [`DocumentView::rebuild_generated_fixpoint`]).
    /// The insert rebuilds every generated list, so
    /// a locked or unreachable one refuses it.
    pub fn insert_authorities(&mut self) -> Result<usize, String> {
        if !self.selection_in_main_text() {
            return Err("insert a table of authorities in the main text — a \
                 list in a table, header, footer, or note cannot be updated"
                .into());
        }
        if let Some(blocker) = self.generated_list_blocker() {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_span_blocker("insert a table of authorities") {
            return Err(blocker);
        }
        let present = self.authorities_state().present;
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let (_, end) = self.session.sel.ordered();
        self.session.sel = Selection::caret(end.clone());
        // A probe in an empty paragraph makes it
        // non-empty, so the engine splits it and
        // leaves the empty head above the heading
        // where an unprobed insert puts the heading
        // in the empty paragraph's place; that head
        // is taken back out below, before any page
        // numbers are settled on the final structure.
        let empty_para = self
            .session
            .doc
            .para(StoryRef::Body, &end.path)
            .is_some_and(|para| para.is_empty());
        // The undo step is taken on the clean document
        // before any probe stands in it, and every
        // engine pass joins it: one undo takes the
        // table back, probe in neither direction.
        self.session.checkpoint("Insert Table of Authorities");
        let attempt = (|| -> Result<(), String> {
            let probes = self.probe_selection(&[(true, end)], false)?;
            self.session.join_next_undo();
            self.session
                .run("references.tableOfAuthorities", &serde_json::json!({}))
                .map_err(|e| e.to_string())?;
            if empty_para {
                // Structural cleanup before labels:
                // the empty head comes out first, then
                // every generated list rebuilds on the
                // structure that will stand, and only
                // then does the fixpoint settle this
                // table's page numbers. Removing the
                // head after the fixpoint left the
                // listed page counting a paragraph the
                // document no longer had — a mark the
                // head had pushed across a page
                // boundary listed the page after the
                // one it stood on (Dot PR #44, second
                // P2 round). The extra rebuild is also
                // what re-settles the other lists,
                // whose labels the insert computed with
                // the head still standing.
                self.remove_authorities_empty_head(&probes);
                self.session.join_next_undo();
                self.session
                    .run("references.updateAuthorities", &serde_json::json!({}))
                    .map_err(|e| e.to_string())?;
            }
            self.rebuild_generated_fixpoint()?;
            self.restore_probed_selection(&probes)?;
            Ok(())
        })();
        if let Err(e) = attempt {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        self.change_target = None;
        self.finish_mutation();
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(present)
    }

    /// Take out the empty paragraph head a probed
    /// insert into an empty paragraph split off above
    /// the new heading (see
    /// [`DocumentView::insert_authorities`]), when it
    /// stands exactly there: probe paragraph, entries
    /// and carrier before it, an empty paragraph with
    /// no objects and no section break before that.
    /// Anything else is left as it stands.
    fn remove_authorities_empty_head(&mut self, probes: &[SelProbe]) {
        let Some(name) = probes.first().and_then(|(_, name, _)| name.as_deref()) else {
            return;
        };
        let Some((_, probe)) = self
            .session
            .doc
            .bookmarks()
            .into_iter()
            .find(|(bookmark, _)| bookmark == name)
        else {
            return;
        };
        if probe.path.depth() != 0 {
            return;
        }
        let mut carrier = probe.path.last();
        while carrier > 0
            && self.session.doc.body[carrier - 1]
                .as_para()
                .is_some_and(|para| para.props.style.as_deref() == Some("ListEntry"))
        {
            carrier -= 1;
        }
        // `carrier` is now the first entry, or the
        // probe paragraph itself with no entries; the
        // heading stands one block before it.
        if carrier < 2 {
            return;
        }
        let heading = carrier - 1;
        let is_table = self.session.doc.body[heading]
            .as_para()
            .is_some_and(|para| {
                para.objects.iter().any(|object| {
                    matches!(object, wordcraft_engine::doc::InlineObject::Field { instr, .. }
                        if instr.trim_start().starts_with("TOA"))
                })
            });
        let empty_head = self.session.doc.body[heading - 1]
            .as_para()
            .is_some_and(|para| {
                para.is_empty() && para.objects.is_empty() && para.section.is_none()
            });
        if is_table && empty_head {
            let _ = self.session.doc.remove_block(
                StoryRef::Body,
                &wordcraft_engine::doc::Path::top(heading - 1),
            );
            self.session.touch();
        }
    }

    /// Rebuild the table of authorities' entries and
    /// page numbers (engine
    /// `references.updateAuthorities`, batch 27),
    /// wherever the caret is — except inside entries
    /// that end the document, where no text after
    /// them stands for the caret to move to and the
    /// update refuses, mutating nothing. With no
    /// table this is `Ok(false)` and changes nothing.
    /// The rebuild covers every generated list, so a
    /// locked or unreachable one refuses and mutates
    /// nothing. The selection stands on the same text
    /// after the rebuild however the entries above it
    /// grew or shrank, backward selections included;
    /// an endpoint inside the entries moves to the
    /// first paragraph after them (the following
    /// table's first cell when a table follows); and
    /// every generated list's page numbers are rebuilt
    /// to the fixpoint the new entries repaginate to,
    /// so an entry that wraps or grows on correction
    /// does not leave the other lists listing
    /// pre-wrap pages (Dot PR #44 P2; see
    /// [`DocumentView::probe_selection`] and
    /// [`DocumentView::rebuild_generated_fixpoint`]).
    pub fn update_authorities(&mut self) -> Result<bool, String> {
        if let Some(blocker) = self.generated_list_blocker() {
            return Err(blocker);
        }
        if self.authorities_state().present == 0 {
            return Ok(false);
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let anchor = self.session.sel.anchor.clone();
        let focus = self.session.sel.focus.clone();
        // One undo step on the clean document; the
        // probes and every rebuild pass join it.
        self.session.checkpoint("Update Table");
        let attempt = (|| -> Result<(), String> {
            let endpoints: Vec<(bool, Pos)> = if anchor == focus {
                vec![(true, anchor)]
            } else {
                vec![(true, anchor), (false, focus)]
            };
            let probes = self.probe_selection(&endpoints, true)?;
            self.session.join_next_undo();
            self.session
                .run("references.updateAuthorities", &serde_json::json!({}))
                .map_err(|e| e.to_string())?;
            self.rebuild_generated_fixpoint()?;
            self.restore_probed_selection(&probes)?;
            Ok(())
        })();
        if let Err(e) = attempt {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        self.change_target = None;
        self.finish_mutation();
        Ok(true)
    }

    // --- Equations (batch 28): the engine's
    // `insert.equation` / `equation.set` /
    // `equation.display` / `equation.number` /
    // `equation.convert`. Linear and LaTeX parsing,
    // build-up, numbering, undo grouping, the
    // protected guard, and `.docx` (OMML) round-trip
    // are the engine's. The panel inserts and replaces
    // whole equations; typing inside one
    // (`equation.edit` / `equation.type`) is not wired
    // yet, so inserts pass `edit: false` and leave the
    // caret after the equation, where ordinary typing
    // continues — never inside a math session the
    // shell cannot paint or drive.

    /// Where the equation at the caret stands, by the
    /// engine's own targeting: the one being edited,
    /// else one the caret stands on or just after,
    /// else a selection holding exactly one. Read
    /// directly, never through a command — a query
    /// command would consume state a later edit is
    /// promised (the engine's `equation::at_caret`
    /// note). Read-only.
    fn equation_at_caret_pos(&self) -> Option<Pos> {
        use wordcraft_engine::doc::InlineObject;
        if let Some(math) = &self.session.math {
            return Some(math.at.clone());
        }
        let focus = &self.session.sel.focus;
        let para = self.session.doc.para_at(focus)?;
        let is_eq = |off: usize| matches!(para.object_at(off), Some(InlineObject::Equation { .. }));
        if is_eq(focus.off) {
            return Some(focus.clone());
        }
        let obj_len = wordcraft_engine::doc::para::OBJ.len_utf8();
        if let Some(before) = focus.off.checked_sub(obj_len)
            && is_eq(before)
        {
            return Some(Pos {
                off: before,
                ..focus.clone()
            });
        }
        let (a, b) = self.session.sel.ordered();
        if a.path == b.path && a.story == b.story && b.off == a.off + obj_len && is_eq(a.off) {
            // The engine checks the path only; a
            // cross-story selection cannot stand, and
            // requiring the story keeps a stale one
            // from naming another story's equation.
            return Some(a);
        }
        None
    }

    /// The equations that stand (see
    /// [`EquationState`]). Read-only.
    pub fn equation_state(&self) -> EquationState {
        use wordcraft_engine::doc::InlineObject;
        let mut total = 0usize;
        let mut display = 0usize;
        for path in self.session.doc.para_paths(StoryRef::Body) {
            let Some(para) = self.session.doc.para(StoryRef::Body, &path) else {
                continue;
            };
            for object in &para.objects {
                if let InlineObject::Equation {
                    display: is_display,
                    ..
                } = object
                {
                    total += 1;
                    if *is_display {
                        display += 1;
                    }
                }
            }
        }
        let at_caret = self
            .equation_at_caret_pos()
            .and_then(|at| self.equation_at(&at));
        EquationState {
            total,
            display,
            at_caret,
        }
    }

    /// The equation standing exactly at `at`, or
    /// `None` when no equation stands there. This is
    /// the read a command validates against: the
    /// at-caret targeting prefers an equation the
    /// caret stands on over one it stands just after,
    /// so validating through it would judge (and
    /// report) the neighbour after an insert instead
    /// of the equation the insert put there.
    fn equation_at(&self, at: &Pos) -> Option<EquationAtCaret> {
        use wordcraft_engine::doc::InlineObject;
        match self
            .session
            .doc
            .para_at(at)
            .and_then(|para| para.object_at(at.off))
        {
            Some(InlineObject::Equation {
                linear,
                display,
                math,
            }) => Some(EquationAtCaret {
                linear: linear.clone(),
                display: *display,
                linear_form: math.linear,
                // The engine's own numbered test
                // (`equation.number`): an equation
                // array with a number mark in a row.
                numbered: matches!(
                    math.nodes.as_slice(),
                    [wordcraft_engine::doc::math::MNode::EqArr { rows }]
                        if rows.iter().any(|row| {
                            wordcraft_engine::doc::math::has_number_mark(row)
                        })
                ),
            }),
            _ => None,
        }
    }

    /// The panel field as an equation input, or why
    /// it refuses before any command runs: empty, over
    /// 500 characters, or carrying a control character
    /// / object mark the one-line field cannot mean.
    /// The trimmed text is what inserts, so leading
    /// and trailing spaces never stand as equation
    /// content the status would not show.
    fn equation_input(input: &str) -> Result<String, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err("type an equation first — for example x=(−b±√(b^2−4ac))/2a".into());
        }
        if trimmed.chars().count() > 500 {
            return Err("an equation here is at most 500 characters".into());
        }
        if trimmed
            .chars()
            .any(|c| c.is_control() || c == wordcraft_engine::doc::para::OBJ)
        {
            return Err("an equation here is one line, without control characters".into());
        }
        Ok(trimmed.to_string())
    }

    /// Run an equation command and read back the
    /// exact equation it acted on — `acted_on`
    /// resolves that node's position after the
    /// command: the node just before the caret for
    /// an insert (`edit: false` leaves the caret
    /// right after the inserted object), the
    /// at-caret position captured before the command
    /// for the rest. Never the at-caret targeting
    /// after the fact, which prefers a neighbour the
    /// caret stands on: a blank-parsing insert just
    /// before a standing equation would pass on the
    /// neighbour's text and stand as an invisible
    /// equation behind a success claim naming the
    /// wrong equation. A result whose linear text is
    /// empty refuses with the exact document and
    /// selection restored, so the selection it
    /// replaced is not lost to it.
    fn equation_command(
        &mut self,
        id: &str,
        params: serde_json::Value,
        acted_on: impl Fn(&Self) -> Option<Pos>,
    ) -> Result<EquationAtCaret, String> {
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        if let Err(e) = self.session.run(id, &params) {
            // A failed mutating command already leaves
            // the document as it was (engine rollback);
            // the snapshot also puts the selection and
            // history back exactly.
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e.to_string());
        }
        match acted_on(self).and_then(|at| self.equation_at(&at)) {
            Some(acted) if !acted.linear.trim().is_empty() => {
                self.change_target = None;
                self.finish_mutation();
                Ok(acted)
            }
            _ => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                Err("that input builds no equation — nothing was inserted".into())
            }
        }
    }

    /// Where the equation an insert just put stands:
    /// immediately before the caret the insert left
    /// (`edit: false`). `None` when the caret does
    /// not stand right after an object position —
    /// then there is no inserted node to validate
    /// and the insert refuses rather than naming a
    /// neighbour.
    fn inserted_equation_pos(&self) -> Option<Pos> {
        let focus = &self.session.sel.focus;
        let obj_len = wordcraft_engine::doc::para::OBJ.len_utf8();
        focus.off.checked_sub(obj_len).map(|off| Pos {
            off,
            ..focus.clone()
        })
    }

    /// Insert an equation at the caret (engine
    /// `insert.equation`, batch 28), replacing the
    /// selection as Word does — the panel says so
    /// while a selection stands, and prefill makes
    /// converting selected text the same action.
    /// `display` is the panel's choice: `None` lets
    /// the engine decide (display on an empty line,
    /// inline in text). The caret lands after the
    /// equation. Undoable; a protected document
    /// refuses through the engine guard, mutating
    /// nothing.
    pub fn insert_equation(
        &mut self,
        input: &str,
        format: EquationFormat,
        display: Option<bool>,
    ) -> Result<EquationAtCaret, String> {
        let input = Self::equation_input(input)?;
        // Inside a generated list's entries the next
        // update deletes the equation with the old
        // entries, and replacing a selection that
        // crosses the list corrupts it — the citation
        // insert's guards, for the same reasons.
        if let Some(blocker) = self.generated_span_blocker("insert an equation") {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_replace_blocker("insert an equation") {
            return Err(blocker);
        }
        let mut params = serde_json::json!({ "edit": false });
        match format {
            EquationFormat::Linear => params["linear"] = serde_json::json!(input),
            EquationFormat::Latex => params["latex"] = serde_json::json!(input),
        }
        if let Some(display) = display {
            params["display"] = serde_json::json!(display);
        }
        self.equation_command("insert.equation", params, |v| v.inserted_equation_pos())
    }

    /// Insert a built-in equation (engine
    /// `insert.equation` `builtin`, batch 28) — only
    /// the ids the panel offers
    /// ([`EQUATION_BUILTINS`]); anything else refuses
    /// before any command runs, selection intact.
    /// Replaces the selection, like
    /// [`DocumentView::insert_equation`].
    pub fn insert_builtin_equation(
        &mut self,
        id: &str,
        display: Option<bool>,
    ) -> Result<EquationAtCaret, String> {
        if !EQUATION_BUILTINS.iter().any(|(known, _)| *known == id) {
            return Err(format!("unknown built-in equation: {id}"));
        }
        if let Some(blocker) = self.generated_span_blocker("insert an equation") {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_replace_blocker("insert an equation") {
            return Err(blocker);
        }
        let mut params = serde_json::json!({ "builtin": id, "edit": false });
        if let Some(display) = display {
            params["display"] = serde_json::json!(display);
        }
        self.equation_command("insert.equation", params, |v| v.inserted_equation_pos())
    }

    /// Replace the equation at the caret with the
    /// field's input (engine `equation.set`, batch
    /// 28), in built-up form. No equation at the
    /// caret refuses, mutating nothing. Undoable;
    /// protected guard applies.
    pub fn replace_equation(
        &mut self,
        input: &str,
        format: EquationFormat,
    ) -> Result<EquationAtCaret, String> {
        let input = Self::equation_input(input)?;
        let Some(at) = self.equation_at_caret_pos() else {
            return Err("no equation at the caret to replace".into());
        };
        let params = match format {
            EquationFormat::Linear => serde_json::json!({ "linear": input }),
            EquationFormat::Latex => serde_json::json!({ "latex": input }),
        };
        self.equation_command("equation.set", params, move |_| Some(at.clone()))
    }

    /// Change the equation at the caret to display or
    /// inline (engine `equation.display`, batch 28),
    /// returning the state as it stands. No equation
    /// at the caret refuses.
    pub fn set_equation_display(&mut self, display: bool) -> Result<EquationAtCaret, String> {
        let Some(at) = self.equation_at_caret_pos() else {
            return Err("no equation at the caret".into());
        };
        self.equation_command(
            "equation.display",
            serde_json::json!({ "value": display }),
            move |_| Some(at.clone()),
        )
    }

    /// Add or remove the automatic equation number
    /// (engine `equation.number`, batch 28); adding
    /// forces display, as Word's does. No equation at
    /// the caret refuses.
    pub fn set_equation_numbered(&mut self, numbered: bool) -> Result<EquationAtCaret, String> {
        let Some(at) = self.equation_at_caret_pos() else {
            return Err("no equation at the caret".into());
        };
        self.equation_command(
            "equation.number",
            serde_json::json!({ "value": numbered }),
            move |_| Some(at.clone()),
        )
    }

    /// Convert the equation at the caret between
    /// built-up and linear form (engine
    /// `equation.convert`, batch 28). `format` is the
    /// panel's input format: the engine reads and
    /// writes the linear form in it, so it is set
    /// first (`equation.inputFormat`, a session-only
    /// choice no document carries). No equation at
    /// the caret refuses before either command runs.
    pub fn convert_equation(
        &mut self,
        linear_form: bool,
        format: EquationFormat,
    ) -> Result<EquationAtCaret, String> {
        let Some(at) = self.equation_at_caret_pos() else {
            return Err("no equation at the caret".into());
        };
        self.run(
            "equation.inputFormat",
            serde_json::json!({ "format": format.name() }),
        )?;
        self.equation_command(
            "equation.convert",
            serde_json::json!({ "to": if linear_form { "linear" } else { "professional" } }),
            move |_| Some(at.clone()),
        )
    }

    // --- Mail merge (batch 29): the engine's
    // `mailings.start` / `mailings.recipients` /
    // `mailings.insertField` / `mailings.addressBlock`
    // / `mailings.greetingLine` / `mailings.rules` /
    // `mailings.preview` and record navigation /
    // `mailings.findRecipient` / `mailings.finish`.
    // Recipient parsing (CSV/TSV/text and
    // spreadsheets), field placeholder and preview
    // results, address/greeting composition, rule
    // evaluation, and the merged document are the
    // engine's. The recipient list, kind, and preview
    // record live in the engine session, not the
    // document — reopening the template starts with
    // none of them, and the panel says so. Finish
    // writes the merged document to a `.docx` file the
    // user picks: this shell holds one document, so
    // finishing into a new open document would hide
    // the template, and the template file itself is
    // refused as the target.

    /// The field name a `MERGEFIELD` instruction
    /// names, by the engine's own parse: the type
    /// ignores case and ends at whitespace or a quote
    /// (so `MERGEFIELDX` is another field and
    /// `MERGEFIELD"City"` names City), and the name
    /// is the first field word, quoted names keeping
    /// their spaces and backslash escapes. `None`
    /// for any other field; `Some("")` for a
    /// `MERGEFIELD` naming nothing, as the engine
    /// collects it.
    fn mergefield_name(instr: &str) -> Option<String> {
        let t = instr.trim();
        let end = t
            .find(|c: char| c.is_whitespace() || c == '"')
            .unwrap_or(t.len());
        let (kind, rest) = t.split_at_checked(end)?;
        if !kind.eq_ignore_ascii_case("MERGEFIELD") {
            return None;
        }
        // The first field word of `rest`, as the
        // engine's `field_words` reads it.
        let mut chars = rest.chars().peekable();
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let mut name = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' if chars.peek().is_some() => name.extend(chars.next()),
                    c => name.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || (c == '"' && !name.is_empty()) {
                    break;
                }
                name.push(c);
                chars.next();
            }
        }
        Some(name)
    }

    /// The recipient column a rule tests, by the
    /// engine's own parse (its `rule_field` /
    /// `condition`): the `MERGEFIELD` name in the
    /// first nested `{ … }` of an `IF` / `NEXTIF` /
    /// `SKIPIF`. An `IF` on any other field is not
    /// mail merge's to claim, so it names no column
    /// here. A `NEXTIF` / `SKIPIF` naming no merge
    /// field still evaluates in the engine — against
    /// the empty column name — so it stands as
    /// `Some("")`, unknown unless the list really
    /// has an empty header, exactly as a nameless
    /// `MERGEFIELD` does. Collecting these beside the
    /// direct `MERGEFIELD` names is what lets
    /// check-errors and Finish refuse a rule whose
    /// column the list cannot fill, instead of the
    /// engine silently comparing against empty and
    /// skipping, advancing, or branching wrong
    /// (Dot PR #46 P2).
    fn rule_field(instr: &str) -> Option<String> {
        let keyword = instr
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let nested = instr
            .split_once('{')
            .and_then(|(_, rest)| rest.split('}').next());
        match keyword.as_str() {
            "IF" => nested.and_then(Self::mergefield_name),
            "NEXTIF" | "SKIPIF" => Some(nested.and_then(Self::mergefield_name).unwrap_or_default()),
            _ => None,
        }
    }

    /// Whether an instruction is a merge field the
    /// engine resolves (its `placeholder` test): a
    /// `MERGEFIELD`, address block, greeting line,
    /// `NEXT` / `NEXTIF` / `SKIPIF` / `MERGEREC`, or
    /// an `IF` testing a merge field. An `IF` on any
    /// other field is not mail merge's to claim.
    fn is_merge_field(instr: &str) -> bool {
        if Self::mergefield_name(instr).is_some() {
            return true;
        }
        let keyword = instr
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        match keyword.as_str() {
            "ADDRESSBLOCK" | "GREETINGLINE" | "NEXT" | "NEXTIF" | "SKIPIF" | "MERGEREC" => true,
            "IF" => Self::rule_field(instr).is_some(),
            _ => false,
        }
    }

    /// The recipient column a merge field reads, by
    /// the engine's match: an exact name ignoring
    /// case, else underscores for spaces only when
    /// exactly one header matches that way — an
    /// ambiguous underscore name fills nothing, and
    /// check-errors must say so rather than guess.
    fn merge_field_column(headers: &[String], field: &str) -> Option<usize> {
        headers
            .iter()
            .position(|header| header.eq_ignore_ascii_case(field))
            .or_else(|| {
                let normalize = |byte: u8| {
                    if byte == b' ' {
                        b'_'
                    } else {
                        byte.to_ascii_lowercase()
                    }
                };
                let mut matches = headers.iter().enumerate().filter(|(_, header)| {
                    header
                        .bytes()
                        .map(normalize)
                        .eq(field.bytes().map(normalize))
                });
                let (index, _) = matches.next()?;
                matches.next().is_none().then_some(index)
            })
    }

    /// The mail merge that stands (see
    /// [`MailMergeState`]). Read-only: the session's
    /// merge state and the document's fields, never a
    /// command — a pure command would still record
    /// itself as the last command.
    pub fn mail_merge_state(&self) -> MailMergeState {
        use wordcraft_engine::doc::{InlineObject, PartKind};
        let merge = &self.session.merge;
        let mut doc_fields: Vec<String> = Vec::new();
        let mut has_merge_fields = false;
        let stories = std::iter::once(StoryRef::Body).chain(
            self.session
                .doc
                .parts
                .iter()
                .filter(|(_, part)| matches!(part.kind, PartKind::Header | PartKind::Footer))
                .map(|(id, _)| StoryRef::Part(*id)),
        );
        for story in stories {
            for path in self.session.doc.para_paths(story) {
                let Some(para) = self.session.doc.para(story, &path) else {
                    continue;
                };
                for object in &para.objects {
                    let InlineObject::Field { instr, .. } = object else {
                        continue;
                    };
                    if Self::is_merge_field(instr) {
                        has_merge_fields = true;
                    }
                    // Direct fields and the column each
                    // IF / NEXTIF / SKIPIF rule tests:
                    // both read the recipient list, so
                    // both stand in the heading, in
                    // check-errors, and in Finish's
                    // unknown-field refusal.
                    if let Some(name) =
                        Self::mergefield_name(instr).or_else(|| Self::rule_field(instr))
                        && !doc_fields.contains(&name)
                    {
                        doc_fields.push(name);
                    }
                }
            }
        }
        let unknown_fields = doc_fields
            .iter()
            .filter(|field| Self::merge_field_column(&merge.headers, field).is_none())
            .cloned()
            .collect();
        MailMergeState {
            kind: MailMergeKind::from_name(&merge.kind),
            fields: merge.headers.clone(),
            records: merge.rows.len(),
            source_records: merge.source.len(),
            preview: merge.preview && !merge.rows.is_empty(),
            record: if merge.rows.is_empty() {
                0
            } else {
                merge.record.min(merge.rows.len() - 1) + 1
            },
            doc_fields,
            unknown_fields,
            has_merge_fields,
        }
    }

    /// Start mail merge as `kind` (engine
    /// `mailings.start`, batch 29): a session choice,
    /// no document change, so no revision moves. The
    /// kind read back is what stands claimed.
    pub fn set_mail_merge_kind(&mut self, kind: MailMergeKind) -> Result<MailMergeKind, String> {
        self.session
            .run(
                "mailings.start",
                &serde_json::json!({ "kind": kind.name() }),
            )
            .map_err(|e| e.to_string())?;
        self.mail_merge_state()
            .kind
            .ok_or_else(|| "the mail merge kind did not stand".to_string())
    }

    /// Select recipients from a file (engine
    /// `mailings.recipients`, batch 29): CSV/TSV/text
    /// or a spreadsheet workbook, the engine's own
    /// parsing and limits. `sheet` names the workbook
    /// sheet after a [`MailMergeRecipients::ChooseSheet`]
    /// answer. A loaded list rewrites the merge
    /// fields' shown results (preview values or
    /// placeholders), so the content revision moves
    /// with it; a choose-sheet answer loads nothing
    /// and moves nothing. In a protected document the
    /// list still loads — session state — and the
    /// shown results stay as they were, as the engine
    /// leaves them; preview then refuses there. A
    /// non-UTF-8 path refuses before any command
    /// runs: the engine command takes a JSON string,
    /// and a lossy conversion would collapse distinct
    /// paths onto one replacement-character path,
    /// which could load a different list than the one
    /// picked (Dot PR #46 P1, as picture insert).
    pub fn load_mail_merge_recipients(
        &mut self,
        path: &Path,
        sheet: Option<&str>,
    ) -> Result<MailMergeRecipients, String> {
        let Some(path_str) = path.to_str() else {
            return Err(format!(
                "recipients file {} has a non-UTF-8 path and cannot be loaded — \
                 rename it and try again",
                path.display()
            ));
        };
        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(
            extension.as_str(),
            "csv" | "tsv" | "txt" | "xlsx" | "xlsm" | "xls" | "ods"
        ) {
            return Err(format!(
                "{}: recipients come from a .csv, .tsv, .txt, .xlsx, .xlsm, .xls, or .ods file",
                path.display()
            ));
        }
        let mut params = serde_json::json!({ "path": path_str });
        if let Some(sheet) = sheet {
            params["sheet"] = serde_json::json!(sheet);
        }
        self.mail_merge_recipients(params)
    }

    /// Select recipients from CSV text (engine
    /// `mailings.recipients` `csv`, batch 29): the
    /// screenshot fixture's list, and any caller that
    /// already holds the text. Same shown-results
    /// revision rule as the file form.
    pub fn load_mail_merge_csv(&mut self, csv: &str) -> Result<MailMergeRecipients, String> {
        self.mail_merge_recipients(serde_json::json!({ "csv": csv }))
    }

    fn mail_merge_recipients(
        &mut self,
        params: serde_json::Value,
    ) -> Result<MailMergeRecipients, String> {
        let out = self
            .session
            .run("mailings.recipients", &params)
            .map_err(|e| e.to_string())?;
        if out.get("chooseSheet").and_then(serde_json::Value::as_bool) == Some(true) {
            let sheets = out
                .get("sheets")
                .and_then(serde_json::Value::as_array)
                .map(|sheets| {
                    sheets
                        .iter()
                        .filter_map(|sheet| sheet.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            return Ok(MailMergeRecipients::ChooseSheet(sheets));
        }
        // The shown merge-field results are document
        // content the load may have rewritten: layout
        // and revision-keyed state must describe them.
        // The generation moves first, so the preview
        // noted at this position names the new list:
        // a preview restored across this reload is
        // re-shown from it instead of resurrecting
        // the old list's values (Dot PR #46).
        self.merge_recipients_generation += 1;
        self.change_target = None;
        self.finish_mutation();
        let state = self.mail_merge_state();
        Ok(MailMergeRecipients::Loaded {
            fields: state.fields,
            records: state.records,
            sheet: out
                .get("sheet")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
        })
    }

    /// Insert a merge field at the caret (engine
    /// `insertField` / `addressBlock` / `greetingLine`
    /// / `rules`, batch 29), replacing the selection
    /// as Word does. The field object the insert put
    /// there is read back and checked against what
    /// was asked — a neighbouring field the caret
    /// lands beside never passes for it — and a
    /// mismatch restores the exact document and
    /// selection. Inside a generated list's entries,
    /// or a selection crossing one, refuses: the next
    /// update would delete the field with the old
    /// entries. Undoable; a protected document
    /// refuses through the engine guard.
    fn insert_merge_field_command(
        &mut self,
        id: &str,
        params: serde_json::Value,
        what: &str,
        stands: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        if let Some(blocker) = self.generated_span_blocker(what) {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_replace_blocker(what) {
            return Err(blocker);
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        if let Err(e) = self.session.run(id, &params) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e.to_string());
        }
        // The inserted field stands immediately before
        // the caret the insert left.
        use wordcraft_engine::doc::InlineObject;
        let focus = self.session.sel.focus.clone();
        let inserted = focus
            .off
            .checked_sub(wordcraft_engine::doc::para::OBJ.len_utf8())
            .and_then(|off| {
                self.session
                    .doc
                    .para(focus.story, &focus.path)
                    .and_then(|para| para.object_at(off))
            });
        match inserted {
            Some(InlineObject::Field { instr, result, .. }) if stands(instr) => {
                let shown = result.clone();
                self.change_target = None;
                self.finish_mutation();
                Ok(shown)
            }
            _ => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                Err("that merge field did not stand — nothing was inserted".into())
            }
        }
    }

    /// Insert `MERGEFIELD field` at the caret (batch
    /// 29), returning what it shows: the current
    /// record's value while previewing, `«field»`
    /// otherwise — read back from the inserted field,
    /// not assumed. The name is trimmed; empty, over
    /// 200 characters, or carrying a control
    /// character refuses before any command runs,
    /// selection intact. A name the recipient list
    /// cannot fill still inserts (check-errors names
    /// it); the shell says so in its status.
    pub fn insert_merge_field(&mut self, field: &str) -> Result<String, String> {
        let field = field.trim();
        if field.is_empty() {
            return Err("type a merge field name first — for example Name".into());
        }
        if field.chars().count() > 200 {
            return Err("a merge field name here is at most 200 characters".into());
        }
        if field
            .chars()
            .any(|c| c.is_control() || c == wordcraft_engine::doc::para::OBJ)
        {
            return Err("a merge field name is one line, without control characters".into());
        }
        let field = field.to_string();
        self.insert_merge_field_command(
            "mailings.insertField",
            serde_json::json!({ "field": field }),
            "insert a merge field",
            |instr| Self::mergefield_name(instr).as_deref() == Some(field.as_str()),
        )
    }

    /// Insert the address block at the caret (engine
    /// `mailings.addressBlock`, batch 29), returning
    /// what it shows for the current record or its
    /// placeholder.
    pub fn insert_address_block(&mut self) -> Result<String, String> {
        self.insert_merge_field_command(
            "mailings.addressBlock",
            serde_json::json!({}),
            "insert an address block",
            |instr| {
                instr
                    .split_whitespace()
                    .next()
                    .is_some_and(|keyword| keyword.eq_ignore_ascii_case("ADDRESSBLOCK"))
            },
        )
    }

    /// Insert the greeting line at the caret (engine
    /// `mailings.greetingLine`, batch 29), returning
    /// what it shows.
    pub fn insert_greeting_line(&mut self) -> Result<String, String> {
        self.insert_merge_field_command(
            "mailings.greetingLine",
            serde_json::json!({}),
            "insert a greeting line",
            |instr| {
                instr
                    .split_whitespace()
                    .next()
                    .is_some_and(|keyword| keyword.eq_ignore_ascii_case("GREETINGLINE"))
            },
        )
    }

    /// Insert a rule at the caret (engine
    /// `mailings.rules`, batch 29): `NEXT` moves the
    /// fields after it to the next record, `MERGEREC`
    /// shows the record number. Returning what it
    /// shows (empty for `NEXT` outside preview).
    pub fn insert_merge_rule(&mut self, rule: MailMergeRule) -> Result<String, String> {
        self.insert_merge_field_command(
            "mailings.rules",
            serde_json::json!({ "rule": rule.name() }),
            "insert a mail merge rule",
            |instr| {
                instr
                    .split_whitespace()
                    .next()
                    .is_some_and(|keyword| keyword.eq_ignore_ascii_case(rule.name()))
            },
        )
    }

    /// Preview Results on or off (engine
    /// `mailings.preview`, batch 29): the merge
    /// fields show the current record's values, or
    /// their `«Field»` placeholders again. This
    /// rewrites field results in the document, so it
    /// is an edit the engine checkpoints — undo
    /// steps back through it and restores the
    /// preview record standing then (Dot PR #46),
    /// and a protected document refuses it. No
    /// recipients refuses before any command runs.
    pub fn set_mail_merge_preview(&mut self, preview: bool) -> Result<MailMergeState, String> {
        if self.session.merge.rows.is_empty() {
            return Err("select recipients first — there is no record to preview".into());
        }
        self.run("mailings.preview", serde_json::json!({ "value": preview }))?;
        Ok(self.mail_merge_state())
    }

    /// Show record `record` (1-based) in Preview
    /// Results (engine `mailings.goToRecord`, batch
    /// 29), clamped to the list as the engine clamps
    /// it; the state read back names the record that
    /// stands, never the one asked for past an end.
    pub fn go_to_mail_merge_record(&mut self, record: usize) -> Result<MailMergeState, String> {
        if self.session.merge.rows.is_empty() {
            return Err("select recipients first — there is no record to show".into());
        }
        self.run(
            "mailings.goToRecord",
            serde_json::json!({ "record": record.max(1) }),
        )?;
        Ok(self.mail_merge_state())
    }

    /// Find the first recipient whose record contains
    /// `text` (engine `mailings.findRecipient`, batch
    /// 29) and preview it. No match refuses with the
    /// record and preview as they were.
    pub fn find_mail_merge_recipient(&mut self, text: &str) -> Result<MailMergeState, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("type text to find in a recipient record first".into());
        }
        if text.chars().count() > 200
            || text
                .chars()
                .any(|c| c.is_control() || c == wordcraft_engine::doc::para::OBJ)
        {
            return Err("find text here is one line of at most 200 characters".into());
        }
        if self.session.merge.rows.is_empty() {
            return Err("select recipients first — there is no record to find".into());
        }
        self.run(
            "mailings.findRecipient",
            serde_json::json!({ "text": text }),
        )?;
        Ok(self.mail_merge_state())
    }

    /// Finish & Merge to a `.docx` file (engine
    /// `mailings.finish` with a path, batch 29): one
    /// merged copy per record — page breaks between
    /// letters, none in a directory — or only the
    /// previewed record when `current_only`. Returns
    /// how many records merged; a `SKIPIF` that drops
    /// every record returns 0 and the file holds the
    /// empty merged document, which the shell must
    /// say plainly. The template document, its path,
    /// and its selection stand exactly as they were.
    ///
    /// Refuses before writing anything: no kind
    /// started, a kind this frontend does not finish
    /// (e-mail, envelopes, labels, normal), no
    /// recipients, no merge field in the document, a
    /// column the recipient list cannot fill — a
    /// direct field or the column an `IF` / `NEXTIF`
    /// / `SKIPIF` rule tests (named — finishing would
    /// blank it, or compare it against empty,
    /// silently) — a non-UTF-8 target path (the
    /// engine command takes a JSON string, and a
    /// lossy conversion could write a different file
    /// than the one picked, Dot PR #46 P1), a target
    /// that is not `.docx`, and the template's own
    /// file as the target. A protected document
    /// refuses through the engine guard.
    pub fn finish_mail_merge(&mut self, path: &Path, current_only: bool) -> Result<usize, String> {
        let state = self.mail_merge_state();
        match state.kind {
            Some(MailMergeKind::Letters | MailMergeKind::Directory) => {}
            Some(kind) => {
                return Err(format!(
                    "this is a {} merge — finishing it is not wired here; \
                     choose Letters or Directory to finish to a file",
                    kind.label()
                ));
            }
            None => {
                return Err("start mail merge first — choose Letters or Directory".into());
            }
        }
        if state.records == 0 {
            return Err("select recipients first — there are no records to merge".into());
        }
        if !state.has_merge_fields {
            return Err("no merge fields in the document — insert one before finishing".into());
        }
        if !state.unknown_fields.is_empty() {
            return Err(format!(
                "merge field{} {} not in the recipient list — fix the field or the list before finishing",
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
            ));
        }
        let Some(path_str) = path.to_str() else {
            return Err(format!(
                "merged document {} has a non-UTF-8 path and cannot be written — \
                 choose a different file name and try again",
                path.display()
            ));
        };
        if path
            .extension()
            .is_none_or(|e| !e.to_string_lossy().eq_ignore_ascii_case("docx"))
        {
            return Err(format!(
                "{}: the merged document is written as .docx",
                path.display()
            ));
        }
        if let Some(template) = &self.path {
            let same = template == path
                || matches!(
                    (template.canonicalize(), path.canonicalize()),
                    (Ok(a), Ok(b)) if a == b
                );
            if same {
                return Err("that is this document's own file — the merged document \
                     needs a different file, so the template stands"
                    .into());
            }
        }
        let out = self
            .session
            .run(
                "mailings.finish",
                &serde_json::json!({
                    "path": path_str,
                    "records": if current_only { "current" } else { "all" },
                }),
            )
            .map_err(|e| e.to_string())?;
        let records = out
            .get("records")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| "the merge did not report its record count".to_string())?;
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => Ok(records as usize),
            _ => Err(format!(
                "the merged document was not written to {}",
                path.display()
            )),
        }
    }

    // --- Bibliography and citations (batch 26): the
    // engine's `references.sources` /
    // `references.citation` / `references.citationStyle`
    // / `references.bibliography`. Source storage,
    // auto-tags, citation and entry rendering in the
    // twelve styles, bibliography order, undo grouping,
    // the protected guard, and `.docx` round-trip are
    // the engine's.
    //
    // The engine refreshes unevenly, so the bridge
    // chains the refresh a success claim needs and
    // refuses upfront what a refresh would rewrite
    // dishonestly: editing a source and changing style
    // refresh every citation and rebuild every
    // generated list in the engine itself; adding or
    // removing a source refreshes nothing, yet a
    // standing bibliography lists every source while
    // nothing is cited, so those chain a refresh then;
    // inserting a citation renumbers numbered citations
    // but does not rebuild a standing bibliography, so
    // that chains too; inserting a bibliography does
    // not refresh citation numbers, so it chains as
    // well. A refresh rewrites a locked `CITATION`
    // result and a locked generated list despite their
    // locks, and leaves an unreachable list stale, so
    // any action that would refresh refuses while one
    // stands — an action that refreshes nothing (adding
    // a source beside a cited bibliography, citing in
    // an author-date style with no bibliography) still
    // works beside them.

    /// The tag a `CITATION` field instruction cites, by
    /// the engine refresh's own parse: the first word
    /// `CITATION`, the second the tag.
    fn citation_tag(instr: &str) -> Option<&str> {
        let mut words = instr.split_whitespace();
        if words.next()? != "CITATION" {
            return None;
        }
        words.next()
    }

    /// The result text of the `CITATION tag` field
    /// standing immediately before `caret`, if one
    /// does — the field a cite just inserted, read
    /// back at the caret it left. Read-only.
    fn citation_result_before(&self, caret: &Pos, tag: &str) -> Option<String> {
        use wordcraft_engine::doc::InlineObject;
        self.session
            .doc
            .para(caret.story, &caret.path)
            .and_then(|para| {
                para.objects_with_offsets()
                    .filter_map(|(off, object)| match object {
                        InlineObject::Field { instr, result, .. }
                            if Self::citation_tag(instr) == Some(tag)
                                && off + wordcraft_engine::doc::para::OBJ.len_utf8()
                                    == caret.off =>
                        {
                            Some(result.clone())
                        }
                        _ => None,
                    })
                    .next()
            })
    }

    /// `CITATION` fields in the body by tag, and how
    /// many of them are locked — the fields the engine
    /// refresh collects and rewrites. Citations in
    /// headers, footers, and notes are neither, so they
    /// count for neither. Read-only.
    fn body_citations(&self) -> (std::collections::HashMap<String, usize>, usize) {
        use wordcraft_engine::doc::InlineObject;
        let mut by_tag: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut locked = 0usize;
        for path in self.session.doc.para_paths(StoryRef::Body) {
            let Some(para) = self.session.doc.para(StoryRef::Body, &path) else {
                continue;
            };
            for object in &para.objects {
                if let InlineObject::Field {
                    instr,
                    locked: field_locked,
                    ..
                } = object
                    && let Some(tag) = Self::citation_tag(instr)
                {
                    *by_tag.entry(tag.to_string()).or_insert(0) += 1;
                    if *field_locked {
                        locked += 1;
                    }
                }
            }
        }
        (by_tag, locked)
    }

    /// The reason an action that refreshes citations
    /// and rebuilds every generated list must refuse,
    /// if any: a locked or unreachable generated list
    /// (see [`DocumentView::generated_list_blocker`]),
    /// or a locked citation whose result the refresh
    /// would rewrite despite its lock.
    fn citation_refresh_blocker(&self) -> Option<String> {
        if let Some(blocker) = self.generated_list_blocker() {
            return Some(blocker);
        }
        let (_, locked) = self.body_citations();
        (locked > 0).then(|| {
            "a citation in the body is locked — unlock it before this, so its \
             result is not rewritten"
                .into()
        })
    }

    /// Run engine commands as one undo step with
    /// bookkeeping once, on the final state. A failure
    /// leaves the partial commands applied — the caller
    /// restores its snapshot (see
    /// [`DocumentView::run_joined`]).
    fn run_commands(
        &mut self,
        commands: &[(&str, serde_json::Value)],
    ) -> Result<Vec<serde_json::Value>, String> {
        let mut out = Vec::new();
        for (index, (id, params)) in commands.iter().enumerate() {
            if index > 0 {
                self.session.join_next_undo();
            }
            out.push(self.session.run(id, params).map_err(|e| e.to_string())?);
        }
        self.change_target = None;
        self.finish_mutation();
        Ok(out)
    }

    /// [`DocumentView::run_commands`] with the exact
    /// document and selection restored on any refusal.
    fn run_joined(
        &mut self,
        commands: &[(&str, serde_json::Value)],
    ) -> Result<Vec<serde_json::Value>, String> {
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        match self.run_commands(commands) {
            Ok(out) => Ok(out),
            Err(e) => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                Err(e)
            }
        }
    }

    /// The bibliography, sources, and citation style
    /// the document holds (see [`BibliographyState`]).
    /// Read-only: no dirty flag, no revision bump.
    pub fn bibliography_state(&self) -> BibliographyState {
        let scan = self.generated_scan();
        let (citations, locked_citations) = self.body_citations();
        let sources = self
            .session
            .doc
            .sources
            .iter()
            .map(|source| SourceEntry {
                tag: source.tag.clone(),
                kind: source.kind.clone(),
                author: source.author.clone(),
                corporate: source.corporate.clone(),
                title: source.title.clone(),
                year: source.year.clone(),
                publisher: source.publisher.clone(),
                city: source.city.clone(),
                journal: source.journal.clone(),
                volume: source.volume.clone(),
                pages: source.pages.clone(),
                url: source.url.clone(),
                editor: source.editor.clone(),
                edition: source.edition.clone(),
                issue: source.issue.clone(),
                month: source.month.clone(),
                day: source.day.clone(),
                accessed: source.accessed.clone(),
                doi: source.doi.clone(),
                citations: citations.get(&source.tag).copied().unwrap_or(0),
            })
            .collect();
        BibliographyState {
            present: scan.bibliography,
            unreachable: scan.unreachable,
            locked: scan.locked,
            style: CitationStyle::from_name(&self.session.bib_style).unwrap_or_default(),
            sources,
            locked_citations,
        }
    }

    /// One source field the panel may save: trimmed at
    /// the ends, at most 2,000 characters, no control
    /// characters an entry paragraph would carry
    /// invisibly. Refused here rather than silently
    /// rewritten, so what the panel showed is what
    /// lands.
    fn source_field(value: &str, what: &str) -> Result<String, String> {
        let text = value.trim();
        if text.chars().count() > 2_000 || text.chars().any(|c| c.is_control()) {
            return Err(format!(
                "source {what} must be at most 2,000 characters without control characters"
            ));
        }
        Ok(text.to_string())
    }

    /// Add a source, or edit the one its tag names
    /// (engine `references.sources`, batch 26),
    /// returning the tag it stands under — the engine's
    /// auto-tag for a new source with no tag typed.
    /// Saving a source exactly as it stands is an exact
    /// no-op. A tag two imported sources share refuses:
    /// the engine edit would replace only the first,
    /// behind a claim about the row that was picked. A
    /// tag with leading or trailing spaces refuses
    /// before anything mutates: trimming it would change
    /// its identity, so editing an imported ` Smith `
    /// would overwrite the different source standing
    /// under `Smith` (Dot PR #43 P2). Fields an edit
    /// leaves exactly as they stand — the ones the form
    /// does not show above all — are saved back
    /// verbatim, never trimmed or revalidated into a
    /// silent change or a refusal the panel cannot fix;
    /// only fields the caller actually changed, and a
    /// new source's fields, are normalized. An
    /// edit refreshes citations and every generated
    /// list in the engine, and an add beside a
    /// bibliography that lists every source (nothing
    /// cited yet) chains that refresh, so both refuse
    /// beside a locked or unreachable list or a locked
    /// citation; an add that changes no list does not.
    /// A source with no author, corporate author, or
    /// title refuses instead of standing as an empty
    /// entry, as do a tag — or a type the caller picked
    /// or typed — with whitespace, quotes, or
    /// backslashes the field instruction could not
    /// carry back.
    pub fn save_source(&mut self, options: &SourceOptions) -> Result<String, String> {
        let standing: Vec<SourceEntry> = self
            .bibliography_state()
            .sources
            .into_iter()
            .filter(|entry| !options.tag.is_empty() && entry.tag == options.tag)
            .collect();
        if standing.len() > 1 {
            return Err(format!(
                "two sources share the tag `{}` — remove the duplicate before editing it",
                options.tag
            ));
        }
        if let Some(entry) = standing.first()
            && entry.options() == *options
        {
            return Ok(entry.tag.clone());
        }
        // The tag is the source's identity and the engine
        // matches it exactly, so a tag normalization would
        // change — leading or trailing spaces trimmed —
        // must refuse here, before any command runs:
        // saving ` Smith ` trimmed would edit (or add
        // over) the different source `Smith`, and saving
        // a spaces-only tag trimmed to empty would add a
        // new auto-tagged source beside the one picked.
        if options.tag.trim() != options.tag {
            return Err(format!(
                "source tag has leading or trailing spaces — saving it trimmed \
                 as `{}` would act on a different source; fix the tag before \
                 editing it",
                options.tag.trim()
            ));
        }
        // A field the edit leaves exactly as it stands is
        // saved back verbatim: the form does not show the
        // hidden fields, so trimming a padded city or DOI
        // — or refusing an imported kind with spaces, an
        // over-long accessed date, a control character —
        // would silently rewrite or block an edit over a
        // field the panel never offered. Only a field the
        // caller changed (or a new source's) normalizes.
        let entry = standing.first();
        let field = |value: &str, what: &str, standing: Option<&str>| {
            if standing == Some(value) {
                Ok(value.to_string())
            } else {
                Self::source_field(value, what)
            }
        };
        let mut normalized = SourceOptions {
            tag: field(&options.tag, "tag", entry.map(|e| e.tag.as_str()))?,
            kind: field(&options.kind, "type", entry.map(|e| e.kind.as_str()))?,
            author: field(&options.author, "author", entry.map(|e| e.author.as_str()))?,
            corporate: field(
                &options.corporate,
                "corporate author",
                entry.map(|e| e.corporate.as_str()),
            )?,
            title: field(&options.title, "title", entry.map(|e| e.title.as_str()))?,
            year: field(&options.year, "year", entry.map(|e| e.year.as_str()))?,
            publisher: field(
                &options.publisher,
                "publisher",
                entry.map(|e| e.publisher.as_str()),
            )?,
            city: field(&options.city, "city", entry.map(|e| e.city.as_str()))?,
            journal: field(
                &options.journal,
                "journal",
                entry.map(|e| e.journal.as_str()),
            )?,
            volume: field(&options.volume, "volume", entry.map(|e| e.volume.as_str()))?,
            pages: field(&options.pages, "pages", entry.map(|e| e.pages.as_str()))?,
            url: field(&options.url, "URL", entry.map(|e| e.url.as_str()))?,
            editor: field(&options.editor, "editor", entry.map(|e| e.editor.as_str()))?,
            edition: field(
                &options.edition,
                "edition",
                entry.map(|e| e.edition.as_str()),
            )?,
            issue: field(&options.issue, "issue", entry.map(|e| e.issue.as_str()))?,
            month: field(&options.month, "month", entry.map(|e| e.month.as_str()))?,
            day: field(&options.day, "day", entry.map(|e| e.day.as_str()))?,
            accessed: field(
                &options.accessed,
                "date accessed",
                entry.map(|e| e.accessed.as_str()),
            )?,
            doi: field(&options.doi, "DOI", entry.map(|e| e.doi.as_str()))?,
        };
        if normalized.tag.chars().count() > 40
            || normalized
                .tag
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\\'))
        {
            return Err("source tag must be at most 40 characters without spaces, \
                 quotes, or backslashes"
                .into());
        }
        // An imported kind the edit did not change stands
        // verbatim, spaces and all — the panel offers no
        // way to fix it, and the engine stores it as it
        // stands. A kind the caller picked or typed is
        // validated, and an empty one is saved as `book`,
        // which is how the engine already renders it.
        let kind_unchanged = entry.is_some_and(|e| e.kind == options.kind);
        if normalized.kind.is_empty() && !kind_unchanged {
            normalized.kind = "book".to_string();
        }
        if !kind_unchanged
            && (normalized.kind.chars().count() > 40
                || normalized
                    .kind
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '"' | '\\')))
        {
            return Err("source type must be at most 40 characters without spaces, \
                 quotes, or backslashes"
                .into());
        }
        // Emptiness is judged trimmed even for a verbatim
        // field: a spaces-only corporate author the edit
        // preserved does not make an authorless,
        // titleless source a real entry.
        if normalized.author.trim().is_empty()
            && normalized.corporate.trim().is_empty()
            && normalized.title.trim().is_empty()
        {
            return Err("type a source author or title first".into());
        }
        if let Some(entry) = standing.first()
            && entry.options() == normalized
        {
            return Ok(entry.tag.clone());
        }
        let edit = !standing.is_empty();
        let (citations, _) = self.body_citations();
        let refresh = edit
            || (self.generated_scan().bibliography > 0 && citations.values().sum::<usize>() == 0);
        if refresh && let Some(blocker) = self.citation_refresh_blocker() {
            return Err(blocker);
        }
        let before: Vec<String> = self
            .session
            .doc
            .sources
            .iter()
            .map(|s| s.tag.clone())
            .collect();
        let source = serde_json::json!({
            "tag": normalized.tag,
            "kind": normalized.kind,
            "author": normalized.author,
            "corporate": normalized.corporate,
            "title": normalized.title,
            "year": normalized.year,
            "publisher": normalized.publisher,
            "city": normalized.city,
            "journal": normalized.journal,
            "volume": normalized.volume,
            "pages": normalized.pages,
            "url": normalized.url,
            "editor": normalized.editor,
            "edition": normalized.edition,
            "issue": normalized.issue,
            "month": normalized.month,
            "day": normalized.day,
            "accessed": normalized.accessed,
            "doi": normalized.doi,
        });
        let mut commands = vec![("references.sources", serde_json::json!({ "add": source }))];
        if refresh && !edit {
            // The add itself refreshes nothing; the
            // standing bibliography lists every source
            // while nothing is cited, so it rebuilds in
            // the same undo step. An edit already
            // refreshed inside the engine command.
            let style = self.bibliography_state().style;
            commands.push((
                "references.citationStyle",
                serde_json::json!({ "style": style.name() }),
            ));
        }
        self.run_joined(&commands)?;
        if !normalized.tag.is_empty() {
            return Ok(normalized.tag);
        }
        // The engine appended the new source under its
        // auto-tag; read that tag back, never guess it.
        self.session
            .doc
            .sources
            .iter()
            .map(|s| s.tag.clone())
            .find(|tag| !before.contains(tag))
            .or_else(|| self.session.doc.sources.last().map(|s| s.tag.clone()))
            .ok_or_else(|| "the source was not added".to_string())
    }

    /// Remove every source standing under `tag`
    /// (engine `references.sources`, batch 26),
    /// returning how many went — zero, changing
    /// nothing, when none stands. A cited source
    /// refuses: its `CITATION` fields would keep a
    /// stale result pointing at a source that no longer
    /// stands, so delete the citations first. Beside a
    /// bibliography that lists every source (nothing
    /// cited yet) the removal chains the rebuild that
    /// drops its entry, with the same locked and
    /// unreachable refusals as an add.
    pub fn remove_source(&mut self, tag: &str) -> Result<usize, String> {
        let standing = self
            .session
            .doc
            .sources
            .iter()
            .filter(|source| source.tag == tag)
            .count();
        if standing == 0 {
            return Ok(0);
        }
        let (citations, _) = self.body_citations();
        let cited = citations.get(tag).copied().unwrap_or(0);
        if cited > 0 {
            return Err(format!(
                "source `{tag}` is cited {cited} time{} in the body — delete \
                 those citations before removing it",
                if cited == 1 { "" } else { "s" }
            ));
        }
        let refresh =
            self.generated_scan().bibliography > 0 && citations.values().sum::<usize>() == 0;
        if refresh && let Some(blocker) = self.citation_refresh_blocker() {
            return Err(blocker);
        }
        let mut commands = vec![("references.sources", serde_json::json!({ "remove": tag }))];
        if refresh {
            let style = self.bibliography_state().style;
            commands.push((
                "references.citationStyle",
                serde_json::json!({ "style": style.name() }),
            ));
        }
        self.run_joined(&commands)?;
        Ok(standing)
    }

    /// Insert a citation to `tag` at the caret (engine
    /// `references.citation`, batch 26), returning the
    /// citation text as it stands. As in Word the
    /// selection is replaced by the citation; a refusal
    /// restores it exactly. A caret in a header, footer,
    /// or note refuses — the engine collects and
    /// refreshes body citations only, so one there
    /// would never be listed or renumbered — as do a
    /// caret inside a generated list's entries, a
    /// selection crossing into, out of, or over one
    /// (replacing it would delete part of the list with
    /// the selected text), a tag
    /// no source stands under or two share, a tag the
    /// field instruction could not carry back, and
    /// pages with quotes, backslashes, or control
    /// characters its `\p` parse would mangle. Beside a
    /// standing bibliography the insert chains the
    /// refresh that lists and renumbers it, refusing
    /// beside a locked or unreachable list or locked
    /// citation; in a numbered style with no
    /// bibliography the engine renumbers the other
    /// citations itself, so a locked citation refuses
    /// there too. The caret lands right after the new
    /// field even when the chained refresh grows or
    /// shrinks a bibliography above it and shifts its
    /// block.
    pub fn insert_citation(&mut self, tag: &str, pages: &str) -> Result<String, String> {
        let standing = self
            .session
            .doc
            .sources
            .iter()
            .filter(|source| source.tag == tag)
            .count();
        if standing == 0 {
            return Err(format!("no source `{tag}` to cite"));
        }
        if standing > 1 {
            return Err(format!(
                "two sources share the tag `{tag}` — remove the duplicate before citing it"
            ));
        }
        if tag
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err(format!(
                "source tag `{tag}` has spaces or quotes a citation field cannot carry"
            ));
        }
        let pages = pages.trim();
        if pages.chars().count() > 40
            || pages
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            return Err(
                "citation pages must be at most 40 characters without quotes, \
                 backslashes, or control characters"
                    .into(),
            );
        }
        if self.session.sel.anchor.story != StoryRef::Body
            || self.session.sel.focus.story != StoryRef::Body
        {
            return Err(
                "insert a citation in the body text — citations in headers, \
                 footers, and notes are not collected into the bibliography"
                    .into(),
            );
        }
        if let Some(blocker) = self.generated_span_blocker("insert a citation") {
            return Err(blocker);
        }
        // The citation replaces the selection, so the
        // whole selection — not only its end — must stand
        // outside every generated list: one crossing a
        // wrapped range's field end would delete the
        // marker with the selected text (Dot PR #43 P2).
        if let Some(blocker) = self.generated_replace_blocker("insert a citation") {
            return Err(blocker);
        }
        let state = self.bibliography_state();
        if state.present > 0 {
            if let Some(blocker) = self.citation_refresh_blocker() {
                return Err(blocker);
            }
        } else if state.style.numbered() && state.locked_citations > 0 {
            return Err("a citation in the body is locked — unlock it before this, \
                 so its result is not rewritten"
                .into());
        }
        let mut params = serde_json::json!({ "tag": tag });
        if !pages.is_empty() {
            params["pages"] = serde_json::json!(pages);
        }
        // The chained refresh rebuilds every generated
        // list, and a bibliography standing above the
        // caret can gain or lose entry blocks there —
        // or a wrapped range above convert — shifting
        // the new citation's block while the engine
        // leaves the selection on its stale path, so
        // typing next would land in an entry or another
        // paragraph (Dot PR #43 P2). The new field has
        // no identity of its own and an identical
        // citation may stand elsewhere (or inside the
        // old entries the rebuild deletes), so a probe
        // bookmark with a name no bookmark in the body
        // carries marks the caret right after the field
        // before the refresh; after it, the probe's
        // position is where the field now stands, the
        // probe comes back out, and the caret is
        // restored there. The probe never reaches a
        // save or an undo step: it is removed before
        // this returns, and a refusal from either
        // command restores the exact document and
        // selection from the snapshot, as `run_joined`
        // would. The two commands still land as one
        // undo step.
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let attempt = (|| -> Result<String, String> {
            self.session
                .run("references.citation", &params)
                .map_err(|e| e.to_string())?;
            use wordcraft_engine::doc::InlineObject;
            let caret = self.session.sel.focus.clone();
            let mut inserted = self.citation_result_before(&caret, tag);
            if state.present > 0 {
                let taken: HashSet<String> = self
                    .session
                    .doc
                    .bookmarks()
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect();
                let mut probe = "_BridgeCiteProbe".to_string();
                let mut n = 0;
                while taken.contains(&probe) {
                    n += 1;
                    probe = format!("_BridgeCiteProbe{n}");
                }
                self.session
                    .doc
                    .insert_object(
                        &caret,
                        InlineObject::BookmarkStart {
                            name: probe.clone(),
                        },
                        &wordcraft_engine::doc::props::CharProps::default(),
                    )
                    .map_err(|e| e.to_string())?;
                self.session.join_next_undo();
                self.session
                    .run(
                        "references.citationStyle",
                        &serde_json::json!({ "style": state.style.name() }),
                    )
                    .map_err(|e| e.to_string())?;
                let Some((_, found)) = self
                    .session
                    .doc
                    .bookmarks()
                    .into_iter()
                    .find(|(name, _)| name == &probe)
                else {
                    return Err("the bibliography refresh lost the new citation — \
                         nothing was changed"
                        .into());
                };
                let para = self
                    .session
                    .doc
                    .para_mut(found.story, &found.path)
                    .map_err(|e| e.to_string())?;
                para.delete(
                    found.off,
                    found.off + wordcraft_engine::doc::para::OBJ.len_utf8(),
                )
                .map_err(|e| e.to_string())?;
                self.session.sel = Selection::caret(found.clone());
                // The refresh may have renumbered the
                // field; the status is its text as it
                // now stands.
                if let Some(result) = self.citation_result_before(&found, tag) {
                    inserted = Some(result);
                }
            }
            Ok(inserted.unwrap_or_else(|| tag.to_string()))
        })();
        match attempt {
            Ok(inserted) => {
                self.change_target = None;
                self.finish_mutation();
                Ok(inserted)
            }
            Err(e) => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                Err(e)
            }
        }
    }

    /// Give the document a citation style (engine
    /// `references.citationStyle`, batch 26), returning
    /// whether anything changed: the style already in
    /// effect and recorded in the document is an exact
    /// no-op, while the same style unrecorded (or left
    /// unrecorded by an undo) is recorded and the
    /// citations refreshed. The engine refresh rewrites
    /// every citation and rebuilds every generated
    /// list, so a locked or unreachable list or a
    /// locked citation refuses and mutates nothing.
    pub fn set_citation_style(&mut self, style: CitationStyle) -> Result<bool, String> {
        if self.bibliography_state().style == style
            && self.session.doc.settings.bib_style.as_deref() == Some(style.name())
        {
            return Ok(false);
        }
        if let Some(blocker) = self.citation_refresh_blocker() {
            return Err(blocker);
        }
        self.run_joined(&[(
            "references.citationStyle",
            serde_json::json!({ "style": style.name() }),
        )])?;
        Ok(true)
    }

    /// Insert a bibliography at the caret (engine
    /// `references.bibliography`, batch 26), returning
    /// how many already stood — inserting again adds
    /// another, as Word does, and the heading counts
    /// them. An empty `title` takes the style's default
    /// heading; a typed title is trimmed and refuses
    /// control characters or over 200 characters. The
    /// selection is never deleted: it collapses to its
    /// end first, and a refusal restores it exactly. A
    /// caret outside the main text or inside a
    /// generated list's entries refuses, as does a
    /// locked or unreachable list or locked citation —
    /// the insert rebuilds every generated list and
    /// chains the citation refresh its numbers need.
    /// With no sources yet the bibliography stands
    /// empty under its heading, and the status says so.
    pub fn insert_bibliography(&mut self, title: &str) -> Result<usize, String> {
        let title = title.trim();
        if title.chars().count() > 200 || title.chars().any(|c| c.is_control()) {
            return Err(
                "bibliography title must be at most 200 characters without control characters"
                    .into(),
            );
        }
        if !self.selection_in_main_text() {
            return Err("insert a bibliography in the main text — a list in a \
                 table, header, footer, or note cannot be updated"
                .into());
        }
        if let Some(blocker) = self.citation_refresh_blocker() {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_span_blocker("insert a bibliography") {
            return Err(blocker);
        }
        let state = self.bibliography_state();
        let present = state.present;
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let (_, end) = self.session.sel.ordered();
        self.session.sel = Selection::caret(end);
        let mut params = serde_json::json!({});
        if !title.is_empty() {
            params["title"] = serde_json::json!(title);
        }
        let commands = [
            ("references.bibliography", params),
            (
                "references.citationStyle",
                serde_json::json!({ "style": state.style.name() }),
            ),
        ];
        if let Err(e) = self.run_commands(&commands) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(present)
    }

    /// Rebuild the bibliography's entries and refresh
    /// the citations (batch 26), wherever the caret is,
    /// through the engine's citation-style refresh in
    /// the style already in effect — the one engine
    /// path that does both, so entry numbers and
    /// in-text numbers cannot drift apart. With no
    /// bibliography this is `Ok(false)` and changes
    /// nothing. The refresh rebuilds every generated
    /// list, so a locked or unreachable one, or a
    /// locked citation, refuses and mutates nothing.
    pub fn update_bibliography(&mut self) -> Result<bool, String> {
        if let Some(blocker) = self.citation_refresh_blocker() {
            return Err(blocker);
        }
        let state = self.bibliography_state();
        if state.present == 0 {
            return Ok(false);
        }
        self.run_joined(&[(
            "references.citationStyle",
            serde_json::json!({ "style": state.style.name() }),
        )])?;
        Ok(true)
    }

    /// A `TOC` field instruction that is a table of
    /// contents, not a table of figures (`TOC \c`/`\a`).
    /// Parsed by the engine's own `FieldCode`, never a
    /// bridge reimplementation (Dot PR #40 round 4 P2):
    /// a quoted argument stays whole there, so a style
    /// name in `\t "Appendix \c Style,1"` is not a
    /// `\c` switch — a whitespace split read it as one,
    /// the bridge then claimed a different table (or
    /// none) than the engine's update/remove acted on,
    /// and shared-paragraph preservation split the
    /// wrong table while the engine deleted the first
    /// one's shared text. Identity with the engine is
    /// by construction now: same parser, same verdict,
    /// quoted and escaped arguments included.
    fn is_toc_instr(instr: &str) -> bool {
        let field = wordcraft_engine::cmd::references::FieldCode::parse(instr);
        field.name == "TOC" && !field.is_table_of_figures()
    }

    fn lock_non_pageref_fields(doc: &mut wordcraft_engine::doc::Document) {
        use wordcraft_engine::doc::InlineObject;
        let stories: Vec<StoryRef> = std::iter::once(StoryRef::Body)
            .chain(doc.parts.keys().map(|k| StoryRef::Part(*k)))
            .collect();
        for story in stories {
            for path in doc.para_paths(story) {
                let Ok(para) = doc.para_mut(story, &path) else {
                    continue;
                };
                for object in &mut para.objects {
                    if let InlineObject::Field {
                        instr,
                        locked,
                        form,
                        ..
                    } = object
                    {
                        let name = wordcraft_engine::cmd::references::FieldCode::parse(instr).name;
                        if name != "PAGEREF" && name != "TOC" && !*locked {
                            *locked = true;
                            form.push_str("\u{1}wc-lock");
                        }
                    }
                }
            }
        }
    }

    fn unlock_non_pageref_fields(doc: &mut wordcraft_engine::doc::Document) {
        use wordcraft_engine::doc::InlineObject;
        let stories: Vec<StoryRef> = std::iter::once(StoryRef::Body)
            .chain(doc.parts.keys().map(|k| StoryRef::Part(*k)))
            .collect();
        for story in stories {
            for path in doc.para_paths(story) {
                let Ok(para) = doc.para_mut(story, &path) else {
                    continue;
                };
                for object in &mut para.objects {
                    if let InlineObject::Field { locked, form, .. } = object
                        && let Some(stripped) =
                            form.strip_suffix("\u{1}wc-lock").map(str::to_string)
                    {
                        *form = stripped;
                        *locked = false;
                    }
                }
            }
        }
    }

    /// Whether the body holds the engine's own table of
    /// contents: a top-level `TOC` field paragraph (not
    /// a table of figures), the shape the engine's
    /// `references.removeToc` removes directly.
    fn has_engine_toc(&self) -> bool {
        use wordcraft_engine::doc::InlineObject;
        self.session.doc.body.iter().any(|block| {
            block.as_para().is_some_and(|para| {
                para.objects.iter().any(|object| {
                    matches!(object, InlineObject::Field { instr, .. } if Self::is_toc_instr(instr))
                })
            })
        })
    }

    /// How many imported top-level TOC range fields the
    /// body holds: an unlocked `FieldStart`…`FieldEnd`
    /// TOC an update would convert to the engine's
    /// table (a locked, nested, in-table, or
    /// table-of-figures range is not one — the engine
    /// would not convert it either).
    fn imported_toc_ranges(&self) -> usize {
        self.session
            .doc
            .field_ranges(StoryRef::Body)
            .iter()
            .filter(|range| {
                range.depth == 0
                    && !range.locked
                    && range.start.path.depth() == 0
                    && range.end.path.depth() == 0
                    && Self::is_toc_instr(&range.instr)
            })
            .count()
    }

    /// Split the body paragraph at `at`, keeping the
    /// selection on the same text: a position in a later
    /// paragraph shifts one block down, one at or after
    /// the split (after it, unless `at_boundary_moves`)
    /// lands in the new paragraph. Only the shared-TOC
    /// preservation below splits paragraphs this way.
    fn split_toc_paragraph(&mut self, at: &Pos, at_boundary_moves: bool) -> Result<(), String> {
        self.session
            .doc
            .split_paragraph(at)
            .map_err(|e| e.to_string())?;
        for pos in [&mut self.session.sel.anchor, &mut self.session.sel.focus] {
            if pos.story != StoryRef::Body || pos.path.depth() != 0 {
                continue;
            }
            let block = pos.path.last();
            if block > at.path.last() {
                pos.path = pos.path.with_last(block + 1);
            } else if block == at.path.last()
                && (pos.off > at.off || (at_boundary_moves && pos.off == at.off))
            {
                pos.path = pos.path.with_last(block + 1);
                pos.off -= at.off;
            }
        }
        Ok(())
    }

    /// Real content in a slice of a paragraph: text, or
    /// an object that is not a zero-width marker
    /// (bookmark/content-control marks around a TOC
    /// field, as Word writes, are the table's own shape
    /// and never count as shared text).
    fn toc_para_shares(
        para: Option<&wordcraft_engine::doc::Paragraph>,
        slice: std::ops::Range<usize>,
    ) -> bool {
        let obj = wordcraft_engine::doc::para::OBJ;
        para.is_some_and(|para| {
            para.text
                .get(slice.clone())
                .is_some_and(|text| text.chars().any(|c| c != obj))
                || para
                    .objects_with_offsets()
                    .any(|(off, object)| slice.contains(&off) && !object.is_marker())
        })
    }

    /// Whether body block `block` has the table's own
    /// title directly above it: a `TOCHeading`
    /// paragraph of its own (no section break, no TOC
    /// field), which the engine's remove/replace takes
    /// with the table only while it stays adjacent.
    fn toc_title_above(&self, block: usize) -> bool {
        use wordcraft_engine::doc::InlineObject;
        block.checked_sub(1).is_some_and(|above| {
            self.session
                .doc
                .body
                .get(above)
                .and_then(|b| b.as_para())
                .is_some_and(|para| {
                    para.props.style.as_deref() == Some("TOCHeading")
                        && para.section.is_none()
                        && !para.objects.iter().any(|object| {
                            matches!(object, InlineObject::Field { instr, .. } if Self::is_toc_instr(instr))
                        })
                })
        })
    }

    /// Restyle a split-off shared paragraph Normal when
    /// its TOC style would still claim it for the
    /// table: an entry style the next update would
    /// rebuild away, or (for a prefix) the title style
    /// a remove would take as the title. A suffix
    /// keeping `TOCHeading` is claimed by neither, so
    /// its style is left as imported.
    fn restyle_shared_toc_text(&mut self, block: usize, prefix: bool) {
        let path = wordcraft_engine::doc::Path::top(block);
        if let Ok(para) = self.session.doc.para_mut(StoryRef::Body, &path)
            && para
                .props
                .style
                .as_deref()
                .is_some_and(|style| style.starts_with("TOC") && (prefix || style != "TOCHeading"))
        {
            para.props.style = Some("Normal".into());
            para.touch();
        }
    }

    /// Preserve text sharing a paragraph with the table
    /// of contents the engine is about to act on (Dot
    /// PR #40 rounds 2–3 P2). Two shapes share:
    ///
    /// - An imported TOC range field: content before
    ///   the `FieldStart` in its paragraph, or after
    ///   the `FieldEnd` in its paragraph, is not part
    ///   of the table, but the engine's conversion
    ///   folds the prefix into the title paragraph and
    ///   leaves the suffix styled as an entry — a later
    ///   Remove (or the convert-then-remove Remove
    ///   does itself) would delete both with the
    ///   table. Update, replace, and remove all
    ///   convert, so all three preserve first.
    /// - The engine's own inline `Field` TOC: its
    ///   paragraph is the title paragraph, so text
    ///   before the field in a `TOCHeading` paragraph
    ///   is the title and goes with the table, but a
    ///   prefix in any other style, and any suffix
    ///   after the field, is shared text the engine's
    ///   remove/replace would delete with the whole
    ///   paragraph. An update deletes no paragraph, so
    ///   it needs no split and leaves the text where
    ///   it stands.
    ///
    /// Shared text is split into its own paragraph
    /// first (see [`Self::restyle_shared_toc_text`]);
    /// its text, runs, and objects are untouched. An
    /// inline suffix's paragraph moves to just after
    /// the entry run, so it cannot break the run the
    /// engine removes or replaces and orphan the old
    /// entries below it.
    /// Where a split cannot keep the document's shape,
    /// the action refuses before anything mutates and
    /// the status says to move the text out first:
    ///
    /// - A shared prefix under the table's own title
    ///   paragraph: splitting it between title and
    ///   table would orphan the title on remove (or
    ///   duplicate it on replace), which only takes
    ///   the title while it stays adjacent — and a
    ///   range update's split would strand it the
    ///   same way for the next remove. (An inline
    ///   update splits nothing, so it still runs.)
    /// - A section-break carrier: a suffix sharing the
    ///   inline field's carrier paragraph would take
    ///   the break with it, moving the rebuilt entries
    ///   into the section before it on replace (a
    ///   remove deletes the entries, so it preserves
    ///   exactly, break after the suffix). A prefix
    ///   sharing a range's carrier first paragraph
    ///   would move the break onto the converted
    ///   table on update/replace, unless a suffix in
    ///   the same paragraph takes the break instead;
    ///   a remove preserves, handing the break back
    ///   to the prefix paragraph when the range spans
    ///   paragraphs (the conversion would otherwise
    ///   absorb it), and leaving the engine's emptied
    ///   carrier when it does not.
    ///
    /// - A second table of contents inside the first
    ///   one's span: an inline field in its entry run,
    ///   a TOC range overlapping its paragraph or
    ///   entries, or another TOC nested in (or crossing)
    ///   an imported range's result. The engine deletes
    ///   that span whole on update/replace/remove, so
    ///   acting would destroy the second table while
    ///   claiming to act on the first; which table the
    ///   user meant is uncertain, so every action
    ///   refuses and mutates nothing. Two separate
    ///   tables are not this: the engine acts on the
    ///   first (its inline field before any range, as
    ///   here), the second stands untouched, and a
    ///   later action reaches it. A second field
    ///   sharing the target's own paragraph, or a range
    ///   wholly in its shared prefix/suffix, is split
    ///   off and preserved like the text around it on
    ///   remove/replace. On update a second inline
    ///   field sharing the carrier paragraph refuses
    ///   instead (Dot PR #40 rounds 5–6 P2): the
    ///   engine's regenerate clears the cached result
    ///   of *every* TOC field in that paragraph before
    ///   its layout passes, so updating in place would
    ///   destroy the other tables' caches and write
    ///   page numbers computed from the cleared state
    ///   — a long cache that pushes a heading over a
    ///   page boundary would leave the entry reading
    ///   the wrong page. The refusal mutates nothing;
    ///   moving the other table out of the paragraph
    ///   lets the update run.
    ///
    /// Returns whether anything was split. The caller
    /// snapshots first and restores on any refusal, so
    /// a refused update/replace/remove mutates
    /// nothing; `checkpoint` is the undo label to open
    /// before splitting (`None` when the caller
    /// already checkpointed), and the caller joins the
    /// engine command into that step, so one undo
    /// brings the shared paragraph back exactly.
    fn preserve_shared_toc_text(
        &mut self,
        checkpoint: Option<&str>,
        action: TocAction,
    ) -> Result<bool, String> {
        use wordcraft_engine::doc::InlineObject;
        let obj = wordcraft_engine::doc::para::OBJ;
        // The table the engine acts on: its own inline
        // field first (a range beside it is not
        // converted), else the first convertible range.
        // Each shape resolves to the split points and
        // the refusal checks below; `start`/`end` are
        // the field's own positions (the inline field
        // is both), `carrier` whether the paragraph a
        // split would move a section break off ends a
        // section, `same_para` whether prefix and
        // suffix share one paragraph, `overlap` whether
        // a second table stands inside this one's span
        // (see above).
        let (start, end, prefix, suffix, carrier, same_para, inline, overlap) =
            if let Some((block, off, style, carrier)) =
                self.session.doc.body.iter().enumerate().find_map(|(block, b)| {
                    let para = b.as_para()?;
                    let (off, _) = para.objects_with_offsets().find(|(_, object)| {
                        matches!(object, InlineObject::Field { instr, .. } if Self::is_toc_instr(instr))
                    })?;
                    Some((
                        block,
                        off,
                        para.props.style.clone(),
                        para.section.is_some(),
                    ))
                })
            {
                let para = self.session.doc.body[block].as_para();
                let prefix = style.as_deref() != Some("TOCHeading")
                    && Self::toc_para_shares(para, 0..off);
                let suffix_at = off + obj.len_utf8();
                let suffix = Self::toc_para_shares(
                    para,
                    suffix_at..para.map_or(suffix_at, |p| p.len()),
                );
                let pos = Pos {
                    story: StoryRef::Body,
                    path: wordcraft_engine::doc::Path::top(block),
                    off,
                };
                // The entry run the engine deletes or
                // rebuilds whole, and any second table
                // inside it or overlapping this
                // paragraph (a range wholly in the
                // shared prefix/suffix splits off with
                // the text and is preserved, not overlap).
                let mut run_end = block;
                while self
                    .session
                    .doc
                    .body
                    .get(run_end + 1)
                    .and_then(|b| b.as_para())
                    .is_some_and(|para| {
                        para.props.style.as_deref().is_some_and(|style| {
                            style.starts_with("TOC") && style != "TOCHeading"
                        })
                    })
                {
                    run_end += 1;
                }
                let doc = &self.session.doc;
                let overlap = doc.body[block + 1..=run_end]
                    .iter()
                    .filter_map(|b| b.as_para())
                    .any(|para| {
                        para.objects.iter().any(|object| {
                            matches!(object, InlineObject::Field { instr, .. } if Self::is_toc_instr(instr))
                        })
                    })
                    || doc.field_ranges(StoryRef::Body).iter().any(|range| {
                        if !Self::is_toc_instr(&range.instr) {
                            return false;
                        }
                        let wholly_shared = range.start.path.depth() == 0
                            && range.end.path.depth() == 0
                            && range.start.path.last() == block
                            && range.end.path.last() == block
                            && (range.end.off < off || range.start.off > off);
                        let first = range.start.path.0.first().copied().unwrap_or(0) as usize;
                        let last = range.end.path.0.first().copied().unwrap_or(0) as usize;
                        !wholly_shared && first <= run_end && last >= block
                    });
                (pos.clone(), pos, prefix, suffix, carrier, true, true, overlap)
            } else if let Some(range) = self
                .session
                .doc
                .field_ranges(StoryRef::Body)
                .into_iter()
                .find(|range| {
                    range.depth == 0
                        && !range.locked
                        && range.start.path.depth() == 0
                        && range.end.path.depth() == 0
                        && Self::is_toc_instr(&range.instr)
                })
            {
                let doc = &self.session.doc;
                let prefix =
                    Self::toc_para_shares(doc.para_at(&range.start), 0..range.start.off);
                let suffix_at = range.end.off + obj.len_utf8();
                let suffix = Self::toc_para_shares(
                    doc.para_at(&range.end),
                    suffix_at..doc.para_at(&range.end).map_or(suffix_at, |p| p.len()),
                );
                let carrier = doc
                    .para_at(&range.start)
                    .is_some_and(|para| para.section.is_some());
                let same_para = range.start.path == range.end.path;
                // Another table inside the result the
                // conversion deletes whole: a nested or
                // crossing TOC range, or an inline TOC
                // field between the markers (in a table
                // cell, say; a top-level one would have
                // been the target above). One wholly in
                // the shared prefix/suffix splits off
                // with the text and is preserved.
                let overlap = doc.field_ranges(StoryRef::Body).iter().any(|other| {
                    Self::is_toc_instr(&other.instr)
                        && (other.start != range.start || other.end != range.end)
                        && other.end >= range.start
                        && other.start <= range.end
                }) || doc.para_paths(StoryRef::Body).iter().any(|path| {
                    doc.para(StoryRef::Body, path).is_some_and(|para| {
                        para.objects_with_offsets().any(|(off, object)| {
                            matches!(object, InlineObject::Field { instr, .. } if Self::is_toc_instr(instr))
                                && Pos {
                                    story: StoryRef::Body,
                                    path: path.clone(),
                                    off,
                                } >= range.start
                                && Pos {
                                    story: StoryRef::Body,
                                    path: path.clone(),
                                    off,
                                } <= range.end
                        })
                    })
                });
                (
                    range.start,
                    range.end,
                    prefix,
                    suffix,
                    carrier,
                    same_para,
                    false,
                    overlap,
                )
            } else {
                return Ok(false);
            };
        if overlap {
            return Err(
                "another table of contents stands inside this one's entries — \
                 move it out of the table first"
                    .into(),
            );
        }
        if inline && action == TocAction::Update {
            // A second inline table sharing the carrier
            // paragraph refuses (see above): the engine
            // would clear its cache before computing
            // page numbers. Checked before anything
            // mutates, so the refusal is exact.
            let shared_carrier = self
                .session
                .doc
                .body
                .get(start.path.last())
                .and_then(|b| b.as_para())
                .is_some_and(|para| {
                    para.objects
                        .iter()
                        .filter(|object| {
                            matches!(object, InlineObject::Field { instr, .. } if Self::is_toc_instr(instr))
                        })
                        .count()
                        > 1
                });
            if shared_carrier {
                return Err("another table of contents shares this one's paragraph — \
                     move it out of the paragraph first"
                    .into());
            }
            // An update deletes no paragraph, so shared
            // text in the inline field's paragraph is
            // left where it stands (see above).
            return Ok(false);
        }
        if !prefix && !suffix {
            return Ok(false);
        }
        if prefix && self.toc_title_above(start.path.last()) {
            return Err(
                "text shares the table of contents paragraph below its title — \
                 move that text out of the paragraph first"
                    .into(),
            );
        }
        // Section-break carrier checks (see above): a
        // split that would move the break relative to
        // the rebuilt entries refuses; a remove, which
        // deletes the entries, preserves instead.
        let carrier_refuses = if inline {
            suffix && carrier && action == TocAction::Replace
        } else {
            prefix && carrier && action != TocAction::Remove && !(same_para && suffix)
        };
        if carrier_refuses {
            return Err(
                "text shares the table of contents paragraph that ends a section — \
                 move that text out of the paragraph first"
                    .into(),
            );
        }
        if let Some(label) = checkpoint {
            self.session.checkpoint(label);
        }
        // Suffix first, so the prefix split cannot shift
        // the suffix's paragraph under it.
        if suffix {
            let at = Pos {
                off: end.off + obj.len_utf8(),
                ..end.clone()
            };
            self.split_toc_paragraph(&at, true)?;
            self.restyle_shared_toc_text(at.path.last() + 1, false);
            if inline {
                // The split suffix would stand between the
                // field and its entries, breaking the
                // contiguous entry run the engine removes
                // or replaces — the old entries would be
                // orphaned below it. Move the suffix
                // paragraph to just after that run, where
                // the rebuilt table also leaves it.
                let suffix_block = at.path.last() + 1;
                let mut entry_end = suffix_block;
                while self
                    .session
                    .doc
                    .body
                    .get(entry_end + 1)
                    .and_then(|b| b.as_para())
                    .is_some_and(|para| {
                        para.props
                            .style
                            .as_deref()
                            .is_some_and(|style| style.starts_with("TOC") && style != "TOCHeading")
                    })
                {
                    entry_end += 1;
                }
                if entry_end > suffix_block {
                    let path = wordcraft_engine::doc::Path::top;
                    let block = self
                        .session
                        .doc
                        .remove_block(StoryRef::Body, &path(suffix_block))
                        .map_err(|e| e.to_string())?;
                    self.session
                        .doc
                        .insert_block(StoryRef::Body, &path(entry_end), block)
                        .map_err(|e| e.to_string())?;
                    for pos in [&mut self.session.sel.anchor, &mut self.session.sel.focus] {
                        if pos.story != StoryRef::Body || pos.path.depth() != 0 {
                            continue;
                        }
                        let block = pos.path.last();
                        if block == suffix_block {
                            pos.path = path(entry_end);
                        } else if block > suffix_block && block <= entry_end {
                            pos.path = path(block - 1);
                        }
                    }
                }
            }
        }
        if prefix {
            self.split_toc_paragraph(&start, false)?;
            self.restyle_shared_toc_text(start.path.last(), true);
            // A multi-paragraph range whose first
            // paragraph ended a section: the split moved
            // the break onto the range's tail, where the
            // conversion would absorb it. Hand it back
            // to the prefix paragraph, so the break
            // stays after the preserved text (remove
            // only; update/replace refused above).
            if !inline && carrier && !same_para && action == TocAction::Remove {
                let tail = start.path.with_last(start.path.last() + 1);
                let section = self
                    .session
                    .doc
                    .para_mut(StoryRef::Body, &tail)
                    .ok()
                    .and_then(|para| para.section.take());
                if let Some(section) = section
                    && let Ok(para) = self.session.doc.para_mut(StoryRef::Body, &start.path)
                {
                    para.section = Some(section);
                    para.touch();
                }
            }
        }
        Ok(true)
    }

    /// Whether the body holds a table of contents the
    /// panel's Update/Replace/Remove would act on
    /// (batch 23): the engine's own table, or an
    /// imported TOC range field (update/replace convert
    /// it in the engine; remove converts then removes,
    /// see [`Self::remove_toc`]). A TOC inside a table
    /// or a header is not this — the engine's table is
    /// body-anchored, and claiming one would offer
    /// buttons that do nothing. Read-only.
    pub fn has_toc(&self) -> bool {
        self.has_engine_toc() || self.imported_toc_ranges() > 0
    }

    /// Insert a table of contents at the caret, or
    /// replace the existing one where it stands with
    /// these settings (engine `references.toc` with
    /// `levels`, batch 23): heading levels 1–`levels`,
    /// hyperlinked entries, page numbers with dot
    /// leaders, title "Contents". Returns whether an
    /// existing table was replaced. The caret lands
    /// after the table, as Word leaves it. A selection
    /// is never deleted by the insert (Dot PR #40 P2):
    /// the engine command deletes the selection before
    /// inserting, so the bridge first collapses it to
    /// its end — the table lands after the selected
    /// text, which stays, forward or backward
    /// selection alike. Replacing a table preserves
    /// text sharing its paragraph — an imported
    /// range's first or last, or the inline field's
    /// own — or refuses where a split would orphan
    /// its title or move a section break (see
    /// [`Self::preserve_shared_toc_text`]).
    /// A refusal (a caret outside the main text, a
    /// protected document) restores the exact selection
    /// collapsed for the insert, backward selections
    /// included, and changes nothing else.
    pub fn insert_toc(&mut self, levels: u8) -> Result<bool, String> {
        if !(1..=9).contains(&levels) {
            return Err(format!(
                "table of contents levels must be 1–9, not {levels}"
            ));
        }
        let replaced = self.has_toc();
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let preserved =
            match self.preserve_shared_toc_text(Some("Table of Contents"), TocAction::Replace) {
                Ok(preserved) => preserved,
                Err(e) => {
                    self.session.restore(snapshot);
                    self.change_target = change_target;
                    return Err(e);
                }
            };
        let (_, end) = self.session.sel.ordered();
        self.session.sel = Selection::caret(end);
        if preserved {
            self.session.join_next_undo();
        }
        if let Err(e) = self.run("references.toc", serde_json::json!({ "levels": levels })) {
            self.session.restore(snapshot);
            // The collapse alone must not end a navigated
            // tracked change the refusal leaves untouched.
            self.change_target = change_target;
            return Err(e);
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(replaced)
    }

    /// Rebuild the table of contents' entries and page
    /// numbers (engine `references.updateToc`, batch
    /// 23). With no table this is `Ok(false)` and
    /// changes nothing — the engine command would
    /// otherwise count as a mutation for a no-op.
    /// Updating an imported TOC range field preserves
    /// text sharing its first or last paragraph (see
    /// [`Self::preserve_shared_toc_text`]); a refusal
    /// then restores everything, so the split never
    /// stands without the update it served. Updating
    /// the inline field's table deletes no paragraph,
    /// so shared text there is left where it stands —
    /// but a second inline table sharing that carrier
    /// paragraph refuses the update and mutates
    /// nothing: the engine's regenerate clears every
    /// TOC cache in the paragraph before computing
    /// page numbers, so no in-place update could
    /// keep the other caches or the numbers honest
    /// (see [`Self::preserve_shared_toc_text`]). Any
    /// refusal restores everything exactly.
    pub fn update_toc(&mut self) -> Result<bool, String> {
        if !self.has_toc() {
            return Ok(false);
        }
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let preserved = match self.preserve_shared_toc_text(Some("Update Table"), TocAction::Update)
        {
            Ok(preserved) => preserved,
            Err(e) => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                return Err(e);
            }
        };
        if preserved {
            self.session.join_next_undo();
        }
        if let Err(e) = self.run("references.updateToc", serde_json::json!({})) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(e);
        }
        Ok(true)
    }

    /// Remove the table of contents, title and entries
    /// (engine `references.removeToc`, batch 23). With
    /// no table this is `Ok(false)` and changes
    /// nothing. An imported TOC range field is removed
    /// too (Dot PR #40 P2): the engine's remove only
    /// acts on its own table shape and would silently
    /// leave the range standing while this reported
    /// success, so the bridge first lets the engine
    /// convert the range (`references.updateToc`, as an
    /// update does) and then removes the converted
    /// table — both joined into the one undo step a
    /// single Remove click is, and verified: if the
    /// range did not actually go, the whole attempt is
    /// restored and refused instead of claimed. Text
    /// sharing the table's paragraph — the range's
    /// first or last, or the inline field's own (Dot
    /// PR #40 rounds 2–3 P2) — is split off first so
    /// neither the conversion nor the paragraph
    /// deletion can take it with the table, or the
    /// remove refuses where a split would orphan the
    /// title (see [`Self::preserve_shared_toc_text`]).
    /// A refusal (protected document) likewise
    /// restores document, history, and selection
    /// exactly.
    pub fn remove_toc(&mut self) -> Result<bool, String> {
        if !self.has_toc() {
            return Ok(false);
        }
        if self.has_engine_toc() {
            let snapshot = self.session.edit_snapshot();
            let change_target = self.change_target.clone();
            let preserved = match self
                .preserve_shared_toc_text(Some("Remove Table of Contents"), TocAction::Remove)
            {
                Ok(preserved) => preserved,
                Err(e) => {
                    self.session.restore(snapshot);
                    self.change_target = change_target;
                    return Err(e);
                }
            };
            if preserved {
                self.session.join_next_undo();
            }
            if let Err(e) = self.run("references.removeToc", serde_json::json!({})) {
                self.session.restore(snapshot);
                self.change_target = change_target;
                return Err(e);
            }
        } else {
            let ranges_before = self.imported_toc_ranges();
            let snapshot = self.session.edit_snapshot();
            self.session.checkpoint("Remove Table of Contents");
            if let Err(e) = self.preserve_shared_toc_text(None, TocAction::Remove) {
                self.session.restore(snapshot);
                return Err(e);
            }
            // Convert, then remove, inside the checkpoint
            // above: one undo brings the imported range
            // back exactly, never the converted table.
            // Run on the session directly, not through
            // `run`, so layout/revision bookkeeping
            // happens once, on the final state
            // (`finish_mutation` below).
            let converted = {
                self.session.join_next_undo();
                self.session
                    .run("references.updateToc", &serde_json::json!({}))
                    .map_err(|e| e.to_string())
            };
            let removed = converted.and_then(|_| {
                self.session.join_next_undo();
                self.session
                    .run("references.removeToc", &serde_json::json!({}))
                    .map_err(|e| e.to_string())
            });
            if let Err(e) = removed {
                self.session.restore(snapshot);
                return Err(e);
            }
            if self.has_engine_toc() || self.imported_toc_ranges() >= ranges_before {
                self.session.restore(snapshot);
                return Err(
                    "this imported table of contents could not be removed — update it first, then remove it"
                        .into(),
                );
            }
            self.change_target = None;
            self.finish_mutation();
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(true)
    }

    // --- Page setup (batch 20): margins, orientation,
    // and columns are engine commands (`layout.margins`,
    // `layout.orientation`, `layout.columns`), so undo
    // grouping, the protected guard, margin rotation on
    // orientation change, and .docx round-trip are the
    // engine's own. Columns always pass `apply:
    // "section"`: the engine default would turn a text
    // selection into its own section(s) with new section
    // breaks, which this panel never does silently.

    /// Page setup of the caret's section (see
    /// [`PageSetupState`]). The values come from the
    /// engine's pure `layout.section`, so a header/footer
    /// caret reports the section its commands would
    /// change; section counts are read from the document.
    pub fn page_setup_state(&mut self) -> PageSetupState {
        let v = self
            .run("layout.section", serde_json::json!({}))
            .unwrap_or_default();
        let pt = |k: &str, fallback: f32| {
            v.get(k)
                .and_then(|x| x.as_f64())
                .map(|x| x as f32)
                .unwrap_or(fallback)
        };
        let columns = v.get("columns").cloned().unwrap_or_default();
        // Stored [width, space after] pairs, exactly as
        // the engine-resolved section holds them — a
        // header/footer caret included, since
        // `layout.section` resolves its section.
        let widths: Vec<[f32; 2]> = columns
            .get("widths")
            .and_then(|w| w.as_array())
            .map(|pairs| {
                pairs
                    .iter()
                    .filter_map(|pair| {
                        Some([
                            pair.get(0).and_then(|x| x.as_f64())? as f32,
                            pair.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        let columns_unequal = widths
            .first()
            .is_some_and(|first| widths.iter().any(|w| (w[0] - first[0]).abs() >= 0.5));
        let (section_index, selected_sections) = self.selected_section_range();
        let mut state = PageSetupState {
            page_w_pt: pt("pageW", 612.0),
            page_h_pt: pt("pageH", 792.0),
            landscape: v
                .get("landscape")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            margin_top_pt: pt("marginTop", 72.0),
            margin_bottom_pt: pt("marginBottom", 72.0),
            margin_left_pt: pt("marginLeft", 72.0),
            margin_right_pt: pt("marginRight", 72.0),
            gutter_pt: pt("gutter", 0.0),
            mirror_margins: self.session.doc.settings.mirror_margins,
            columns: columns
                .get("count")
                .and_then(|x| x.as_u64())
                .unwrap_or(1)
                .clamp(1, 12) as u32,
            column_space_pt: columns
                .get("space")
                .and_then(|x| x.as_f64())
                .map(|x| x as f32)
                .unwrap_or(36.0),
            column_separator: columns
                .get("separator")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            columns_unequal,
            column_widths: widths,
            columns_narrow_left: None,
            section_index,
            section_count: self.session.doc.sections().len(),
            selected_sections,
        };
        state.columns_narrow_left = state.unequal_preset_side();
        state
    }

    /// (caret section index, sections the selection
    /// touches) for a body selection, mirroring the
    /// engine's `selected_section_ends`: the sections
    /// between the ordered selection ends, inclusive.
    /// Outside the body the commands act on the one
    /// section the engine resolves for the story, whose
    /// index this bridge does not claim (`None`, 1).
    fn selected_section_range(&self) -> (Option<usize>, usize) {
        let (a, b) = self.session.sel.ordered();
        if a.story != StoryRef::Body || b.story != StoryRef::Body {
            return (None, 1);
        }
        let ends: Vec<usize> = self
            .session
            .doc
            .sections()
            .iter()
            .map(|(end, _)| *end)
            .collect();
        let block = |pos: &Pos| pos.path.0.first().copied().unwrap_or(0) as usize;
        let first = ends.iter().position(|end| block(&a) <= *end).unwrap_or(0);
        let last = ends
            .iter()
            .position(|end| block(&b) <= *end)
            .unwrap_or(first);
        let focus = self
            .session
            .doc
            .section_index_of(block(&self.session.sel.focus));
        (Some(focus), last + 1 - first)
    }

    /// Whether every section the commands would touch
    /// already satisfies `check` — the no-op test, so
    /// re-applying the current setup checkpoints
    /// nothing. A body selection checks each touched
    /// section in the document; outside the body it
    /// checks the engine-resolved caret section.
    fn page_setup_all(&mut self, check: impl Fn(&PageSetupState) -> bool) -> bool {
        let (a, b) = self.session.sel.ordered();
        if a.story != StoryRef::Body || b.story != StoryRef::Body {
            return check(&self.page_setup_state());
        }
        let ends: Vec<usize> = self
            .session
            .doc
            .sections()
            .iter()
            .map(|(end, _)| *end)
            .collect();
        let block = |pos: &Pos| pos.path.0.first().copied().unwrap_or(0) as usize;
        let first = ends.iter().position(|end| block(&a) <= *end).unwrap_or(0);
        let last = ends
            .iter()
            .position(|end| block(&b) <= *end)
            .unwrap_or(first);
        let mirror_margins = self.session.doc.settings.mirror_margins;
        self.session.doc.sections()[first..=last]
            .iter()
            .all(|(_, section)| {
                let widths = &section.columns.widths;
                let mut state = PageSetupState {
                    page_w_pt: section.page_w,
                    page_h_pt: section.page_h,
                    landscape: section.landscape,
                    margin_top_pt: section.margin_top,
                    margin_bottom_pt: section.margin_bottom,
                    margin_left_pt: section.margin_left,
                    margin_right_pt: section.margin_right,
                    gutter_pt: section.gutter,
                    mirror_margins,
                    columns: section.columns.count,
                    column_space_pt: section.columns.space,
                    column_separator: section.columns.separator,
                    columns_unequal: widths.first().is_some_and(|(first, _)| {
                        widths.iter().any(|(w, _)| (w - first).abs() >= 0.5)
                    }),
                    column_widths: widths.iter().map(|(w, space)| [*w, *space]).collect(),
                    columns_narrow_left: None,
                    section_index: None,
                    section_count: ends.len(),
                    selected_sections: last + 1 - first,
                };
                state.columns_narrow_left = state.unequal_preset_side();
                check(&state)
            })
    }

    /// Apply a margin preset (engine `layout.margins`
    /// `preset`, batch 20) to the caret's section — or
    /// every section a body selection touches. Mirrored
    /// turns mirror margins on, the others turn it off
    /// (engine behavior). Already being on the preset,
    /// mirror setting included, is a no-op with no
    /// checkpoint. Refused before any command runs
    /// when the preset would leave under 36 pt of text
    /// room, or strand the existing columns at the new
    /// text width, on any touched section. Undoable;
    /// protected guard applies.
    pub fn set_margin_preset(&mut self, preset: MarginPreset) -> Result<(), String> {
        if self.page_setup_all(|state| state.margin_preset() == Some(preset)) {
            return Ok(());
        }
        // The engine checks the fit only on the caret
        // section; a smaller touched section must not
        // end up with no text room (same rule as exact
        // margins).
        let [top, bottom, left, right] = preset.margins_pt();
        if !self.page_setup_all(|state| {
            left + right + state.gutter_pt <= state.page_w_pt - 36.0
                && top + bottom <= state.page_h_pt - 36.0
        }) {
            return Err("margins leave no room for text".into());
        }
        if !self.page_setup_all(|state| {
            state.existing_columns_fit(state.page_w_pt - left - right - state.gutter_pt)
        }) {
            return Err(
                "those margins leave no room for the existing columns — each \
                 column needs at least 18 pt in every selected section; reduce \
                 the columns or space, or keep wider text"
                    .into(),
            );
        }
        self.run(
            "layout.margins",
            serde_json::json!({ "preset": preset.value() }),
        )?;
        Ok(())
    }

    /// Set exact margins in points (engine
    /// `layout.margins`, batch 20). Refused before any
    /// command runs — no dirty flag, revision bump, or
    /// undo step — when a margin is not finite or is
    /// negative (the engine would silently count a
    /// negative as zero; Word's exact negative top /
    /// bottom from a file stays untouched only by
    /// re-applying the current values, which is a
    /// no-op), or when the margins would leave under
    /// 36 pt of text room on any touched section (the
    /// engine checks only the caret section; a smaller
    /// selected section must not end up with no room),
    /// or when the existing columns would no longer
    /// fit the new text width on any touched section.
    /// The gutter and mirror setting are preserved.
    /// Undoable; protected guard applies.
    pub fn set_margins(
        &mut self,
        top_pt: f32,
        bottom_pt: f32,
        left_pt: f32,
        right_pt: f32,
    ) -> Result<(), String> {
        let wanted = [top_pt, bottom_pt, left_pt, right_pt];
        if self.page_setup_all(|state| {
            [
                state.margin_top_pt,
                state.margin_bottom_pt,
                state.margin_left_pt,
                state.margin_right_pt,
            ]
            .iter()
            .zip(wanted)
            .all(|(have, want)| (have - want).abs() < 0.01)
        }) {
            return Ok(());
        }
        if wanted
            .iter()
            .any(|margin| !margin.is_finite() || *margin < 0.0)
        {
            return Err(
                "margins must be numbers of points, 0 or more — exact (negative) \
                 margins from a file are kept only unchanged"
                    .into(),
            );
        }
        if !self.page_setup_all(|state| {
            left_pt + right_pt + state.gutter_pt <= state.page_w_pt - 36.0
                && top_pt + bottom_pt <= state.page_h_pt - 36.0
        }) {
            return Err("margins leave no room for text".into());
        }
        if !self.page_setup_all(|state| {
            state.existing_columns_fit(state.page_w_pt - left_pt - right_pt - state.gutter_pt)
        }) {
            return Err(
                "those margins leave no room for the existing columns — each \
                 column needs at least 18 pt in every selected section; reduce \
                 the columns or space, or keep wider text"
                    .into(),
            );
        }
        self.run(
            "layout.margins",
            serde_json::json!({
                "top": top_pt,
                "bottom": bottom_pt,
                "left": left_pt,
                "right": right_pt,
            }),
        )?;
        Ok(())
    }

    /// Portrait / landscape (engine
    /// `layout.orientation`, batch 20): the engine
    /// swaps the page sides and rotates the margins
    /// with the paper, as Word does. Already being in
    /// that orientation on every touched section is a
    /// no-op with no checkpoint. Refused before any
    /// command runs when the existing columns would
    /// no longer fit the turned page's text width on
    /// any touched section: a section that actually
    /// turns gets the other page side less the rotated
    /// margins (the old top/bottom, exact margins at
    /// their size, become the sides) and the gutter; a
    /// section already in the target orientation keeps
    /// its width and is judged at it. Undoable;
    /// protected guard applies.
    pub fn set_orientation(&mut self, landscape: bool) -> Result<(), String> {
        if self.page_setup_all(|state| state.landscape == landscape) {
            return Ok(());
        }
        if !self.page_setup_all(|state| {
            let new_text_width = if state.landscape == landscape {
                state.text_width_pt()
            } else {
                state.page_h_pt
                    - state.margin_top_pt.abs()
                    - state.margin_bottom_pt.abs()
                    - state.gutter_pt
            };
            state.existing_columns_fit(new_text_width)
        }) {
            return Err(
                "that orientation leaves no room for the existing columns — \
                 each column needs at least 18 pt in every selected section; \
                 reduce the columns or space first"
                    .into(),
            );
        }
        self.run(
            "layout.orientation",
            serde_json::json!({
                "value": if landscape { "landscape" } else { "portrait" }
            }),
        )?;
        Ok(())
    }

    /// Whether `count` equal columns with `space`
    /// between them fit every touched section, each
    /// column at least 18 pt (0.25″, the engine's own
    /// minimum for custom column widths). The engine
    /// clones one columns value onto every touched
    /// section and checks fit on none of them, so a
    /// narrower selected section would silently get
    /// columns too narrow — or, with a large space,
    /// no width at all. Checked before any command
    /// runs; a refusal changes nothing.
    fn columns_fit(&mut self, count: u32, space_pt: f32) -> bool {
        self.page_setup_all(|section| {
            section.text_width_pt() - (count - 1) as f32 * space_pt >= 18.0 * count as f32 - 0.01
        })
    }

    /// The caret section's stored column space, when
    /// an apply would carry it over: outside the
    /// engine's 0–300 pt it refuses instead of letting
    /// the engine clamp it to a different space.
    fn carried_column_space(state: &PageSetupState) -> Result<f32, String> {
        if state.column_space_pt.is_finite() && (0.0..=300.0).contains(&state.column_space_pt) {
            Ok(state.column_space_pt)
        } else {
            Err("column space is outside 0–300 pt — set a space in range first".into())
        }
    }

    /// Equal columns (engine `layout.columns` `count`,
    /// batch 20), keeping the caret section's column
    /// space and separator. `apply: "section"` always:
    /// a text selection never gains section breaks from
    /// this panel. Counts outside the engine's 1–12 are
    /// refused before any command runs, never clamped.
    /// Already having that many equal columns (space
    /// and separator included) on every touched section
    /// is a no-op; unequal Left/Right columns are
    /// equalized, which is a real change. Refused
    /// before any command runs when the columns would
    /// not fit every touched section at 18 pt each.
    /// Undoable; protected guard applies.
    pub fn set_columns(&mut self, count: u32) -> Result<(), String> {
        if !(1..=12).contains(&count) {
            return Err("columns must be 1–12".into());
        }
        let state = self.page_setup_state();
        if self.page_setup_all(|section| {
            section.columns == count
                && section.column_widths.is_empty()
                && (section.column_space_pt - state.column_space_pt).abs() < 0.01
                && section.column_separator == state.column_separator
        }) {
            return Ok(());
        }
        let space = Self::carried_column_space(&state)?;
        if !self.columns_fit(count, space) {
            return Err(
                "columns don't fit — each column needs at least 18 pt in every \
                 selected section; reduce the count or space, or widen the text"
                    .into(),
            );
        }
        self.run(
            "layout.columns",
            serde_json::json!({
                "count": count,
                "space": state.column_space_pt,
                "separator": state.column_separator,
                "apply": "section",
            }),
        )?;
        Ok(())
    }

    /// Unequal two columns (engine `layout.columns`
    /// `preset` `left` / `right`, batch 20): the
    /// narrower column on that side, one third of the
    /// text width after the space, keeping the caret
    /// section's space and separator. Already being
    /// exactly that geometry (space and separator
    /// included) on every touched section is a no-op —
    /// in the body and from a header/footer alike,
    /// since the state carries the engine-resolved
    /// section's stored widths. A custom unequal split
    /// is not the preset: Left/Right replaces it,
    /// which is a real change. The engine computes the
    /// preset widths from the caret section's text
    /// width and clones them onto every touched
    /// section, so a selection spanning sections of
    /// different text widths refuses rather than
    /// storing one section's widths in another, and
    /// the narrow column must fit every touched
    /// section at 18 pt. Refusals change nothing.
    /// Undoable; protected guard applies.
    pub fn set_columns_unequal(&mut self, narrow_left: bool) -> Result<(), String> {
        let state = self.page_setup_state();
        if self.page_setup_all(|section| {
            section.unequal_preset(narrow_left) && section.same_column_geometry(&state, true, true)
        }) {
            return Ok(());
        }
        let space = Self::carried_column_space(&state)?;
        if !self.page_setup_all(|section| {
            (section.text_width_pt() - state.text_width_pt()).abs() < 0.01
        }) {
            return Err(
                "selected sections have different text widths — apply Left/Right \
                 in one section at a time so each section gets its own column widths"
                    .into(),
            );
        }
        // The narrow column is a third of the text
        // width after the space; it needs the same
        // 18 pt minimum as any column, in every
        // touched section.
        if !self.page_setup_all(|section| section.text_width_pt() - space >= 54.0 - 0.01) {
            return Err(
                "columns don't fit — the narrow column needs at least 18 pt in \
                 every selected section; reduce the space or widen the text"
                    .into(),
            );
        }
        self.run(
            "layout.columns",
            serde_json::json!({
                "preset": if narrow_left { "left" } else { "right" },
                "space": space,
                "separator": state.column_separator,
                "apply": "section",
            }),
        )?;
        Ok(())
    }

    /// Line between columns on/off (engine
    /// `layout.columns` `separator`, batch 20),
    /// preserving each touched section's column count,
    /// space, and stored widths exactly: the widths
    /// are sent back so toggling the line never
    /// equalizes Left/Right or custom columns, from
    /// the body or a header/footer alike (the state
    /// carries the engine-resolved section's widths).
    /// The engine clones one columns value onto every
    /// touched section, so when a selection spans
    /// sections with different column layouts the
    /// toggle refuses and changes nothing rather than
    /// homogenizing them to the caret section's
    /// layout. Already being in that state on every
    /// touched section is a no-op. Undoable; protected
    /// guard applies.
    pub fn set_column_separator(&mut self, separator: bool) -> Result<(), String> {
        if self.page_setup_all(|state| state.column_separator == separator) {
            return Ok(());
        }
        let state = self.page_setup_state();
        if !self.page_setup_all(|section| section.same_column_geometry(&state, true, false)) {
            return Err(
                "selected sections have different column layouts — toggle the \
                 separator in one section at a time so each layout is kept"
                    .into(),
            );
        }
        // Stored widths the engine cannot send back
        // unchanged — a single width (it clears those)
        // or a count that disagrees with them (it
        // recounts from the widths) — refuse rather
        // than normalizing the layout under a
        // separator toggle.
        if !state.column_widths.is_empty()
            && (state.column_widths.len() < 2
                || state.column_widths.len() != state.columns as usize)
        {
            return Err(
                "stored column widths don't match the column count — pick One, \
                 Two, Three, Left or Right before toggling the separator"
                    .into(),
            );
        }
        // With stored widths the engine keeps their
        // own gaps; without them the carried space
        // must be in range rather than clamped.
        let space = if state.column_widths.is_empty() {
            Self::carried_column_space(&state)?
        } else {
            state.column_space_pt
        };
        let mut params = serde_json::json!({
            "count": state.columns,
            "space": space,
            "separator": separator,
            "apply": "section",
        });
        if !state.column_widths.is_empty() {
            params["widths"] = serde_json::json!(state.column_widths);
        }
        self.run("layout.columns", params)?;
        Ok(())
    }

    /// Space between equal columns in points (engine
    /// `layout.columns` `space`, batch 20), keeping the
    /// count and separator of every touched section.
    /// Outside the engine's 0–300 pt is refused before
    /// any command runs, never clamped to a different
    /// space than typed. Stored column widths on any
    /// touched section refuse: their gaps are per
    /// column, and rewriting them from one number
    /// would resize the columns — pick an equal count
    /// or Left/Right again first. A selection spanning
    /// sections with different counts or separators
    /// refuses and changes nothing rather than
    /// homogenizing them to the caret section's
    /// layout (the engine clones one columns value
    /// onto every touched section), and the new space
    /// must leave every column at least 18 pt in every
    /// touched section. Already being that space is a
    /// no-op. Undoable; protected guard applies.
    pub fn set_column_space(&mut self, space_pt: f32) -> Result<(), String> {
        if !space_pt.is_finite() || !(0.0..=300.0).contains(&space_pt) {
            return Err("column space must be 0–300 pt".into());
        }
        let state = self.page_setup_state();
        if !self.page_setup_all(|section| section.column_widths.is_empty()) {
            return Err(
                "unequal columns keep their own gaps — pick One, Two, Three, \
                 Left or Right before setting the space"
                    .into(),
            );
        }
        if self.page_setup_all(|section| {
            section.columns == state.columns
                && (section.column_space_pt - space_pt).abs() < 0.01
                && section.column_separator == state.column_separator
        }) {
            return Ok(());
        }
        if !self.page_setup_all(|section| section.same_column_geometry(&state, false, true)) {
            return Err(
                "selected sections have different column layouts — set the space \
                 in one section at a time so each layout is kept"
                    .into(),
            );
        }
        if !self.columns_fit(state.columns, space_pt) {
            return Err(
                "columns don't fit — each column needs at least 18 pt in every \
                 selected section; reduce the space or widen the text"
                    .into(),
            );
        }
        self.run(
            "layout.columns",
            serde_json::json!({
                "count": state.columns,
                "space": space_pt,
                "separator": state.column_separator,
                "apply": "section",
            }),
        )?;
        Ok(())
    }

    /// Insert a row above the caret row (engine
    /// `table.insertRowAbove`). Undoable; protected guard
    /// applies; outside a table the engine refuses.
    pub fn insert_row_above(&mut self) -> Result<(), String> {
        self.run("table.insertRowAbove", serde_json::json!({}))?;
        Ok(())
    }

    /// Insert a row below the caret row (engine
    /// `table.insertRowBelow`).
    pub fn insert_row_below(&mut self) -> Result<(), String> {
        self.run("table.insertRowBelow", serde_json::json!({}))?;
        Ok(())
    }

    /// Insert a column left of the caret column (engine
    /// `table.insertColumnLeft`).
    pub fn insert_column_left(&mut self) -> Result<(), String> {
        self.run("table.insertColumnLeft", serde_json::json!({}))?;
        Ok(())
    }

    /// Insert a column right of the caret column (engine
    /// `table.insertColumnRight`).
    pub fn insert_column_right(&mut self) -> Result<(), String> {
        self.run("table.insertColumnRight", serde_json::json!({}))?;
        Ok(())
    }

    /// Delete the caret row — or every row the cell
    /// selection covers (engine `table.deleteRow`).
    /// Deleting the last row deletes the table. Undoable;
    /// protected guard applies.
    pub fn delete_row(&mut self) -> Result<(), String> {
        self.run("table.deleteRow", serde_json::json!({}))?;
        Ok(())
    }

    /// Delete the caret column — or every column the cell
    /// selection covers (engine `table.deleteColumn`).
    /// Deleting the last column deletes the table.
    pub fn delete_column(&mut self) -> Result<(), String> {
        self.run("table.deleteColumn", serde_json::json!({}))?;
        Ok(())
    }

    /// Select the caret cell whole (engine
    /// `table.selectCell`): a cell selection, shaded as a
    /// cell even when empty. Pure — no mutation or undo
    /// step.
    pub fn select_cell(&mut self) -> Result<(), String> {
        self.run("table.selectCell", serde_json::json!({}))?;
        Ok(())
    }

    /// Select the caret row whole (engine
    /// `table.selectRow`). Pure.
    pub fn select_row(&mut self) -> Result<(), String> {
        self.run("table.selectRow", serde_json::json!({}))?;
        Ok(())
    }

    /// Select the caret column whole (engine
    /// `table.selectColumn`): every row's cell in the
    /// caret grid column(s), shaded as cells — the cells
    /// between the corners in other columns are not
    /// selected. Pure.
    pub fn select_column(&mut self) -> Result<(), String> {
        self.run("table.selectColumn", serde_json::json!({}))?;
        Ok(())
    }

    /// Select the whole table (engine
    /// `table.selectTable`). Pure.
    pub fn select_table(&mut self) -> Result<(), String> {
        self.run("table.selectTable", serde_json::json!({}))?;
        Ok(())
    }

    pub fn select_all(&mut self) -> Result<(), String> {
        self.run("select.all", serde_json::json!({}))?;
        Ok(())
    }

    /// Unit selection at the caret (engine `select.*`).
    /// Double/triple-click reach these through `click`.
    pub fn select_word(&mut self) -> Result<(), String> {
        self.run("select.word", serde_json::json!({}))?;
        Ok(())
    }
    pub fn select_sentence(&mut self) -> Result<(), String> {
        self.run("select.sentence", serde_json::json!({}))?;
        Ok(())
    }
    pub fn select_paragraph(&mut self) -> Result<(), String> {
        self.run("select.paragraph", serde_json::json!({}))?;
        Ok(())
    }
    pub fn select_line(&mut self) -> Result<(), String> {
        self.run("select.line", serde_json::json!({}))?;
        Ok(())
    }

    /// Plain-text copy: returns text for the system clipboard.
    pub fn copy_plain(&mut self) -> Result<String, String> {
        self.run("edit.copy", serde_json::json!({}))?;
        Ok(self.session.clipboard_text.clone())
    }

    pub fn cut_plain(&mut self) -> Result<String, String> {
        self.run("edit.cut", serde_json::json!({}))?;
        Ok(self.session.clipboard_text.clone())
    }

    pub fn paste_plain(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Err("the clipboard is empty".into());
        }
        self.run("edit.pasteText", serde_json::json!({ "text": text }))?;
        Ok(())
    }

    pub fn format_state(&mut self) -> FormatState {
        self.toolbar_state().0
    }

    /// B/I/U + rich font state + proofing state from ONE
    /// engine `format.state` run (batch 15; proofing joined
    /// in batch 17): the shell reads all three on every
    /// repaint, and running the command per control per
    /// frame was waste the typing bench could see.
    pub fn toolbar_state(&mut self) -> (FormatState, FontState, ProofingState) {
        let v = self
            .run("format.state", serde_json::json!({}))
            .unwrap_or_default();
        let get = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
        let format = FormatState {
            bold: get("bold"),
            italic: get("italic"),
            underline: get("underline"),
        };
        let font = FontState {
            family: v.get("font").and_then(|x| x.as_str()).map(str::to_string),
            east_asian_family: v
                .get("fontEastAsia")
                .and_then(|x| x.as_str())
                .map(str::to_string),
            east_asian_named: get("namedEastAsianFont"),
            size: v.get("size").and_then(|x| x.as_f64()).map(|x| x as f32),
            color: match v.get("color").and_then(|x| x.as_str()) {
                Some("auto") => Some(FontColor::Auto),
                Some(hex) => u32::from_str_radix(hex, 16).ok().map(FontColor::Rgb),
                None => None,
            },
        };
        let proofing = ProofingState {
            enabled: self.session.view.proofing,
            language: v.get("lang").and_then(|x| x.as_str()).map(str::to_string),
            no_proof: get("noProof"),
        };
        (format, font, proofing)
    }
    pub fn toggle_bold(&mut self) -> Result<(), String> {
        self.run("format.bold", serde_json::json!({}))?;
        Ok(())
    }
    pub fn toggle_italic(&mut self) -> Result<(), String> {
        self.run("format.italic", serde_json::json!({}))?;
        Ok(())
    }
    pub fn toggle_underline(&mut self) -> Result<(), String> {
        self.run("format.underline", serde_json::json!({}))?;
        Ok(())
    }

    /// Rich font state (batch 12) from the same engine
    /// `format.state` the B/I/U toggles read: mixed values
    /// come back `null` and stay `None` here, the East
    /// Asian slot (`fontEastAsia` / `namedEastAsianFont`)
    /// reported separately from the Latin family. At a
    /// collapsed caret this is the format of the word the
    /// caret is inside, or — between words / in an empty
    /// paragraph — the pending format the next typed text
    /// inherits, exactly as the toolbar must show it.
    pub fn font_state(&mut self) -> FontState {
        self.toolbar_state().1
    }

    /// Proofing state (batch 17) from the same engine
    /// `format.state` run as B/I/U and the font state.
    pub fn proofing_state(&mut self) -> ProofingState {
        self.toolbar_state().2
    }

    /// Whether check-spelling-as-you-type is on — the
    /// cheap view-flag read (no `format.state` run), for
    /// the toolbar toggle's click handler.
    pub fn spellcheck_enabled(&self) -> bool {
        self.session.view.proofing
    }

    /// Check spelling as you type on/off (engine
    /// `review.proofing`): squiggles appear/disappear in
    /// the layout. This is a view preference, not a
    /// document edit — no undo step, no dirty flag, no
    /// autosave counter — but the scenes change, so the
    /// layout is refreshed and the *paint generation* bumps
    /// (the engine command is `pure`, so `run` alone would
    /// leave stale scenes showing the old squiggles). The
    /// *content revision* deliberately does not move (Dot
    /// PR #34 P3): an armed discard confirmation, a recorded
    /// lossy-save consent, the autosave identity, find
    /// matches, and an armed drag all describe unchanged
    /// content and stay valid across the toggle. Setting the
    /// value it already has is a no-op: no relayout, no
    /// generation bump. Returns the resulting state.
    pub fn set_spellcheck(&mut self, enabled: bool) -> Result<bool, String> {
        if self.session.view.proofing == enabled {
            return Ok(enabled);
        }
        let out = self.run("review.proofing", serde_json::json!({ "value": enabled }))?;
        let value = out
            .get("value")
            .and_then(|v| v.as_bool())
            .unwrap_or(self.session.view.proofing);
        self.layout = self.session.layout();
        self.paint_generation += 1;
        Ok(value)
    }

    /// Set the proofing language of the selection (engine
    /// `review.language`, selection scope): the whole word
    /// at a collapsed caret inside one, the pending format
    /// between words — the same targeting as the font
    /// controls. Undoable, protected guard applies. Only
    /// a well-formed BCP 47-ish tag is accepted here
    /// (ASCII letters/digits/hyphens, 2–35 bytes, starting
    /// with a letter) so a bad tag is refused before any
    /// command runs and cannot dirty or checkpoint; the
    /// engine normalizes case/region itself. The toolbar
    /// offers only [`PROOFING_LANGUAGES`] (built-in
    /// dictionaries), but the bridge accepts any valid tag
    /// a document may legitimately carry.
    pub fn set_proofing_language(&mut self, lang: &str) -> Result<(), String> {
        let lang = lang.trim();
        let valid = (2..=35).contains(&lang.len())
            && lang.starts_with(|c: char| c.is_ascii_alphabetic())
            && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !lang.ends_with('-')
            && !lang.contains("--");
        if !valid {
            return Err(format!(
                "proofing language must be a BCP 47 tag such as en-US, not {lang:?}"
            ));
        }
        // Picking a language also clears "do not check":
        // otherwise the selection would keep its noProof
        // flag and the new language would proof nothing,
        // with the toolbar claiming it is checked.
        self.run(
            "review.language",
            serde_json::json!({ "lang": lang, "noProof": false }),
        )?;
        Ok(())
    }

    /// "Do not check spelling or grammar" on/off for the
    /// selection (engine `review.language` `noProof`,
    /// language untouched): squiggles under the selection
    /// disappear while the rest of the document keeps
    /// proofing. Same targeting/undo/protection as
    /// [`Self::set_proofing_language`].
    pub fn set_no_proof(&mut self, no_proof: bool) -> Result<(), String> {
        self.run(
            "review.language",
            serde_json::json!({ "noProof": no_proof }),
        )?;
        Ok(())
    }

    /// Refresh layout + paint generation after a paint-only
    /// proofing change (ignore / add-to-dictionary /
    /// dictionary wiring): squiggles change, the document
    /// does not — content revision, dirty flag, undo
    /// history, and autosave counters must not move, for
    /// the same reason as the spellcheck toggle (Dot
    /// PR #34 P3). The engine commands are `pure`, so
    /// `run` alone would leave stale scenes.
    fn refresh_proofing_paint(&mut self) {
        self.layout = self.session.layout();
        self.paint_generation += 1;
    }

    /// Wire the host's custom dictionary file (batch 18):
    /// words already in it stop squiggling, and "Add to
    /// Dictionary" persists there (engine
    /// `file.options` `customDictionary`). The file and
    /// its parent folder are created empty when missing —
    /// never truncated when present. Wiring the same path
    /// again is a no-op. A failure (unwritable folder,
    /// undecodable file) is returned and nothing is
    /// claimed wired — the host keeps the path and
    /// retries before an add, refusing rather than
    /// silently keeping the word in memory only. A
    /// non-UTF-8 path is refused before anything is
    /// created: the engine option is a JSON string, and
    /// a lossy conversion could wire a different file
    /// than the host named (same rule as image insert,
    /// Dot PR #35 P2). Paint-only: no dirty/undo.
    pub fn wire_custom_dictionary(&mut self, path: &Path) -> Result<(), String> {
        if self.custom_dictionary.as_deref() == Some(path) {
            return Ok(());
        }
        let Some(path_str) = path.to_str() else {
            return Err(format!(
                "custom dictionary {} has a non-UTF-8 path and cannot be wired",
                path.display()
            ));
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "custom dictionary folder {} cannot be created: {e}",
                    parent.display()
                )
            })?;
        }
        if !path.exists() {
            // Create-new only: an existing dictionary is
            // never truncated by wiring.
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(format!(
                        "custom dictionary {} cannot be created: {e}",
                        path.display()
                    ));
                }
            }
        }
        self.run(
            "file.options",
            serde_json::json!({ "customDictionary": path_str }),
        )?;
        self.custom_dictionary = Some(path.to_path_buf());
        self.dictionary_disk_words = Self::dictionary_disk_state(path);
        self.refresh_proofing_paint();
        Ok(())
    }

    /// The custom dictionary file wired by the host, if
    /// any — where added words persist.
    pub fn custom_dictionary_path(&self) -> Option<&Path> {
        self.custom_dictionary.as_deref()
    }

    fn parse_proofing_issue(out: &serde_json::Value) -> Option<ProofingIssue> {
        let text = out.get("text")?.as_str()?.to_string();
        if text.is_empty() {
            return None;
        }
        let kind = match out.get("kind").and_then(|v| v.as_str()) {
            Some("spelling") => ProofingIssueKind::Spelling,
            Some("grammar") => ProofingIssueKind::Grammar,
            _ => return None,
        };
        Some(ProofingIssue {
            text,
            kind,
            message: out
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            suggestions: out
                .get("suggestions")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            language: out
                .get("lang")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
        })
    }

    /// The proofing issue at the caret/selection (engine
    /// `review.suggestions`), or `None` when the caret is
    /// not on one. Pure: no revision, dirty, or undo
    /// change, and the selection does not move.
    pub fn proofing_issue(&mut self) -> Result<Option<ProofingIssue>, String> {
        let out = self.run("review.suggestions", serde_json::json!({}))?;
        Ok(Self::parse_proofing_issue(&out))
    }

    /// Select the next proofing issue after the caret
    /// (engine `review.spelling`, Word's F7) and return
    /// it; `None` when the check is complete. Selection
    /// only — no content change, no dirty/undo.
    pub fn next_proofing_issue(&mut self) -> Result<Option<ProofingIssue>, String> {
        let out = self.run("review.spelling", serde_json::json!({}))?;
        if out.get("done").and_then(|v| v.as_bool()) == Some(true) {
            return Ok(None);
        }
        Ok(Self::parse_proofing_issue(&out))
    }

    /// The current issue, verified to still be exactly
    /// `expected`: a panel snapshot must never act on a
    /// different word after the caret moved or the text
    /// was edited under it. Refusal changes nothing.
    fn verified_issue(&mut self, expected: &str) -> Result<ProofingIssue, String> {
        match self.proofing_issue()? {
            None => Err("no spelling or grammar issue at the caret — nothing changed".into()),
            Some(issue) if issue.text != expected => Err(format!(
                "the issue at the caret is now {:?}, not {expected:?} — nothing changed",
                issue.text
            )),
            Some(issue) => Ok(issue),
        }
    }

    /// Replace the issue at the caret with one of its
    /// suggestions (engine `review.applySuggestion`).
    /// `expected` is the flagged text the user saw and
    /// `suggestion` must be one of the issue's current
    /// suggestions — anything else is refused before any
    /// command runs, because the engine command alone
    /// would type the text at a caret with no issue.
    /// Undoable; a protected document refuses through the
    /// engine guard.
    pub fn apply_suggestion(&mut self, expected: &str, suggestion: &str) -> Result<(), String> {
        let issue = self.verified_issue(expected)?;
        if !issue.suggestions.iter().any(|s| s == suggestion) {
            return Err(format!(
                "{suggestion:?} is not a suggestion for {expected:?} — nothing changed"
            ));
        }
        self.run(
            "review.applySuggestion",
            serde_json::json!({ "text": suggestion }),
        )?;
        Ok(())
    }

    /// Ignore every occurrence of the spelling issue at
    /// the caret for this session (engine
    /// `review.ignoreAll`, Word semantics: not saved with
    /// the document, not added to the dictionary).
    /// Paint-only: squiggles for the word disappear, the
    /// document, dirty flag, and undo history do not
    /// move. Grammar issues cannot be ignored this way.
    /// Returns the ignored word.
    pub fn ignore_all(&mut self, expected: &str) -> Result<String, String> {
        let issue = self.verified_issue(expected)?;
        if issue.kind != ProofingIssueKind::Spelling {
            return Err(format!(
                "{expected:?} is a grammar issue — Ignore All is for spelling only"
            ));
        }
        self.run(
            "review.ignoreAll",
            serde_json::json!({ "word": issue.text }),
        )?;
        self.refresh_proofing_paint();
        Ok(issue.text)
    }

    /// Add the spelling issue at the caret to the custom
    /// dictionary (engine `review.addToDictionary`).
    /// Returns the word and where it
    /// stands ([`DictionaryPersistence`]):
    /// saved to the wired file exactly
    /// when the file holds it, session-only
    /// without a file, not saved when a
    /// wired file could not take it — the
    /// caller states which. Paint-only, like
    /// [`Self::ignore_all`]. Grammar issues and words
    /// the engine's dictionary rule refuses (multi-word,
    /// overlong) are refused with nothing added.
    pub fn add_to_dictionary(
        &mut self,
        expected: &str,
    ) -> Result<(String, DictionaryPersistence), String> {
        let issue = self.verified_issue(expected)?;
        if issue.kind != ProofingIssueKind::Spelling {
            return Err(format!(
                "{expected:?} is a grammar issue — Add to Dictionary is for spelling only"
            ));
        }
        // Coordinated latest file first
        // (Dot PR #66 P2): the lock holds
        // from the sync read through this
        // add's save, so no other instance
        // of this frontend can interleave
        // a removal or re-add between them.
        let lock = self.dictionary_lock()?;
        if matches!(lock, DictionaryLock::Unavailable) {
            // Strictly memory-only (Dot
            // PR #66 P2): no persistence
            // command runs uncoordinated.
            wordcraft_engine::proof::add_word(&issue.text);
            self.refresh_proofing_paint();
            return Ok((issue.text, DictionaryPersistence::NotSaved));
        }
        let pending = self.pending_dictionary_removals();
        if !self.sync_dictionary_to_disk()? {
            // Unknown disk state: strictly
            // memory-only, no persistence
            // until a reconciliation read
            // succeeds (Dot PR #66 P2).
            wordcraft_engine::proof::add_word(&issue.text);
            self.refresh_proofing_paint();
            return Ok((issue.text, DictionaryPersistence::NotSaved));
        }
        self.run(
            "review.addToDictionary",
            serde_json::json!({ "word": issue.text }),
        )?;
        self.refresh_proofing_paint();
        // The engine swallows dictionary save failures
        // (word kept in memory, command still Ok), so
        // persistence is verified against the file itself
        // under the engine loader's exact rules — never
        // assumed from wiring, and never a substring
        // match: a longer overlapping entry containing
        // the word is not the word (Dot PR #35 P2).
        let persistence = match &self.custom_dictionary {
            None => DictionaryPersistence::SessionOnly,
            Some(path) => {
                if Self::dictionary_file_contains(path, &issue.text) {
                    DictionaryPersistence::SavedToFile
                } else {
                    DictionaryPersistence::NotSaved
                }
            }
        };
        for word in &pending {
            if *word != issue.text {
                wordcraft_engine::proof::remove_word(word);
            }
        }
        self.refresh_proofing_paint();
        self.note_dictionary_disk_words();
        Ok((issue.text, persistence))
    }

    /// Whether the dictionary file at `path` holds
    /// `word` as an exact entry the engine loader would
    /// read back: the file is decoded and parsed by the
    /// engine's own checked reader (UTF-8 / UTF-8 BOM /
    /// UTF-16LE / UTF-16BE / BOM-less UTF-16LE, one
    /// entry per line, size and word caps) and each
    /// entry is normalized by the loader's word rule
    /// (trimmed, lower-cased, composed, single word of
    /// at most 64 chars). A missing, undecodable, or
    /// over-limit file — exactly the states where a
    /// reload would not bring the word back — is `false`,
    /// as is a file whose only match is a longer
    /// overlapping entry or a multi-word line.
    fn dictionary_file_contains(path: &Path, word: &str) -> bool {
        let Some(key) = wordcraft_engine::proof::custom_word(word) else {
            return false;
        };
        wordcraft_engine::custom_dict::read_custom_dictionary_words_checked(path)
            .is_ok_and(|words| words.iter().any(|w| w == &key))
    }

    /// Remove a word from the custom dictionary (engine
    /// `file.options` `removeWords`), persisting the
    /// removal when a dictionary file is wired.
    /// Paint-only: the word squiggles again where it
    /// occurs, the document does not change.
    pub fn remove_from_dictionary(&mut self, word: &str) -> Result<(), String> {
        self.remove_custom_dictionary_word(word).map(|_| ())
    }

    /// The engine's thesaurus word range at `at`
    /// (batch 37): `thesaurus_word` reads the
    /// selection focus, so the focus stands at `at`
    /// for the probe and is restored after — the
    /// selection the caller found is the selection
    /// it keeps.
    fn thesaurus_range_at(&mut self, at: &Pos) -> Option<(Pos, Pos, String)> {
        let before = self.session.sel.clone();
        self.session.sel = Selection {
            anchor: at.clone(),
            focus: at.clone(),
        };
        let range = wordcraft_engine::cmd::review::thesaurus_word(&self.session);
        self.session.sel = before;
        let (a, b) = range?;
        let word = self
            .session
            .doc
            .para_at(&a)
            .and_then(|p| p.text.get(a.off..b.off))?
            .to_string();
        Some((a, b, word))
    }

    /// The word range the thesaurus acts on (batch
    /// 37): the engine's own `thesaurus_word` — the
    /// word unit at the caret without the quotes
    /// around it or the space after it, an apostrophe
    /// inside the word kept — verified to hold a
    /// word. A caret between words, on punctuation,
    /// or in an empty paragraph is an error the panel
    /// shows, never an empty entry. A selection
    /// stands for its one word when everything it
    /// holds beside that word is whitespace or
    /// quotes — the word itself, the word plus its
    /// trailing space as a double-click selects, or
    /// the quoted word. A wider selection is
    /// refused: presenting one word's synonyms as
    /// the selection's — then replacing only it —
    /// would misdescribe what was selected. The
    /// probes stand at the selection's own ends,
    /// never only at its focus: a double-click
    /// selection's focus sits on the next word.
    fn thesaurus_range(&mut self) -> Result<(Pos, Pos, String), String> {
        let (start, end) = self.session.sel.ordered();
        if start == end {
            let (a, b, word) = self
                .thesaurus_range_at(&start)
                .ok_or_else(|| "no word at the caret — click in a word first".to_string())?;
            if !word.chars().any(|c| c.is_alphanumeric()) {
                return Err("no word at the caret — click in a word first".into());
            }
            return Ok((a, b, word));
        }
        for at in [&start, &end] {
            let Some((a, b, word)) = self.thesaurus_range_at(at) else {
                continue;
            };
            if !word.chars().any(|c| c.is_alphanumeric())
                || a.story != start.story
                || a.path != start.path
                || b.story != end.story
                || b.path != end.path
                || a.off < start.off
                || b.off > end.off
            {
                continue;
            }
            let beside = self.session.doc.para_at(&a).and_then(|p| {
                let head = p.text.get(start.off..a.off)?;
                let tail = p.text.get(b.off..end.off)?;
                Some(
                    head.chars()
                        .chain(tail.chars())
                        .all(|c| c.is_whitespace() || matches!(c, '’' | '‘' | '\'')),
                )
            });
            if beside == Some(true) {
                return Ok((a, b, word));
            }
        }
        Err("the selection is not a single word — click in one word, \
             or select just it, then look again"
            .into())
    }

    /// Thesaurus for the word at the caret (batch
    /// 37): run the engine's pure `review.thesaurus`
    /// and parse its answer strictly — a missing or
    /// mistyped field, a synonym that is not a
    /// string, or an answer for a different word
    /// than the one at the caret is an error, never
    /// a panel of invented replacements. The entry's
    /// `word` keeps the document's casing and the
    /// synonyms are dressed in it; the engine
    /// answers for its lower-cased form.
    /// Reading mutates nothing: no revision bump, no
    /// dirty flag, no undo step, selection unmoved.
    pub fn thesaurus(&mut self) -> Result<ThesaurusEntry, String> {
        let (a, _, word) = self.thesaurus_range()?;
        // The engine answers for the word at the
        // selection focus, which for a double-click
        // selection stands on the next word: the
        // focus stands inside the verified word for
        // the pure command and is restored after,
        // whatever the command answers.
        let before = self.session.sel.clone();
        self.session.sel = Selection {
            anchor: a.clone(),
            focus: a,
        };
        let answer = self.run("review.thesaurus", serde_json::json!({}));
        self.session.sel = before;
        let value = answer?;
        let answered = value
            .get("word")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "engine thesaurus omitted word".to_string())?;
        if answered != word.to_lowercase() {
            return Err(format!(
                "engine thesaurus answered for {answered:?}, not {word:?} — nothing shown"
            ));
        }
        let synonyms = value
            .get("synonyms")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| "engine thesaurus omitted synonyms".to_string())?
            .iter()
            .map(|synonym| {
                synonym
                    .as_str()
                    .map(|synonym| Self::synonym_in_case(&word, synonym))
                    .ok_or_else(|| "engine thesaurus synonym was not text".to_string())
            })
            .collect::<Result<Vec<String>, String>>()?;
        Ok(ThesaurusEntry { word, synonyms })
    }

    /// A synonym dressed in the replaced word's
    /// casing (batch 37): the engine's list is
    /// lower-case, so `Good` takes `Fine` and `GOOD`
    /// takes `FINE` — a sentence does not lose its
    /// capital to the panel. A mixed-case word keeps
    /// the synonym as listed; its casing carries no
    /// pattern to follow.
    fn synonym_in_case(word: &str, synonym: &str) -> String {
        let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
        if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
            return synonym.to_uppercase();
        }
        let mut chars = word.chars();
        let capitalized =
            chars.next().is_some_and(|c| c.is_uppercase()) && chars.all(|c| !c.is_uppercase());
        if capitalized {
            let mut synonym_chars = synonym.chars();
            return match synonym_chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + synonym_chars.as_str(),
                None => String::new(),
            };
        }
        synonym.to_string()
    }

    /// Replace the word at the caret with one of its
    /// synonyms (batch 37), returning the text as
    /// inserted. `expected` is the word the user saw
    /// and `synonym` must be one of its current
    /// synonyms exactly as offered (casing included)
    /// — both re-verified
    /// against the document as it now stands, so a
    /// stale panel can never replace a different
    /// word or insert text the engine did not offer.
    /// Exactly the word range is replaced: quotes
    /// around it and the space after it stand. The
    /// replacement is of that explicit range, not
    /// typing over a selection, so it does not
    /// follow the "Typing replaces selected text"
    /// preference: with that preference off, typed
    /// text goes in front of a selection and leaves
    /// it standing, which would leave the word
    /// behind its synonym (`‘finegood’`). The
    /// preference is set aside for this one
    /// replacement and restored exactly as found,
    /// on refusal too. One undo step restores the
    /// quoted word exactly; a protected document
    /// refuses through the engine guard and the
    /// selection the refusal found is the
    /// selection it leaves.
    pub fn apply_synonym(&mut self, expected: &str, synonym: &str) -> Result<String, String> {
        let entry = self.thesaurus()?;
        if entry.word != expected {
            return Err(format!(
                "the word at the caret is now {:?}, not {expected:?} — nothing changed",
                entry.word
            ));
        }
        if !entry.synonyms.iter().any(|s| s == synonym) {
            return Err(format!(
                "{synonym:?} is not a synonym the thesaurus offers for {expected:?} — \
                 nothing changed"
            ));
        }
        let (a, b, _) = self.thesaurus_range()?;
        let applied = synonym.to_string();
        let before = self.session.sel.clone();
        self.session.sel = Selection {
            anchor: a,
            focus: b,
        };
        // The same replacement the engine's own
        // context menu makes: select the explicit
        // word range, insert raw so the synonym
        // stands exactly as offered, in the replaced
        // word's format. `text.insert` is the
        // keyboard's route and honours the
        // typing-replaces-selection preference, so
        // that preference stands aside for this
        // replacement only — a panel click is not
        // typing — and is restored before either
        // outcome returns, never left flipped.
        let typing_replaces = self.session.prefs.typing_replaces_selection;
        self.session.prefs.typing_replaces_selection = true;
        let replaced = self.run(
            "text.insert",
            serde_json::json!({ "text": applied, "raw": true }),
        );
        self.session.prefs.typing_replaces_selection = typing_replaces;
        match replaced {
            Ok(_) => Ok(applied),
            Err(e) => {
                self.session.sel = before;
                Err(e)
            }
        }
    }

    /// Theme state for the panel (batch 38): run
    /// the engine's pure `design.themes` and parse
    /// its answer strictly — a list that is not a
    /// non-empty array of distinct non-empty names
    /// is an error the panel shows, never a list
    /// invented in the bridge. The current name,
    /// theme fonts, and accent are read from the
    /// document as it stands. Reading mutates
    /// nothing: no revision bump, no dirty flag, no
    /// undo step, selection unmoved.
    pub fn themes(&mut self) -> Result<ThemeState, String> {
        let value = self.run("design.themes", serde_json::json!({}))?;
        let themes = value
            .as_array()
            .ok_or_else(|| "engine theme list was not a list".to_string())?
            .iter()
            .map(|theme| {
                theme
                    .as_str()
                    .filter(|name| !name.trim().is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| "engine theme name was not text".to_string())
            })
            .collect::<Result<Vec<String>, String>>()?;
        if themes.is_empty() {
            return Err("engine theme list was empty".into());
        }
        let mut seen = HashSet::new();
        if themes.iter().any(|name| !seen.insert(name)) {
            return Err("engine theme list named a theme twice".into());
        }
        // The Colours/Fonts choices come from the
        // engine's own theme table (batch 50),
        // cross-checked name for name, in order,
        // against the list command's answer: a
        // table that disagreed with the list the
        // panel shows is an error, never a row
        // offering a pair or colour under a name
        // the engine does not carry it for.
        let table = wordcraft_engine::cmd::design::THEMES;
        if table.len() != themes.len()
            || table
                .iter()
                .zip(&themes)
                .any(|(entry, name)| entry.0 != name)
        {
            return Err("engine theme table disagrees with its theme list".into());
        }
        let choices = table
            .iter()
            .map(|entry| ThemeChoice {
                name: entry.0.to_string(),
                heading_font: entry.1.to_string(),
                body_font: entry.2.to_string(),
                accent: (u32::from(entry.3[0].0) << 16)
                    | (u32::from(entry.3[0].1) << 8)
                    | u32::from(entry.3[0].2),
            })
            .collect();
        let settings = &self.session.doc.settings;
        Ok(ThemeState {
            current: settings.theme_name.clone(),
            themes,
            heading_font: settings.major_font.clone(),
            body_font: settings.minor_font.clone(),
            accent: settings
                .theme_colors
                .get(4)
                .map(|c| (u32::from(c.0) << 16) | (u32::from(c.1) << 8) | u32::from(c.2)),
            choices,
            style_sets: STYLE_SETS
                .iter()
                .map(|(id, label)| StyleSetChoice {
                    id: id.to_string(),
                    label: label.to_string(),
                })
                .collect(),
        })
    }

    /// Apply one built-in theme (batch 38, engine
    /// `design.theme`), returning whether anything
    /// changed. `name` must stand exactly in the
    /// engine's list as read now — a stale panel, a
    /// case variant, or free text is refused with
    /// nothing changed, so a click can never apply
    /// a theme the panel did not show. Applying the
    /// theme the document already carries is an
    /// honest no-op (`Ok(false)`): no revision
    /// bump, no dirty flag, no undo step, and no
    /// silent overwrite of style fonts or accent
    /// colours tweaked since the theme was picked
    /// (re-applying to reset those tweaks is not
    /// offered). A real apply is one undo step: the
    /// engine sets the theme name, heading/body
    /// theme fonts, and accent colours, and
    /// rewrites the fonts the document's styles
    /// carry (custom styles included; a style that
    /// inherits follows the document default, which
    /// also moves) and the heading styles' accent
    /// colour to match — direct run
    /// formatting stands. A protected document
    /// refuses through the engine guard. The
    /// selection does not move.
    pub fn apply_theme(&mut self, name: &str) -> Result<bool, String> {
        let state = self.themes()?;
        if !state.themes.iter().any(|theme| theme == name) {
            return Err(format!(
                "{name:?} is not a built-in theme the panel offers — nothing changed"
            ));
        }
        if state.current == name {
            return Ok(false);
        }
        self.design_act("design.theme", serde_json::json!({ "name": name }))?;
        // The engine sets the name it applied; if it
        // reports another, say so plainly — the
        // document did change, so this must never
        // read as a refusal that changed nothing.
        let now = self.session.doc.settings.theme_name.clone();
        if now != name {
            return Err(format!(
                "the engine applied a theme but reports the current theme as {now:?}, \
                 not {name:?} — reload the panel"
            ));
        }
        Ok(true)
    }

    /// Run one design-formatting command
    /// (batch 50) and judge whether it changed
    /// the document: direct session run, not
    /// `run`, because whether this is a mutation
    /// at all is exactly what is being judged —
    /// a choice that already stands whole (the
    /// accent and every heading colour it would
    /// set, the font pair and every style font,
    /// the style set as the document already
    /// carries it) is an honest no-op with no
    /// revision bump, no dirty flag, and no undo
    /// step, while a real change gets the normal
    /// mutation bookkeeping as one undo step.
    /// A real change forgets the navigated
    /// tracked change, as `run` does for a
    /// mutating non-navigation command; a no-op
    /// keeps it.
    ///
    /// Shaded legibility (Dot PR #67 P2): the
    /// engine's style-set overlay shades
    /// Heading 1 in the accent with readable text,
    /// then its accent re-apply recolours the
    /// heading text to that same accent —
    /// glyph on identical fill, unreadable.
    /// The correction stands inside the same
    /// act, before the no-op judgement, so one
    /// undo step restores the previous
    /// appearance whole: a shaded Heading 1
    /// (shading standing at the accent with
    /// white text, or the Shaded set just
    /// applied) keeps its shading at the accent
    /// as it now stands and its text white,
    /// across colours, fonts, theme, and set
    /// re-applies alike. A set that clears the
    /// shading clears the correction with it,
    /// and a user's own shading at another
    /// colour is never moved.
    /// The readable foreground on a shading
    /// colour (Dot PR #67 P2): black or white,
    /// whichever contrasts more against the
    /// shading by WCAG relative luminance — a
    /// white or pale imported accent takes black
    /// text, never white on white.
    fn readable_on(
        shading: wordcraft_engine::doc::props::Rgb,
    ) -> wordcraft_engine::doc::props::Rgb {
        let luminance = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let l = 0.2126 * luminance(shading.0)
            + 0.7152 * luminance(shading.1)
            + 0.0722 * luminance(shading.2);
        if (1.05 / (l + 0.05)) >= ((l + 0.05) / 0.05) {
            wordcraft_engine::doc::props::Rgb::WHITE
        } else {
            wordcraft_engine::doc::props::Rgb(0, 0, 0)
        }
    }

    fn design_act(&mut self, id: &str, params: serde_json::Value) -> Result<bool, String> {
        self.note_merge_preview_history();
        let before_doc = self.session.doc.clone();
        let before_sel = self.session.sel.clone();
        let before_target = self.change_target.clone();
        let shaded_standing = {
            let settings = &self.session.doc.settings;
            let accent = settings.theme_colors.get(4).copied();
            self.session.doc.styles.get("Heading1").is_some_and(|st| {
                st.para.shading.is_some()
                    && st.para.shading == accent
                    && st.para.shading.is_some_and(|shading| {
                        st.chr.color
                            == Some(wordcraft_engine::doc::props::TextColor::Rgb(
                                Self::readable_on(shading),
                            ))
                    })
            })
        };
        // The whole edit state as it stands
        // (Dot PR #67 P2): the engine judges
        // history/dirty from its intermediate
        // state, before the shaded correction
        // below, so a final no-op must restore
        // undo/redo/dirty exactly — never leave
        // a visually empty undo step or eat redo.
        let snapshot = self.session.edit_snapshot();
        if let Err(e) = self.session.run(id, &params) {
            if self.session.sel != before_sel {
                self.change_target = None;
            }
            return Err(e.to_string());
        }
        if shaded_standing
            || (id == "design.styleSet"
                && params.get("name").and_then(serde_json::Value::as_str) == Some("shaded"))
        {
            let accent = self.session.doc.settings.theme_colors.get(4).copied();
            let styles = std::sync::Arc::make_mut(&mut self.session.doc.styles);
            if let Some(heading) = styles.get_mut("Heading1")
                && heading.para.shading.is_some()
            {
                if shaded_standing && let Some(accent) = accent {
                    heading.para.shading = Some(accent);
                }
                if let Some(shading) = heading.para.shading {
                    heading.chr.color = Some(wordcraft_engine::doc::props::TextColor::Rgb(
                        Self::readable_on(shading),
                    ));
                }
            }
        }
        if before_doc.same_content(&self.session.doc) && self.session.sel == before_sel {
            // Nothing stood differently: restore
            // the whole edit state (undo, redo,
            // dirty) the engine may have moved
            // judging its intermediate state, and
            // the navigated change target stands
            // too, as on the current-theme no-op.
            self.session.restore(snapshot);
            self.change_target = before_target;
            return Ok(false);
        }
        self.change_target = None;
        self.finish_mutation();
        if self.session.sel != before_sel {
            return Err("the engine applied the design choice but moved the \
                 selection — reload the panel"
                .into());
        }
        Ok(true)
    }

    /// Apply one built-in theme's colours alone
    /// (batch 50, engine `design.themeColors`):
    /// the heading and intense styles' accent
    /// colour and the document's first accent
    /// slot move to that theme's accent; the
    /// theme name and fonts stand as they were,
    /// so a document can carry Studio colours
    /// under the Craft name and the heading says
    /// both. `name` must stand exactly in the
    /// engine's list as read now. Returns whether
    /// anything changed; a protected document
    /// refuses through the engine guard.
    pub fn apply_theme_colors(&mut self, name: &str) -> Result<bool, String> {
        let state = self.themes()?;
        let Some(choice) = state.choices.iter().find(|c| c.name == name) else {
            return Err(format!(
                "{name:?} is not a built-in theme the panel offers — nothing changed"
            ));
        };
        let accent = choice.accent;
        let changed = self.design_act("design.themeColors", serde_json::json!({ "name": name }))?;
        let now = self.themes()?;
        if now.accent != Some(accent)
            || now.current != state.current
            || now.heading_font != state.heading_font
            || now.body_font != state.body_font
        {
            return Err(format!(
                "the engine applied the {name:?} colours but the accent,                  theme, or fonts do not stand as the act left them —                  reload the panel"
            ));
        }
        Ok(changed)
    }

    /// Apply one built-in theme's font pair alone
    /// (batch 50, engine `design.themeFonts`):
    /// the heading/body theme fonts, the document
    /// default, and the styles' fonts move to
    /// that pair; the theme name and accent stand
    /// as they were. The pair must stand exactly
    /// as one the panel offers, heading and body
    /// together — a pair the panel never showed
    /// is refused with nothing changed, so a
    /// stale row cannot set fonts it did not
    /// name. Returns whether anything changed.
    pub fn apply_theme_fonts(&mut self, heading: &str, body: &str) -> Result<bool, String> {
        let state = self.themes()?;
        if !state
            .choices
            .iter()
            .any(|c| c.heading_font == heading && c.body_font == body)
        {
            return Err(format!(
                "heading {heading:?} with body {body:?} is not a font pair                  the panel offers — nothing changed"
            ));
        }
        let changed = self.design_act(
            "design.themeFonts",
            serde_json::json!({ "heading": heading, "body": body }),
        )?;
        let now = self.themes()?;
        if now.heading_font != heading
            || now.body_font != body
            || now.current != state.current
            || now.accent != state.accent
        {
            return Err(
                "the engine applied the font pair but the fonts, theme,                  or accent do not stand as the act left them — reload                  the panel"
                    .into(),
            );
        }
        Ok(changed)
    }

    /// Apply one style set (batch 50, engine
    /// `design.styleSet`): the engine overlays
    /// the set's built-in style definitions onto
    /// the document — custom styles stand, a
    /// built-in style's own tweaks are replaced
    /// by the set's definition — then re-applies
    /// the standing theme fonts and accent, so
    /// the theme name, fonts, and accent stand
    /// as they were. The document records no
    /// standing style-set name, so this is an
    /// act, never a checked state; applying the
    /// set the document already carries whole is
    /// still an honest no-op. `id` must stand
    /// exactly in the offered list.
    pub fn apply_style_set(&mut self, id: &str) -> Result<bool, String> {
        if !STYLE_SETS.iter().any(|(offered, _)| *offered == id) {
            return Err(format!(
                "{id:?} is not a style set the panel offers — nothing changed"
            ));
        }
        let state = self.themes()?;
        let changed = self.design_act("design.styleSet", serde_json::json!({ "name": id }))?;
        let now = self.themes()?;
        if now.current != state.current
            || now.heading_font != state.heading_font
            || now.body_font != state.body_font
            || now.accent != state.accent
        {
            return Err(format!(
                "the engine applied the {id:?} style set but the theme,                  fonts, or accent do not stand as they stood — reload                  the panel"
            ));
        }
        // The set's defining mark, held to the
        // styles as they now stand: a set that
        // reports applied but leaves no mark is a
        // report, never a silent success. The
        // accent re-apply runs after the overlay,
        // so heading colour is the accent's, not
        // the set's, wherever both would set it.
        let styles = &self.session.doc.styles;
        let heading = styles.get("Heading1");
        let title = styles.get("Title");
        let marked = match id {
            "basic" => heading.is_some_and(|st| st.chr.bold == Some(true)),
            "lines" => heading
                .is_some_and(|st| st.para.borders.as_ref().is_some_and(|b| b.bottom.is_some())),
            "shaded" => heading.is_some_and(|st| st.para.shading.is_some()),
            "casual" => heading.is_some_and(|st| st.chr.italic == Some(true)),
            "centered" => heading
                .is_some_and(|st| st.para.align == Some(wordcraft_engine::doc::Align::Center)),
            "minimalist" => heading.is_some_and(|st| st.chr.caps == Some(true)),
            "title" => title.is_some_and(|st| st.chr.size == Some(36.0)),
            // Default is the plain built-in sheet:
            // no set mark stands on Heading 1 —
            // not Casual's italic, Shaded's
            // shading, Lines' bottom border, or
            // Centered's alignment (Dot PR #67 P3).
            _ => heading.is_some_and(|st| {
                st.chr.caps != Some(true)
                    && st.chr.italic != Some(true)
                    && st.para.shading.is_none()
                    && st.para.align != Some(wordcraft_engine::doc::Align::Center)
                    && !st.para.borders.as_ref().is_some_and(|b| b.bottom.is_some())
            }),
        };
        if !marked {
            return Err(format!(
                "the engine applied the {id:?} style set but its mark                  does not stand on the styles — reload the panel"
            ));
        }
        Ok(changed)
    }

    /// Parse one Organizer style list strictly
    /// (batch 39): an array of records with a
    /// non-empty id and name, one of the engine's
    /// four kinds, and a built-in flag, no id
    /// twice. Anything else is an error the panel
    /// shows, never a list repaired in the bridge.
    fn parse_organizer_styles(
        value: Option<&serde_json::Value>,
        whose: &str,
    ) -> Result<Vec<OrganizerStyle>, String> {
        let list = value
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| format!("engine {whose} style list was not a list"))?;
        let mut styles = Vec::with_capacity(list.len());
        let mut seen = HashSet::new();
        for entry in list {
            let text = |key: &str| {
                entry
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            };
            let id = text("id")
                .filter(|id| !id.is_empty())
                .ok_or_else(|| format!("engine {whose} style had no id"))?;
            if !seen.insert(id.clone()) {
                return Err(format!(
                    "engine {whose} style list named style {id:?} twice"
                ));
            }
            let name = text("name")
                .filter(|name| !name.trim().is_empty())
                .ok_or_else(|| format!("engine {whose} style {id:?} had no name"))?;
            let kind = text("type")
                .filter(|kind| {
                    matches!(
                        kind.as_str(),
                        "paragraph" | "character" | "table" | "numbering"
                    )
                })
                .ok_or_else(|| format!("engine {whose} style {id:?} had no known kind"))?;
            let built_in = entry
                .get("builtIn")
                .and_then(serde_json::Value::as_bool)
                .ok_or_else(|| format!("engine {whose} style {id:?} had no built-in flag"))?;
            styles.push(OrganizerStyle {
                id,
                name,
                kind,
                built_in,
            });
        }
        Ok(styles)
    }

    /// Parse a style-copy report strictly
    /// (batch 39): the three name lists the engine
    /// reports, each an array of names. A report
    /// that does not stand as that refuses, and
    /// the caller restores the snapshot it ran
    /// under, so the refusal's "nothing changed"
    /// stands.
    fn parse_style_copy_report(value: &serde_json::Value) -> Result<StyleCopyReport, String> {
        let names = |key: &str| {
            value
                .get(key)
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| {
                    format!(
                        "the engine's copy report had no {key:?} list — \
                         reload the panel; nothing changed"
                    )
                })?
                .iter()
                .map(|name| {
                    name.as_str().map(str::to_string).ok_or_else(|| {
                        "the engine's copy report named a non-text style — \
                         reload the panel; nothing changed"
                            .to_string()
                    })
                })
                .collect::<Result<Vec<String>, String>>()
        };
        Ok(StyleCopyReport {
            added: names("added")?,
            replaced: names("replaced")?,
            skipped: names("skipped")?,
        })
    }

    /// A template / organizer path as the panel
    /// may act on it (batch 39): trimmed, non-empty,
    /// and no longer than the engine itself takes.
    /// Refused here, before any command runs, so a
    /// bad path cannot dirty or checkpoint.
    fn checked_template_path(path: &str) -> Result<&str, String> {
        let path = path.trim();
        if path.is_empty() {
            return Err("type or browse for a template or document path first — \
                 nothing changed"
                .into());
        }
        if path.len() > 32 * 1024 {
            return Err("that path is too long — nothing changed".into());
        }
        Ok(path)
    }

    /// Templates state for the panel (batch 39):
    /// run the engine's pure `tools.templates` and
    /// `styles.organizer` and parse both answers
    /// strictly. The attached reference stands
    /// exactly as the document stores it — reading
    /// it never reads the file it names, and the
    /// auto-update flag is reported as stored, not
    /// acted on. Reading mutates nothing: no
    /// revision bump, no dirty flag, no undo step,
    /// selection unmoved.
    pub fn templates_state(&mut self) -> Result<TemplateState, String> {
        let value = self.run("tools.templates", serde_json::json!({}))?;
        let attached = match value.get("template") {
            Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(path)) => Some(path.clone()),
            _ => return Err("engine template state named no template".into()),
        };
        let link_styles = value
            .get("linkStyles")
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(|| "engine template state had no auto-update flag".to_string())?;
        let organizer = self.run("styles.organizer", serde_json::json!({}))?;
        let document_styles = Self::parse_organizer_styles(organizer.get("document"), "document")?;
        if document_styles.is_empty() {
            return Err("engine document style list was empty".into());
        }
        Ok(TemplateState {
            attached,
            link_styles,
            document_styles,
        })
    }

    /// List another file's styles (batch 39,
    /// engine `styles.organizer`): the one read
    /// that opens the named file, on the user's
    /// explicit ask. The bridge reads the file's
    /// bytes once — resolved by the engine's own
    /// local-path rule, so a relative reference
    /// stands against this document's folder and
    /// a network or non-local reference refuses
    /// exactly as the engine refuses it, and read
    /// through the engine's own capped document
    /// read (`io::read_document`: a regular file
    /// of at most 2 GB inside the automation read
    /// root, never a raw uncapped read a pipe or
    /// device could block or outgrow) — and the
    /// engine lists the styles from those bytes
    /// (its `data` parameter), which stand with
    /// the listing as its snapshot. A missing,
    /// unreadable, oversize, non-local, or
    /// style-less file refuses, and this document
    /// is untouched either way — no revision,
    /// dirty flag, undo step, or selection move.
    pub fn organizer_file(&mut self, path: &str) -> Result<OrganizerFile, String> {
        let path = Self::checked_template_path(path)?;
        let resolved =
            wordcraft_engine::cmd::templates::local_path(path, self.session.path.as_deref())
                .ok_or_else(|| format!("`{path}` is not a local file"))?;
        // The engine's own extension rule, checked
        // before the read so a typed text file is
        // refused without being read whole.
        let ext = resolved
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "" | "txt" | "text") {
            return Err(format!(
                "`{path}` is not a document or template with styles"
            ));
        }
        let snapshot = wordcraft_engine::io::read_document(&resolved)
            .map_err(|e| format!("could not read {path:?}: {e} — nothing changed"))?;
        let value = self.run(
            "styles.organizer",
            serde_json::json!({
                "path": path,
                "data": wordcraft_engine::cmd::insert::base64_encode(&snapshot),
            }),
        )?;
        let file = value
            .get("file")
            .ok_or_else(|| "engine organizer listed no file".to_string())?;
        let listed = file
            .get("path")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "engine organizer file named no path".to_string())?;
        if listed != path {
            return Err(format!(
                "the engine listed {listed:?}, not {path:?} — reload the panel"
            ));
        }
        Ok(OrganizerFile {
            path: path.to_string(),
            styles: Self::parse_organizer_styles(file.get("styles"), "file")?,
            snapshot: Arc::new(snapshot),
        })
    }

    /// Attach a template reference (batch 39,
    /// engine `tools.attachTemplate`), returning
    /// whether anything changed. Attaching records
    /// the reference only: the file is not read
    /// and no style moves until Update styles
    /// runs — so a path that does not exist yet
    /// attaches exactly as typed, and the panel
    /// says so. Attaching the reference that
    /// already stands is an honest no-op. One
    /// undo step; the selection does not move; a
    /// protected document refuses through the
    /// engine guard.
    pub fn attach_template(&mut self, path: &str) -> Result<bool, String> {
        let path = Self::checked_template_path(path)?;
        if self.templates_state()?.attached.as_deref() == Some(path) {
            return Ok(false);
        }
        self.run("tools.attachTemplate", serde_json::json!({ "path": path }))?;
        let now = self.session.doc.settings.attached_template.clone();
        if now.as_deref() != Some(path) {
            return Err(format!(
                "the engine attached a template but reports {now:?}, not \
                 {path:?} — reload the panel"
            ));
        }
        Ok(true)
    }

    /// Detach the template reference (batch 39,
    /// engine `tools.detachTemplate`), returning
    /// whether anything changed: the reference
    /// goes and the auto-update flag goes with it
    /// (the engine's rule); the document's styles
    /// stand exactly as they are. Nothing attached
    /// and no flag is an honest no-op. One undo
    /// step; selection unmoved.
    pub fn detach_template(&mut self) -> Result<bool, String> {
        let state = self.templates_state()?;
        if state.attached.is_none() && !state.link_styles {
            return Ok(false);
        }
        self.run("tools.detachTemplate", serde_json::json!({}))?;
        let settings = &self.session.doc.settings;
        if settings.attached_template.is_some() || settings.link_styles {
            return Err("the engine detached the template but a reference or the \
                 auto-update flag still stands — reload the panel"
                .into());
        }
        Ok(true)
    }

    /// Set "automatically update document styles"
    /// (batch 39, engine `tools.linkStyles`),
    /// returning whether anything changed. The
    /// flag is stored with the document; neither
    /// setting it nor opening the document reads
    /// the template — only Update styles does, on
    /// the user's explicit click. Setting the
    /// value that already stands is an honest
    /// no-op. One undo step; selection unmoved.
    pub fn set_link_styles(&mut self, on: bool) -> Result<bool, String> {
        if self.templates_state()?.link_styles == on {
            return Ok(false);
        }
        self.run("tools.linkStyles", serde_json::json!({ "value": on }))?;
        if self.session.doc.settings.link_styles != on {
            return Err("the engine set the auto-update flag but reports it the \
                 other way — reload the panel"
                .into());
        }
        Ok(true)
    }

    /// Update this document's styles from the
    /// attached template (batch 39, engine
    /// `tools.updateStyles`): the explicit read of
    /// the attached file. Every template style
    /// copies in — same-name styles replaced, new
    /// ones added, kind mismatches skipped — and
    /// the document defaults follow the template's.
    /// No template attached refuses here, before
    /// anything is read. A template that cannot
    /// be read is the engine's refusal with
    /// nothing changed, and a copied style whose
    /// base's name this document carries as
    /// another kind refuses the whole update the
    /// same way (see `run_style_copy`). One undo
    /// step; selection unmoved; a protected
    /// document refuses through the engine guard.
    pub fn update_styles_from_template(&mut self) -> Result<StyleCopyReport, String> {
        if self.templates_state()?.attached.is_none() {
            return Err("no template is attached — attach one first; nothing changed".into());
        }
        self.run_style_copy("tools.updateStyles", serde_json::json!({}))
    }

    /// Copy one style from a listed file into
    /// this document (batch 39, engine
    /// `styles.copyFrom`): `style` is the whole
    /// row the panel showed, verified against
    /// the listing it was shown in, and the copy
    /// runs from that listing's snapshot bytes —
    /// the file itself is not re-read, so what
    /// copies is exactly what was listed, even
    /// if the file has changed or gone since;
    /// listing again picks up a changed file. A
    /// row that does not stand in the listing
    /// refuses with nothing changed. The copy
    /// replaces this document's same-name style
    /// of the same kind or adds it; the bases it
    /// needs and its linked half come along, and
    /// the report names all of them. One undo
    /// step; selection unmoved.
    pub fn copy_style_from(
        &mut self,
        file: &OrganizerFile,
        style: &OrganizerStyle,
    ) -> Result<StyleCopyReport, String> {
        if !file.styles.iter().any(|listed| listed == style) {
            return Err(format!(
                "style {:?} does not stand in {:?} as shown — \
                 reload the panel; nothing changed",
                style.name, file.path
            ));
        }
        let path = Self::checked_template_path(&file.path)?;
        self.run_style_copy(
            "styles.copyFrom",
            serde_json::json!({
                "path": path,
                "data": wordcraft_engine::cmd::insert::base64_encode(&file.snapshot),
                "styles": [style.id],
            }),
        )
    }

    /// Run one style-copy command (batch 39,
    /// `styles.copyFrom` / `tools.updateStyles`)
    /// and hold it to its report: the command
    /// runs on the session directly under a
    /// snapshot, and a report that does not
    /// stand as the three name lists — or a copy
    /// that leaves a copied style based on a
    /// style of another kind — restores the
    /// exact document, selection, and history
    /// and refuses with nothing changed. That
    /// base-kind conflict is the dependency the
    /// engine's report cannot name: a copied
    /// style whose base's name this document
    /// already carries as another kind (a
    /// paragraph "Callout" based on "Box" where
    /// this document's "Box" is a character
    /// style) would otherwise stand based on
    /// that wrong-kind style, unreported, its
    /// real base never brought along. Refusing
    /// whole — rename or delete the conflicting
    /// style first — keeps the report honest.
    /// A standing copy is one undo step, booked
    /// once on its final state.
    fn run_style_copy(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<StyleCopyReport, String> {
        let snapshot = self.session.edit_snapshot();
        let change_target = self.change_target.clone();
        let value = match self.session.run(id, &params) {
            Ok(value) => value,
            Err(e) => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                return Err(e.to_string());
            }
        };
        let report = match Self::parse_style_copy_report(&value) {
            Ok(report) => report,
            Err(e) => {
                self.session.restore(snapshot);
                self.change_target = change_target;
                return Err(e);
            }
        };
        if let Some(conflict) = self.base_kind_conflict(&report) {
            self.session.restore(snapshot);
            self.change_target = change_target;
            return Err(conflict);
        }
        self.change_target = None;
        self.finish_mutation();
        Ok(report)
    }

    /// The first copied style (batch 39) the
    /// report names as added or replaced that
    /// now stands based on a style of another
    /// kind, as the refusal that names both —
    /// `None` when every copied style's base
    /// stands as its own kind or not at all.
    /// Only the styles this copy touched are
    /// judged; a base conflict the document
    /// already carried elsewhere is not this
    /// copy's to refuse.
    fn base_kind_conflict(&self, report: &StyleCopyReport) -> Option<String> {
        let kind_name = |kind: wordcraft_engine::doc::StyleKind| match kind {
            wordcraft_engine::doc::StyleKind::Paragraph => "paragraph",
            wordcraft_engine::doc::StyleKind::Character => "character",
            wordcraft_engine::doc::StyleKind::Table => "table",
            wordcraft_engine::doc::StyleKind::Numbering => "numbering",
        };
        let styles = &self.session.doc.styles.styles;
        report
            .added
            .iter()
            .chain(&report.replaced)
            .filter_map(|name| {
                styles
                    .iter()
                    .find(|style| style.name.eq_ignore_ascii_case(name))
            })
            .find_map(|style| {
                let base = style
                    .based_on
                    .as_deref()
                    .and_then(|id| self.session.doc.styles.get(id))?;
                (base.kind != style.kind).then(|| {
                    format!(
                        "style {:?} is based on {:?}, but this document's \
                         {:?} is a {} style — nothing changed; rename or \
                         delete that style first, then try again",
                        style.name,
                        base.name,
                        base.name,
                        kind_name(base.kind)
                    )
                })
            })
    }

    /// The document style a panel row names, as
    /// it stands now (batch 39): the whole row
    /// must still stand exactly — id, name, kind,
    /// built-in flag — or the act refuses with
    /// nothing changed. Rename and delete share
    /// this gate so neither can land on a style
    /// the panel did not show.
    fn verified_document_style(&mut self, style: &OrganizerStyle, act: &str) -> Result<(), String> {
        let state = self.templates_state()?;
        if state.document_styles.iter().any(|listed| listed == style) {
            Ok(())
        } else {
            Err(format!(
                "style {:?} no longer stands as shown — reload the panel; \
                 nothing {act}",
                style.name
            ))
        }
    }

    /// Rename a custom style (batch 39, engine
    /// `styles.rename`), returning whether
    /// anything changed. The row is re-verified
    /// as it stands now; a built-in style, an
    /// empty or overlong name, and a name another
    /// style already carries (any casing) refuse
    /// with nothing changed. Renaming to the name
    /// that already stands is an honest no-op.
    /// The style's id — and every paragraph using
    /// it — stands; only the name moves. One undo
    /// step; selection unmoved.
    pub fn rename_style(&mut self, style: &OrganizerStyle, new_name: &str) -> Result<bool, String> {
        self.verified_document_style(style, "renamed")?;
        if style.built_in {
            return Err(format!(
                "{:?} is a built-in style and can't be renamed — nothing changed",
                style.name
            ));
        }
        let new_name = new_name.trim();
        if new_name.is_empty() || new_name.chars().count() > 253 {
            return Err("a style name has 1 to 253 characters — nothing changed".into());
        }
        if new_name == style.name {
            return Ok(false);
        }
        let state = self.templates_state()?;
        if state
            .document_styles
            .iter()
            .any(|other| other.id != style.id && other.name.eq_ignore_ascii_case(new_name))
        {
            return Err(format!(
                "a style named {new_name:?} already exists — nothing changed"
            ));
        }
        let value = self.run(
            "styles.rename",
            serde_json::json!({ "style": style.id, "name": new_name }),
        )?;
        let renamed = value.get("id").and_then(serde_json::Value::as_str);
        let named = value.get("name").and_then(serde_json::Value::as_str);
        if renamed != Some(style.id.as_str()) || named != Some(new_name) {
            return Err(format!(
                "the engine renamed a style but reports {renamed:?} as \
                 {named:?}, not {:?} as {new_name:?} — reload the panel",
                style.id
            ));
        }
        Ok(true)
    }

    /// Delete a custom style (batch 39, engine
    /// `styles.delete`): the row is re-verified as
    /// it stands now and a built-in style refuses
    /// with nothing changed. A linked partner
    /// goes with its style; paragraphs and runs
    /// using a deleted style fall back to its
    /// base style of the same kind, or no style,
    /// and the report says how many were
    /// restyled. One undo step restores the style
    /// and its uses; selection unmoved.
    pub fn delete_style(&mut self, style: &OrganizerStyle) -> Result<StyleDeleteReport, String> {
        self.verified_document_style(style, "deleted")?;
        if style.built_in {
            return Err(format!(
                "{:?} is a built-in style and can't be deleted — nothing changed",
                style.name
            ));
        }
        let value = self.run("styles.delete", serde_json::json!({ "style": style.id }))?;
        let deleted = value
            .get("deleted")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| {
                "the engine deleted a style but its report named none — \
                 reload the panel"
                    .to_string()
            })?
            .iter()
            .map(|id| {
                id.as_str().map(str::to_string).ok_or_else(|| {
                    "the engine deleted a style but its report named a \
                     non-text id — reload the panel"
                        .to_string()
                })
            })
            .collect::<Result<Vec<String>, String>>()?;
        if !deleted.iter().any(|id| id == &style.id) {
            return Err(format!(
                "the engine deleted {deleted:?}, not {:?} — reload the panel",
                style.id
            ));
        }
        let restyled = value
            .get("restyled")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| {
                "the engine deleted a style but its report counted no \
                 restyled paragraphs — reload the panel"
                    .to_string()
            })?;
        Ok(StyleDeleteReport { deleted, restyled })
    }

    /// Most building blocks one list shows
    /// (batch 40): a glossary or session past
    /// this refuses as a whole, named — never a
    /// list silently truncated to fit the panel.
    const MAX_BUILDING_BLOCKS: usize = 10_000;

    /// Building blocks for the panel (batch 40):
    /// this session's blocks and this document's
    /// entries in `gallery`, read from the
    /// engine's own stores (see
    /// [`BuildingBlocksState`] for why the
    /// listing command does not run to read).
    /// Reading mutates nothing: no revision
    /// bump, no dirty flag, no undo step,
    /// selection unmoved, and a protected
    /// document still lists. Session rows stand
    /// in both galleries (the engine keeps one
    /// session store and looks there first for
    /// either); document rows are this gallery's
    /// entries in file order, duplicates and
    /// unnamed entries as the file carries them.
    pub fn building_blocks_state(
        &self,
        gallery: BuildingBlockGallery,
    ) -> Result<BuildingBlocksState, String> {
        if self.session.building_blocks.len() > Self::MAX_BUILDING_BLOCKS {
            return Err(format!(
                "this session carries {} building blocks, more than the \
                 {} the panel lists — nothing changed",
                self.session.building_blocks.len(),
                Self::MAX_BUILDING_BLOCKS
            ));
        }
        let session = self
            .session
            .building_blocks
            .keys()
            .map(|name| BuildingBlockRow {
                name: name.clone(),
                gallery,
                where_: BuildingBlockWhere::Session,
                category: String::new(),
                description: String::new(),
            })
            .collect();
        let document: Vec<BuildingBlockRow> = self
            .session
            .doc
            .glossary
            .iter()
            .filter(|entry| entry.gallery == gallery.glossary_gallery())
            .map(|entry| BuildingBlockRow {
                name: entry.name.clone(),
                gallery,
                where_: BuildingBlockWhere::Document,
                category: entry.category.clone(),
                description: entry.description.clone(),
            })
            .collect();
        if document.len() > Self::MAX_BUILDING_BLOCKS {
            return Err(format!(
                "this document's {} gallery carries {} building blocks, \
                 more than the {} the panel lists — nothing changed",
                gallery.label(),
                document.len(),
                Self::MAX_BUILDING_BLOCKS
            ));
        }
        Ok(BuildingBlocksState {
            gallery,
            session,
            document,
            has_selection: self.has_selection(),
        })
    }

    /// A building-block name as the panel may
    /// save it (batch 40): trimmed, 1–255
    /// characters, no control characters. The
    /// engine stores a session name exactly as
    /// typed — an empty or whitespace name would
    /// stand unfindable in the list — so the
    /// check stands here, before any command
    /// runs, and the trimmed name is the name
    /// stored and reported.
    fn checked_building_block_name(name: &str) -> Result<&str, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 255 || name.chars().any(char::is_control) {
            return Err("a building block name has 1 to 255 characters and no \
                 control characters — nothing changed"
                .into());
        }
        Ok(name)
    }

    /// Parse a building-block command's answer
    /// strictly (batch 40): the `parts` and
    /// `document` name lists, each an array of
    /// names, `parts` naming nothing twice and
    /// every document name standing in it. The
    /// answer is checked after the act it
    /// reports, so a report that does not stand
    /// says the act may have landed and to
    /// reload — never "nothing changed" over a
    /// change that happened.
    fn parse_building_block_answer(
        value: &serde_json::Value,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let names = |key: &str| {
            value
                .get(key)
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| {
                    format!(
                        "the engine's building-block answer had no {key:?} \
                         list — the act may have landed; reload the panel"
                    )
                })?
                .iter()
                .map(|name| {
                    name.as_str().map(str::to_string).ok_or_else(|| {
                        "the engine's building-block answer named a non-text \
                         block — the act may have landed; reload the panel"
                            .to_string()
                    })
                })
                .collect::<Result<Vec<String>, String>>()
        };
        let parts = names("parts")?;
        let document = names("document")?;
        let mut seen = HashSet::new();
        if parts.iter().any(|name| !seen.insert(name)) {
            return Err("the engine's building-block answer named a block twice — \
                 the act may have landed; reload the panel"
                .into());
        }
        if document.iter().any(|name| !seen.contains(name)) {
            return Err("the engine's building-block answer listed a document \
                 block outside its parts — the act may have landed; \
                 reload the panel"
                .into());
        }
        Ok((parts, document))
    }

    /// Run one building-block command (batch 40)
    /// and hold it to its answer: an act that
    /// changes the document (insert, a document
    /// save or delete) runs through the bridge's
    /// own command route, so layout, revision,
    /// and the navigated-change target bookkeep
    /// as for every edit; a session-only save or
    /// delete changes no document, so it runs on
    /// the session directly and books no revision
    /// bump, dirty flag, or undo step — the
    /// engine's own no-op for an unchanged
    /// document, kept honest in the bridge too.
    fn run_building_block(
        &mut self,
        gallery: BuildingBlockGallery,
        params: serde_json::Value,
        changes_document: bool,
    ) -> Result<(), String> {
        let value = if changes_document {
            self.run(gallery.command(), params)?
        } else {
            self.session
                .run(gallery.command(), &params)
                .map_err(|e| e.to_string())?
        };
        Self::parse_building_block_answer(&value)?;
        Ok(())
    }

    /// Save the selection as a building block
    /// (batch 40, engine `insert.quickParts` /
    /// `insert.autoText`): into this session
    /// only, or into this document's glossary
    /// in `gallery`, kept in its file. No
    /// selection, or a name the panel may not
    /// save, refuses before any command runs.
    /// Saving over a name already standing in
    /// that store replaces its content, and the
    /// report says it replaced. A new name into
    /// a store already at the panel's list limit
    /// refuses before any command runs, so the
    /// save can never land and then lock the
    /// lists it overflowed. A document save
    /// is one undo step and marks the document
    /// changed; a session save is neither — it
    /// lives in this session only and is gone
    /// when the session ends, which the status
    /// states. The selection does not move. A
    /// protected document refuses through the
    /// engine guard, a session save included:
    /// the guard is the engine's, and this panel
    /// does not route around it.
    pub fn save_building_block(
        &mut self,
        name: &str,
        gallery: BuildingBlockGallery,
        in_document: bool,
    ) -> Result<BuildingBlockSaveReport, String> {
        let name = Self::checked_building_block_name(name)?;
        if !self.has_selection() {
            return Err("select the content to save as a building block first — \
                 nothing changed"
                .into());
        }
        let before = self.building_blocks_state(gallery)?;
        let target = if in_document {
            &before.document
        } else {
            &before.session
        };
        let replaced = target.iter().any(|row| row.name == name);
        // Capacity is checked before the command
        // runs: a new name at the list limit would
        // otherwise land first and only then make
        // every list refuse — mutated, reported as
        // unchanged, and (in the session store)
        // with no undo to recover it. Replacing a
        // standing name adds no row, so it stands
        // allowed at the limit.
        if !replaced && target.len() >= Self::MAX_BUILDING_BLOCKS {
            return Err(format!(
                "{} already carries {} building blocks, the most the \
                 panel lists — delete one before saving a new name; \
                 nothing changed",
                if in_document {
                    "this document's gallery"
                } else {
                    "this session"
                },
                Self::MAX_BUILDING_BLOCKS
            ));
        }
        let mut params = serde_json::json!({ "save": name });
        if in_document {
            params["in"] = serde_json::json!("document");
        }
        self.run_building_block(gallery, params, in_document)?;
        let after = self.building_blocks_state(gallery)?;
        let stands = if in_document {
            after.document.iter().any(|row| row.name == name)
        } else {
            after.session.iter().any(|row| row.name == name)
        };
        if !stands {
            return Err(format!(
                "the engine saved a building block but {name:?} does not \
                 stand in {} — reload the panel",
                if in_document {
                    "this document"
                } else {
                    "this session"
                }
            ));
        }
        Ok(BuildingBlockSaveReport {
            name: name.to_string(),
            gallery,
            where_: if in_document {
                BuildingBlockWhere::Document
            } else {
                BuildingBlockWhere::Session
            },
            replaced,
        })
    }

    /// The building-block row a panel click
    /// names, as it stands now (batch 40): the
    /// whole row — name, gallery, store, and a
    /// document entry's category and description
    /// — must still stand exactly in its list,
    /// or the act refuses with nothing changed.
    /// The engine inserts and deletes by name
    /// alone and takes the first entry of that
    /// name, so a duplicated name may act only
    /// through its first entry, and only when
    /// that row stands exactly once: a click on
    /// a later duplicate — or on a row another
    /// entry matches exactly, where the click
    /// cannot say which was meant — refuses
    /// rather than landing on the first entry
    /// instead. Deleting the first duplicate
    /// (counted in the report) leaves the next
    /// one first, so duplicates stay reachable
    /// one at a time. Insert and delete share
    /// this gate so neither can land on a block
    /// the panel did not show.
    fn verified_building_block(
        &self,
        row: &BuildingBlockRow,
        act: &str,
    ) -> Result<BuildingBlocksState, String> {
        let state = self.building_blocks_state(row.gallery)?;
        let listed = match row.where_ {
            BuildingBlockWhere::Session => &state.session,
            BuildingBlockWhere::Document => &state.document,
        };
        let exact: Vec<usize> = listed
            .iter()
            .enumerate()
            .filter(|(_, standing)| *standing == row)
            .map(|(index, _)| index)
            .collect();
        if exact.is_empty() {
            return Err(format!(
                "building block {:?} no longer stands in {} as shown — \
                 reload the panel; nothing {act}",
                row.name,
                row.where_.label()
            ));
        }
        let first_of_name = listed
            .iter()
            .position(|standing| standing.name == row.name)
            .expect("an exact row stands, so its name stands");
        if exact.len() > 1 {
            // Identical rows: even the first
            // entry's own row cannot say which
            // entry was meant, so "delete the
            // first entry first" would name an
            // act this same gate refuses. Say
            // the ambiguity as it stands.
            return Err(format!(
                "building block {:?} stands {} times in {} with \
                 identical rows — the rows cannot be told apart, \
                 so this click cannot say which entry was meant, \
                 and inserting or deleting by name would take the \
                 first entry instead; nothing {act}",
                row.name,
                exact.len(),
                row.where_.label()
            ));
        }
        if exact[0] != first_of_name {
            return Err(format!(
                "building block {:?} stands more than once in {} and \
                 this row is not its first entry — inserting or \
                 deleting by name would take the first entry instead; \
                 delete the first entry first, then reload — nothing \
                 {act}",
                row.name,
                row.where_.label()
            ));
        }
        Ok(state)
    }

    /// Insert a building block at the caret
    /// (batch 40, engine `insert.quickParts` /
    /// `insert.autoText`): the captured row is
    /// re-verified as it stands now, and the
    /// block's content replaces the selection
    /// (or lands at the caret), one undo step,
    /// the caret after it. The engine looks a
    /// name up in this session first, so a
    /// document row a session block of the same
    /// name shadows refuses here — inserting it
    /// would silently insert the session block
    /// instead; delete or rename the session
    /// block first. A later duplicate of a name
    /// refuses at the shared row gate. A
    /// protected document refuses through the
    /// engine guard.
    pub fn insert_building_block(&mut self, row: &BuildingBlockRow) -> Result<(), String> {
        let state = self.verified_building_block(row, "inserted")?;
        if row.where_ == BuildingBlockWhere::Document
            && state
                .session
                .iter()
                .any(|standing| standing.name == row.name)
        {
            return Err(format!(
                "a building block named {:?} stands in this session and \
                 shadows this document's — inserting would insert the \
                 session block; delete it first, then insert — nothing \
                 changed",
                row.name
            ));
        }
        self.run_building_block(row.gallery, serde_json::json!({ "insert": row.name }), true)
    }

    /// Delete a building block (batch 40,
    /// engine `insert.quickParts` /
    /// `insert.autoText`): the captured row is
    /// re-verified as it stands now — the
    /// engine's delete of a name that stands
    /// nowhere is a silent success, so the
    /// refusal for a stale row stands here. A
    /// session delete takes the session block
    /// only and books no undo step or dirty
    /// flag; a document delete takes this
    /// gallery's first entry of that name (a
    /// later duplicate's row refuses at the
    /// shared gate; the duplicate stands, and
    /// the report counts what remains), is one
    /// undo step, and
    /// leaves a same-name session block
    /// standing. A protected document refuses
    /// through the engine guard.
    pub fn delete_building_block(
        &mut self,
        row: &BuildingBlockRow,
    ) -> Result<BuildingBlockDeleteReport, String> {
        let before = self.verified_building_block(row, "deleted")?;
        let document_before = before
            .document
            .iter()
            .filter(|standing| standing.name == row.name)
            .count();
        let mut params = serde_json::json!({ "delete": row.name });
        let in_document = row.where_ == BuildingBlockWhere::Document;
        if in_document {
            params["in"] = serde_json::json!("document");
        }
        self.run_building_block(row.gallery, params, in_document)?;
        let after = self.building_blocks_state(row.gallery)?;
        let remaining_in_document = after
            .document
            .iter()
            .filter(|standing| standing.name == row.name)
            .count();
        let gone = match row.where_ {
            BuildingBlockWhere::Session => {
                !after
                    .session
                    .iter()
                    .any(|standing| standing.name == row.name)
                    && remaining_in_document == document_before
            }
            BuildingBlockWhere::Document => remaining_in_document + 1 == document_before,
        };
        if !gone {
            return Err(format!(
                "the engine deleted a building block but {:?} does not \
                 stand as the delete left it — reload the panel",
                row.name
            ));
        }
        Ok(BuildingBlockDeleteReport {
            name: row.name.clone(),
            gallery: row.gallery,
            where_: row.where_,
            remaining_in_document,
        })
    }

    /// Most user AutoCorrect entries (and
    /// exceptions) the engine keeps (batch 41):
    /// its own limit, checked here before a
    /// command runs so an add past it refuses
    /// cleanly instead of landing in the
    /// engine's silent no-op or error after a
    /// partial change.
    const MAX_AUTOCORRECT_ENTRIES: usize = 10_000;

    /// One option's state in the session
    /// preferences (batch 41).
    fn autocorrect_option_value(
        ac: &wordcraft_engine::cmd::tools::AutoCorrectPrefs,
        option: AutoCorrectOption,
    ) -> bool {
        match option {
            AutoCorrectOption::Enabled => ac.enabled,
            AutoCorrectOption::ReplaceText => ac.replace_text,
            AutoCorrectOption::TwoInitialCaps => ac.two_initial_caps,
            AutoCorrectOption::CapSentences => ac.cap_sentences,
            AutoCorrectOption::CapCells => ac.cap_cells,
            AutoCorrectOption::CapDays => ac.cap_days,
            AutoCorrectOption::CapsLock => ac.caps_lock,
            AutoCorrectOption::SmartQuotes => ac.smart_quotes,
            AutoCorrectOption::Fractions => ac.fractions,
            AutoCorrectOption::Ordinals => ac.ordinals,
            AutoCorrectOption::BoldItalic => ac.bold_italic,
            AutoCorrectOption::Dashes => ac.dashes,
            AutoCorrectOption::Links => ac.links,
            AutoCorrectOption::Bullets => ac.bullets,
            AutoCorrectOption::Numbering => ac.numbering,
            AutoCorrectOption::BorderLines => ac.border_lines,
            AutoCorrectOption::TabIndent => ac.tab_indent,
            AutoCorrectOption::HeadingStyles => ac.heading_styles,
            AutoCorrectOption::DoubleSpacePeriod => ac.double_space_period,
            AutoCorrectOption::AutoAddFirstLetter => ac.auto_add_first_letter,
            AutoCorrectOption::AutoAddInitialCaps => ac.auto_add_initial_caps,
        }
    }

    /// The session's whole preferences as they
    /// stand (batch 42), AutoCorrect lists
    /// cleaned as a save would write them, for
    /// the host to save with
    /// [`save_preferences`] after an act that
    /// changed them, to carry into the next
    /// document the shell opens — the options
    /// are the user's, not the document's, so
    /// opening a document must not reset them
    /// — and to hold against the last verified
    /// saved record, so an unsaved change
    /// (an exception auto-added while typing,
    /// say) is stated as unsaved rather than
    /// dressed as saved. Reading mutates
    /// nothing.
    pub fn preferences_snapshot(&self) -> Preferences {
        let mut prefs = self.session.prefs.clone();
        prefs.autocorrect = prefs.autocorrect.cleaned();
        prefs
    }

    /// Restore whole preferences into this
    /// session (batch 42): the host loads them
    /// once at startup, before the first
    /// document is shown, and carries the
    /// standing record into each document
    /// opened after. The AutoCorrect lists are
    /// cleaned by the engine's own rule, so a
    /// record that did not come through
    /// [`load_preferences`] still cannot carry
    /// duplicate or overlong entries in. The
    /// live check-spelling flag follows the
    /// record, as the engine keeps the two in
    /// step. Paint-only: the layout refreshes
    /// (markup and proofing paint from the
    /// record) and the paint generation bumps,
    /// but no document edit is booked — no
    /// dirty flag, no content-revision bump,
    /// no undo step.
    pub fn restore_preferences(&mut self, mut prefs: Preferences) {
        prefs.autocorrect = prefs.autocorrect.cleaned();
        self.session.view.proofing = prefs.check_spelling;
        // The live Read Mode page colour
        // follows the record as the proofing
        // flag does (batch 45), so the
        // session never carries a stale live
        // value beside the saved one, even
        // though no Read Mode paints here yet.
        self.session.view.read_page_color = prefs.read_page_color;
        self.session.prefs = prefs;
        self.layout = self.session.layout();
        self.paint_generation += 1;
    }

    /// AutoCorrect options for the panel (batch
    /// 41): read from the session's own
    /// preferences, where the engine keeps them
    /// per user. The host persists the whole
    /// record between runs (batch 42) and the
    /// panel states whether saving stands
    /// active, rather than implying it.
    /// Reading mutates nothing and a protected
    /// document still lists: the options are
    /// not the document's. A preference list
    /// past the engine's own limit (only a
    /// damaged or hostile value could carry
    /// one) refuses as a whole, named — never a
    /// list silently truncated to fit.
    pub fn autocorrect_state(&self) -> Result<AutoCorrectState, String> {
        let ac = &self.session.prefs.autocorrect;
        for (what, len) in [
            ("entries", ac.entries.len()),
            ("first-letter exceptions", ac.exceptions.len()),
            ("INitial CAps exceptions", ac.initial_caps_exceptions.len()),
        ] {
            if len > Self::MAX_AUTOCORRECT_ENTRIES {
                return Err(format!(
                    "this session carries {len} AutoCorrect {what}, more \
                     than the {} the panel lists — nothing changed",
                    Self::MAX_AUTOCORRECT_ENTRIES
                ));
            }
        }
        Ok(AutoCorrectState {
            options: AutoCorrectOption::ALL
                .into_iter()
                .map(|option| (option, Self::autocorrect_option_value(ac, option)))
                .collect(),
            entries: ac
                .list()
                .into_iter()
                .map(|(from, to, built_in)| AutoCorrectEntryRow { from, to, built_in })
                .collect(),
            // The engine's merged list, sorted; a
            // word the user's own list carries is
            // the user's (adding a built-in word
            // keeps it built in, so the flag is
            // exact for anything the command
            // stored).
            exceptions: ac
                .exception_list()
                .into_iter()
                .map(|word| AutoCorrectExceptionRow {
                    kind: AutoCorrectExceptionKind::FirstLetter,
                    built_in: !ac
                        .exceptions
                        .iter()
                        .any(|standing| standing.to_lowercase() == word),
                    word,
                })
                .collect(),
            initial_caps_exceptions: wordcraft_engine::cmd::tools::INITIAL_CAPS_EXCEPTIONS
                .iter()
                .map(|word| AutoCorrectExceptionRow {
                    kind: AutoCorrectExceptionKind::InitialCaps,
                    word: (*word).to_string(),
                    built_in: true,
                })
                .chain(
                    ac.initial_caps_exceptions
                        .iter()
                        .map(|word| AutoCorrectExceptionRow {
                            kind: AutoCorrectExceptionKind::InitialCaps,
                            word: word.clone(),
                            built_in: false,
                        }),
                )
                .collect(),
        })
    }

    /// An entry's `from` as the panel may add
    /// it (batch 41): trimmed, one word of
    /// 1–255 characters, no whitespace or
    /// control characters, checked here before
    /// any command runs. The trimmed text is
    /// the text stored and reported. Internal
    /// whitespace refuses outright (Dot PR #58
    /// P2): typing looks up only the token
    /// after the last whitespace, so a phrase
    /// `from` like "foo bar" could never match
    /// as typed — keeping it would be a silent
    /// dead entry. `char::is_whitespace`
    /// covers the space, tab, and the Unicode
    /// space separators alike.
    fn checked_autocorrect_from(from: &str) -> Result<&str, String> {
        let from = from.trim();
        if from.chars().any(char::is_whitespace) {
            return Err("an AutoCorrect entry replaces one word with no \
                 spaces — a phrase would never match as you type; \
                 nothing changed"
                .into());
        }
        if from.is_empty() || from.chars().count() > 255 || from.chars().any(char::is_control) {
            return Err("an AutoCorrect entry replaces 1 to 255 characters \
                 with no control characters — nothing changed"
                .into());
        }
        Ok(from)
    }

    /// An entry's `to` as the panel may add it
    /// (batch 41): trimmed, at most 2,000
    /// characters, no control characters.
    /// Spaces inside stand allowed — the
    /// replacement text fires whole, phrase
    /// and all, when its one-word `from`
    /// finishes typing. Empty stands allowed,
    /// as the engine allows it: the entry
    /// deletes the word as it is typed.
    fn checked_autocorrect_to(to: &str) -> Result<&str, String> {
        let to = to.trim();
        if to.chars().count() > 2000 || to.chars().any(char::is_control) {
            return Err("an AutoCorrect replacement is at most 2,000 \
                 characters with no control characters — nothing changed"
                .into());
        }
        Ok(to)
    }

    /// An exception word as the panel may add
    /// it (batch 41): trimmed, one word of
    /// 1–255 characters, no whitespace or
    /// control characters — the engine's own
    /// rule, checked before any command runs.
    /// A first-letter exception is lowercased,
    /// as the engine stores it, so the word
    /// reported is the word standing.
    fn checked_autocorrect_exception(
        kind: AutoCorrectExceptionKind,
        word: &str,
    ) -> Result<String, String> {
        let word = word.trim();
        if word.is_empty()
            || word.chars().count() > 255
            || word
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\u{fffc}')
        {
            return Err(match kind {
                AutoCorrectExceptionKind::FirstLetter => {
                    "a first-letter exception is one abbreviation, like \
                     \"approx.\" — nothing changed"
                        .into()
                }
                AutoCorrectExceptionKind::InitialCaps => {
                    "an INitial CAps exception is one word, like \"IDs\" — \
                     nothing changed"
                        .into()
                }
            });
        }
        Ok(match kind {
            AutoCorrectExceptionKind::FirstLetter => word.to_lowercase(),
            AutoCorrectExceptionKind::InitialCaps => word.to_string(),
        })
    }

    /// Parse an AutoCorrect command's answer
    /// strictly (batch 41): every option a
    /// boolean, the entry list with no `from`
    /// twice, the user's own entries agreeing
    /// with the list's user rows, and both
    /// exception lists as words with no repeat
    /// the engine would not produce. The
    /// answer is checked after the act it
    /// reports, so a report that does not stand
    /// says the act may have landed and to
    /// reload — never "nothing changed" over a
    /// change that happened.
    fn parse_autocorrect_answer(value: &serde_json::Value) -> Result<AutoCorrectAnswer, String> {
        let bad = |what: &str| {
            format!(
                "the engine's AutoCorrect answer {what} — the act may \
                 have landed; reload the panel"
            )
        };
        let mut options = Vec::new();
        for option in AutoCorrectOption::ALL {
            let on = value
                .get(option.key())
                .and_then(serde_json::Value::as_bool)
                .ok_or_else(|| bad(&format!("named no {:?} option", option.key())))?;
            options.push((option, on));
        }
        let entries = value
            .get("entries")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| bad("had no \"entries\" list"))?
            .iter()
            .map(|entry| {
                let from = entry
                    .get("from")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| bad("named an entry with no \"from\""))?;
                let to = entry
                    .get("to")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| bad("named an entry with no \"to\""))?;
                let built_in = entry
                    .get("builtIn")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or_else(|| bad("named an entry with no \"builtIn\""))?;
                Ok(AutoCorrectEntryRow {
                    from: from.to_string(),
                    to: to.to_string(),
                    built_in,
                })
            })
            .collect::<Result<Vec<AutoCorrectEntryRow>, String>>()?;
        let mut seen = HashSet::new();
        if entries.iter().any(|row| !seen.insert(&row.from)) {
            return Err(bad("named an entry twice"));
        }
        // The user's own entries, as pairs, must
        // be exactly the list's user rows.
        let user = value
            .get("user")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| bad("had no \"user\" list"))?;
        let mut user_rows: Vec<(&str, &str)> = Vec::new();
        for pair in user {
            let pair = pair
                .as_array()
                .filter(|pair| pair.len() == 2)
                .ok_or_else(|| bad("named a user entry that is not a pair"))?;
            let from = pair[0]
                .as_str()
                .ok_or_else(|| bad("named a user entry with a non-text \"from\""))?;
            let to = pair[1]
                .as_str()
                .ok_or_else(|| bad("named a user entry with a non-text \"to\""))?;
            user_rows.push((from, to));
        }
        let mut listed_user: Vec<(&str, &str)> = entries
            .iter()
            .filter(|row| !row.built_in)
            .map(|row| (row.from.as_str(), row.to.as_str()))
            .collect();
        user_rows.sort();
        listed_user.sort();
        if user_rows != listed_user {
            return Err(bad("listed user entries its entry list does not carry"));
        }
        let words = |key: &str| {
            value
                .get(key)
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| bad(&format!("had no {key:?} list")))?
                .iter()
                .map(|word| {
                    word.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| bad(&format!("named a non-text {key:?} word")))
                })
                .collect::<Result<Vec<String>, String>>()
        };
        let exceptions = words("exceptions")?;
        let mut seen = HashSet::new();
        if exceptions.iter().any(|word| !seen.insert(word)) {
            return Err(bad("named a first-letter exception twice"));
        }
        let initial_caps = words("initialCapsExceptions")?;
        Ok((options, entries, exceptions, initial_caps))
    }

    /// Run one AutoCorrect command (batch 41)
    /// and hold it to its answer and to the
    /// preferences as they then stand: the
    /// answer must describe exactly the state
    /// re-read after the act, or the act is
    /// reported as one that may have landed.
    /// The engine classifies the command pure
    /// (`mutates: false`): it changes no
    /// document, so it books no revision bump,
    /// dirty flag, or undo step, and the
    /// protection guard — which guards document
    /// edits — does not refuse it. The options
    /// are the user's, not the document's, and
    /// this panel does not route around the
    /// guard; there is no guard to route
    /// around.
    fn run_autocorrect(&mut self, params: serde_json::Value) -> Result<AutoCorrectState, String> {
        let value = self.run("tools.autocorrect", params)?;
        let (options, entries, exceptions, initial_caps) = Self::parse_autocorrect_answer(&value)?;
        let after = self
            .autocorrect_state()
            .map_err(|e| format!("{e} — the act may have landed; reload the panel"))?;
        let exception_words: Vec<&str> = after
            .exceptions
            .iter()
            .map(|row| row.word.as_str())
            .collect();
        let initial_words: Vec<&str> = after
            .initial_caps_exceptions
            .iter()
            .map(|row| row.word.as_str())
            .collect();
        if options != after.options
            || entries != after.entries
            || exceptions.iter().map(String::as_str).collect::<Vec<_>>() != exception_words
            || initial_caps.iter().map(String::as_str).collect::<Vec<_>>() != initial_words
        {
            return Err("the engine's AutoCorrect answer does not describe \
                 the options as they now stand — the act may have \
                 landed; reload the panel"
                .into());
        }
        Ok(after)
    }

    /// The state an act must leave standing
    /// (batch 41), checked whole: an act that
    /// changed anything beside its intent —
    /// another option, an entry, an exception
    /// — refuses as a report, named, instead
    /// of claiming the intent alone landed.
    fn verified_autocorrect(
        after: AutoCorrectState,
        expected: &AutoCorrectState,
        what: &str,
    ) -> Result<AutoCorrectState, String> {
        if after != *expected {
            return Err(format!(
                "the engine {what} but the options do not stand as the \
                 act left them — reload the panel"
            ));
        }
        Ok(after)
    }

    /// Set one AutoCorrect option (batch 41,
    /// engine `tools.autocorrect`): the option
    /// flips and nothing else changes — no
    /// document edit, no undo step, the
    /// document not marked changed, a protected
    /// document no bar (the options are the
    /// user's session preferences, not the
    /// document's; the host saves the record
    /// after the act, batch 42).
    pub fn set_autocorrect_option(
        &mut self,
        option: AutoCorrectOption,
        on: bool,
    ) -> Result<bool, String> {
        let before = self.autocorrect_state()?;
        let mut params = serde_json::Map::new();
        params.insert(option.key().to_string(), serde_json::json!(on));
        let after = self.run_autocorrect(serde_json::Value::Object(params))?;
        let mut expected = before;
        for (standing, value) in &mut expected.options {
            if *standing == option {
                *value = on;
            }
        }
        let after =
            Self::verified_autocorrect(after, &expected, &format!("set {:?}", option.key()))?;
        Ok(after.is_on(option))
    }

    /// One toggle's state as it stands
    /// (batch 44): check spelling from the
    /// live view flag the layout proofs
    /// from, the rest from the preferences
    /// record their consumers read.
    fn options_toggle_value(&self, toggle: OptionsToggle) -> bool {
        let prefs = &self.session.prefs;
        match toggle {
            OptionsToggle::CheckSpelling => self.session.view.proofing,
            OptionsToggle::MarkGrammar => prefs.mark_grammar,
            OptionsToggle::IgnoreUppercase => prefs.ignore_uppercase,
            OptionsToggle::IgnoreNumbers => prefs.ignore_numbers,
            OptionsToggle::IgnoreInternet => prefs.ignore_internet,
            OptionsToggle::TypingReplacesSelection => prefs.typing_replaces_selection,
            OptionsToggle::Overtype => prefs.overtype,
            OptionsToggle::InsertKeyOvertype => prefs.insert_key_overtype,
        }
    }

    /// Proofing / editing options for the
    /// panel (batch 44): read from the
    /// session, where the engine keeps them
    /// per user. The host persists the whole
    /// preferences record between runs
    /// (batch 42) and the panel states
    /// whether saving stands active, rather
    /// than implying it. Reading mutates
    /// nothing and a protected document
    /// still lists.
    pub fn options_state(&self) -> Result<OptionsState, String> {
        let prefs = &self.session.prefs;
        let region = self.session.region();
        Ok(OptionsState {
            options: OptionsToggle::ALL
                .into_iter()
                .map(|toggle| (toggle, self.options_toggle_value(toggle)))
                .collect(),
            paper: PaperChoice::from_engine(prefs.paper_color),
            smoothing: SmoothingChoice::from_engine(prefs.text_smoothing),
            marks: MarkToggle::ALL
                .into_iter()
                .map(|mark| {
                    (
                        mark,
                        match mark {
                            MarkToggle::Tabs => prefs.marks.tabs,
                            MarkToggle::Spaces => prefs.marks.spaces,
                            MarkToggle::Paragraphs => prefs.marks.paragraphs,
                            MarkToggle::Hidden => prefs.marks.hidden,
                        },
                    )
                })
                .collect(),
            units: prefs.units.map(MeasurementUnit::from_engine),
            region: prefs.region.clone(),
            effective_unit: MeasurementUnit::from_engine(self.session.units()),
            effective_region: if region.territory.is_empty() {
                region.language.clone()
            } else {
                format!("{}-{}", region.language, region.territory)
            },
            region_paper: region.paper().0.to_string(),
            decimal: region.decimal(),
            tracking: TrackingToggle::ALL
                .into_iter()
                .map(|toggle| {
                    (
                        toggle,
                        match toggle {
                            TrackingToggle::Comments => prefs.markup.comments,
                            TrackingToggle::InsertionsDeletions => {
                                prefs.markup.insertions_deletions
                            }
                            TrackingToggle::Formatting => prefs.markup.formatting,
                            TrackingToggle::TrackFormatting => prefs.markup.track_formatting,
                        },
                    )
                })
                .collect(),
            insert_mark: InsertMarkChoice::from_engine(prefs.markup.insert_mark),
            delete_mark: DeleteMarkChoice::from_engine(prefs.markup.delete_mark),
            changed_lines: ChangedLinesChoice::from_engine(prefs.markup.changed_lines),
            insert_colour: prefs.markup.insert_color.map(rgb_u32),
            delete_colour: prefs.markup.delete_color.map(rgb_u32),
            changed_lines_colour: prefs.markup.changed_lines_color.map(rgb_u32),
            move_from_mark: DeleteMarkChoice::from_engine(prefs.markup.move_from_mark),
            move_from_colour: prefs.markup.move_from_color.map(rgb_u32),
            move_to_mark: InsertMarkChoice::from_engine(prefs.markup.move_to_mark),
            move_to_colour: prefs.markup.move_to_color.map(rgb_u32),
            balloons: BalloonChoice::from_engine(prefs.markup.balloons),
            default_file_location: prefs.default_file_location.clone(),
        })
    }

    /// The paper colour standing, as
    /// `0xRRGGBB` for the shell's page quad
    /// (batch 45). Reading mutates nothing.
    pub fn paper_rgb(&self) -> u32 {
        PaperChoice::from_engine(self.session.prefs.paper_color).rgb()
    }

    /// The text smoothing standing, for the
    /// shell's GPUI text rendering mode
    /// (batch 45). Reading mutates nothing.
    pub fn text_smoothing(&self) -> SmoothingChoice {
        SmoothingChoice::from_engine(self.session.prefs.text_smoothing)
    }

    /// How lengths stand in this session
    /// (batch 45): the unit in effect and
    /// the region's decimal separator, for
    /// the Page Setup and Picture panels.
    /// Reading mutates nothing.
    pub fn length_format(&self) -> LengthFormat {
        LengthFormat {
            unit: MeasurementUnit::from_engine(self.session.units()),
            decimal: self.session.region().decimal(),
        }
    }

    /// Hold a `file.options` answer to the
    /// state re-read after the act (batch
    /// 44, widened batch 45): `opened`
    /// false, every proofing / editing
    /// toggle, every formatting mark, the
    /// effective units and whether they
    /// follow the region, and the region in
    /// effect with its paper and decimal
    /// separator and whether it follows the
    /// system — each named in the answer
    /// and describing the state as it now
    /// stands, or the act refuses as a
    /// report instead of claiming the intent
    /// alone landed.
    fn verified_options_answer(
        value: &serde_json::Value,
        after: &OptionsState,
    ) -> Result<(), String> {
        let bad = |what: String| {
            format!(
                "the engine's Options answer {what} — the act may \
                 have landed; reload the panel"
            )
        };
        if value.get("opened").and_then(serde_json::Value::as_bool) != Some(false) {
            return Err(bad("did not stand as a setting change".into()));
        }
        for standing in OptionsToggle::ALL {
            let answered = value
                .get(standing.key())
                .and_then(serde_json::Value::as_bool)
                .ok_or_else(|| bad(format!("named no {:?} option", standing.key())))?;
            if answered != after.is_on(standing) {
                return Err(bad(format!(
                    "does not describe {:?} as it now stands",
                    standing.key()
                )));
            }
        }
        let marks = value
            .get("marks")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| bad("named no formatting marks".into()))?;
        for mark in MarkToggle::ALL {
            let answered = marks
                .get(mark.key())
                .and_then(serde_json::Value::as_bool)
                .ok_or_else(|| bad(format!("named no {:?} mark", mark.key())))?;
            if answered != after.mark_on(mark) {
                return Err(bad(format!(
                    "does not describe the {:?} mark as it now stands",
                    mark.key()
                )));
            }
        }
        if value.get("units").and_then(serde_json::Value::as_str)
            != Some(after.effective_unit.key())
        {
            return Err(bad(
                "does not describe the measurement units as they now stand".into(),
            ));
        }
        if value
            .get("unitsFromRegion")
            .and_then(serde_json::Value::as_bool)
            != Some(after.units.is_none())
        {
            return Err(bad(
                "does not say whether the units follow the region as they now stand".into(),
            ));
        }
        if value
            .get("regionFromSystem")
            .and_then(serde_json::Value::as_bool)
            != Some(after.region.is_none())
        {
            return Err(bad(
                "does not say whether the region follows the system as it now stands".into(),
            ));
        }
        let region = value
            .get("region")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| bad("named no region".into()))?;
        let answered_region = match (
            region.get("language").and_then(serde_json::Value::as_str),
            region.get("territory").and_then(serde_json::Value::as_str),
        ) {
            (Some(language), Some("")) => language.to_string(),
            (Some(language), Some(territory)) => format!("{language}-{territory}"),
            _ => return Err(bad("named no region language".into())),
        };
        let decimal = after.decimal.to_string();
        if answered_region != after.effective_region
            || region.get("paper").and_then(serde_json::Value::as_str)
                != Some(after.region_paper.as_str())
            || region.get("decimal").and_then(serde_json::Value::as_str) != Some(decimal.as_str())
        {
            return Err(bad("does not describe the region as it now stands".into()));
        }
        // The default file location stands
        // in the answer whole (batch 48):
        // a folder string, or null for the
        // dialog's own choice — never a
        // value the state does not carry.
        let answered_location = match value.get("defaultFileLocation") {
            Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(folder)) => Some(folder.as_str()),
            _ => return Err(bad("named no default file location".into())),
        };
        if answered_location != after.default_file_location.as_deref() {
            return Err(bad(
                "does not describe the default file location as it now stands".into(),
            ));
        }
        Ok(())
    }

    /// Bookkeep one verified preference act
    /// (batch 45): the state after stands
    /// exactly as the act left it and the
    /// whole preferences record beside the
    /// intended field stands as it stood —
    /// a save after this act writes this
    /// record, so a side change would
    /// persist unclaimed. The layout
    /// refreshes and the paint generation
    /// bumps (marks, paper, and proofing
    /// change what paints; hidden text
    /// changes the layout itself); the
    /// content revision deliberately does
    /// not move. The host saves the record
    /// after the act (batch 42).
    fn verified_preference_act(
        &mut self,
        what: &str,
        expected: OptionsState,
        record_expected: Preferences,
    ) -> Result<OptionsState, String> {
        let after = self.options_state()?;
        if after != expected {
            return Err(format!(
                "the engine set {what} but the options do not stand as \
                 the act left them — reload the panel"
            ));
        }
        if self.preferences_snapshot() != record_expected {
            return Err(format!(
                "the engine set {what} but another preference moved \
                 beside it — reload the panel"
            ));
        }
        self.layout = self.session.layout();
        self.paint_generation += 1;
        Ok(after)
    }

    /// Set one proofing / editing option
    /// (batch 44, engine `file.options`):
    /// exactly that toggle moves and
    /// nothing else — the command carries
    /// the one intent, its answer is parsed
    /// strictly (`opened` false, every
    /// toggle a boolean describing the
    /// state re-read after the act), and
    /// the whole preferences record beside
    /// the intended field stands as it
    /// stood, so a change beside the intent
    /// refuses as a report instead of
    /// claiming the intent alone landed.
    /// No document edit and no undo step:
    /// the engine classifies the command
    /// pure, the protection guard — which
    /// guards document edits — does not
    /// refuse it, and the options are the
    /// user's session preferences, not the
    /// document's. The layout refreshes and
    /// the paint generation bumps, because
    /// proofing toggles change the
    /// squiggles painted; the content
    /// revision deliberately does not move,
    /// as for the toolbar spellcheck
    /// toggle. Setting the value already
    /// standing still runs the command and
    /// verifies, so the answer is never
    /// assumed. The host saves the record
    /// after the act (batch 42).
    pub fn set_options_toggle(&mut self, toggle: OptionsToggle, on: bool) -> Result<bool, String> {
        let before = self.options_state()?;
        let record_before = self.preferences_snapshot();
        let mut params = serde_json::Map::new();
        params.insert(toggle.key().to_string(), serde_json::json!(on));
        let value = self.run("file.options", serde_json::Value::Object(params))?;
        let mut expected = before;
        for (standing, value) in &mut expected.options {
            if *standing == toggle {
                *value = on;
            }
        }
        Self::verified_options_answer(&value, &expected)?;
        // The whole record beside the intended
        // field stands as it stood: a save
        // after this act writes this record,
        // so a side change would persist
        // unclaimed.
        let mut record_expected = record_before;
        match toggle {
            OptionsToggle::CheckSpelling => record_expected.check_spelling = on,
            OptionsToggle::MarkGrammar => record_expected.mark_grammar = on,
            OptionsToggle::IgnoreUppercase => record_expected.ignore_uppercase = on,
            OptionsToggle::IgnoreNumbers => record_expected.ignore_numbers = on,
            OptionsToggle::IgnoreInternet => record_expected.ignore_internet = on,
            OptionsToggle::TypingReplacesSelection => {
                record_expected.typing_replaces_selection = on
            }
            OptionsToggle::Overtype => record_expected.overtype = on,
            OptionsToggle::InsertKeyOvertype => record_expected.insert_key_overtype = on,
        }
        let after = self.verified_preference_act(
            &format!("{:?}", toggle.key()),
            expected,
            record_expected,
        )?;
        Ok(after.is_on(toggle))
    }

    /// Set the screen paper colour (batch
    /// 45, engine `view.paperColor`):
    /// exactly that choice moves — the
    /// answer names it, the whole record
    /// beside it stands, and the paint
    /// generation bumps so the page quad
    /// and the raster slots repaint on the
    /// new paper. No document edit and no
    /// undo step: the command is pure and
    /// the colour is the user's, not the
    /// document's; a protected document is
    /// no bar. Setting the choice already
    /// standing still runs and verifies.
    /// The host saves the record after the
    /// act (batch 42).
    pub fn set_paper_choice(&mut self, choice: PaperChoice) -> Result<PaperChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        let value = self.run(
            "view.paperColor",
            serde_json::json!({ "value": choice.key() }),
        )?;
        if value.get("paperColor").and_then(serde_json::Value::as_str) != Some(choice.key()) {
            return Err(
                "the engine's paper colour answer does not describe the choice as it now stands — the act may have landed; reload the panel"
                    .into(),
            );
        }
        expected.paper = choice;
        record_expected.paper_color = choice.engine();
        let after = self.verified_preference_act("the paper colour", expected, record_expected)?;
        Ok(after.paper)
    }

    /// Set the screen text smoothing (batch
    /// 45, engine `view.textSmoothing`):
    /// exactly that choice moves, verified
    /// as the paper colour is. The shell
    /// maps it onto GPUI's text rendering
    /// mode; no document edit, no undo
    /// step, a protected document no bar.
    /// The host saves the record after the
    /// act (batch 42).
    pub fn set_smoothing_choice(
        &mut self,
        choice: SmoothingChoice,
    ) -> Result<SmoothingChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        let value = self.run(
            "view.textSmoothing",
            serde_json::json!({ "value": choice.key() }),
        )?;
        if value
            .get("textSmoothing")
            .and_then(serde_json::Value::as_str)
            != Some(choice.key())
        {
            return Err(
                "the engine's text smoothing answer does not describe the choice as it now stands — the act may have landed; reload the panel"
                    .into(),
            );
        }
        expected.smoothing = choice;
        record_expected.text_smoothing = choice.engine();
        let after =
            self.verified_preference_act("the text smoothing", expected, record_expected)?;
        Ok(after.smoothing)
    }

    /// Set one formatting mark shown while
    /// Show/Hide ¶ stands off (batch 45,
    /// engine `file.options` `marks`):
    /// exactly that mark moves, the answer
    /// is held to the whole state, and the
    /// record beside it stands. The layout
    /// refreshes — hidden text joins or
    /// leaves it — and the paint generation
    /// bumps, so the marks paint or clear
    /// at once. No document edit, no undo
    /// step, a protected document no bar.
    /// The host saves the record after the
    /// act (batch 42).
    pub fn set_mark_toggle(&mut self, mark: MarkToggle, on: bool) -> Result<bool, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        let mut marks = serde_json::Map::new();
        marks.insert(mark.key().to_string(), serde_json::json!(on));
        let value = self.run(
            "file.options",
            serde_json::json!({ "marks": serde_json::Value::Object(marks) }),
        )?;
        for (standing, value) in &mut expected.marks {
            if *standing == mark {
                *value = on;
            }
        }
        Self::verified_options_answer(&value, &expected)?;
        match mark {
            MarkToggle::Tabs => record_expected.marks.tabs = on,
            MarkToggle::Spaces => record_expected.marks.spaces = on,
            MarkToggle::Paragraphs => record_expected.marks.paragraphs = on,
            MarkToggle::Hidden => record_expected.marks.hidden = on,
        }
        let after = self.verified_preference_act(
            &format!("the {:?} mark", mark.key()),
            expected,
            record_expected,
        )?;
        Ok(after.mark_on(mark))
    }

    /// Set the measurement units lengths
    /// are shown in (batch 45, engine
    /// `file.options` `units`): a unit, or
    /// `None` to follow the region again.
    /// Exactly that choice moves — the
    /// effective unit follows it (or the
    /// region's), the answer is held to the
    /// whole state, and the record beside
    /// it stands, legacy `units` key
    /// superseded by the save as batch 43
    /// states. No document edit, no undo
    /// step, a protected document no bar.
    /// The host saves the record after the
    /// act (batch 42).
    pub fn set_measurement_units(
        &mut self,
        units: Option<MeasurementUnit>,
    ) -> Result<Option<MeasurementUnit>, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        let value = self.run(
            "file.options",
            serde_json::json!({
                "units": units.map_or("auto", |unit| unit.key())
            }),
        )?;
        expected.units = units;
        expected.effective_unit = match units {
            Some(unit) => unit,
            None => MeasurementUnit::from_engine(self.session.region().units()),
        };
        Self::verified_options_answer(&value, &expected)?;
        record_expected.units = units.map(|unit| unit.engine());
        let after =
            self.verified_preference_act("the measurement units", expected, record_expected)?;
        Ok(after.units)
    }

    /// Set the region lengths and defaults
    /// follow (batch 45, engine
    /// `file.options` `region`): a locale
    /// tag like `id-ID`, or `None` to follow
    /// the system again. Exactly that
    /// choice moves — the region in effect,
    /// its paper and decimal separator, and
    /// a follow-the-region unit choice
    /// follow it, the answer is held to the
    /// whole state, and the record beside
    /// it stands. A tag that names no
    /// region refuses before any command
    /// runs. No document edit, no undo
    /// step, a protected document no bar;
    /// documents already open keep their
    /// own page setup — the region decides
    /// how lengths are written here, not
    /// what a document holds. The host
    /// saves the record after the act
    /// (batch 42).
    pub fn set_region(&mut self, region: Option<&str>) -> Result<Option<String>, String> {
        let chosen = match region {
            None => None,
            Some(tag) => {
                let tag = tag.trim();
                let parsed = wordcraft_engine::Region::from_tag(tag);
                // A tag the engine reads as the
                // en-US default without naming it
                // is junk, not a choice: refuse
                // before any command runs rather
                // than storing a region the
                // person did not pick.
                let names_us = tag.eq_ignore_ascii_case("en")
                    || tag.eq_ignore_ascii_case("en-US")
                    || tag.eq_ignore_ascii_case("en_US");
                if tag.is_empty()
                    || tag.len() > 16
                    || !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    || (parsed.language == "en" && parsed.territory == "US" && !names_us)
                {
                    return Err(format!(
                        "{tag:?} is not a region tag like id-ID — nothing changed"
                    ));
                }
                Some(if parsed.territory.is_empty() {
                    parsed.language
                } else {
                    format!("{}-{}", parsed.language, parsed.territory)
                })
            }
        };
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        let value = self.run(
            "file.options",
            serde_json::json!({
                "region": chosen.as_deref().unwrap_or("auto")
            }),
        )?;
        // The region in effect as the act
        // leaves it, computed from the
        // choice (or the system region the
        // session carries) before the answer
        // is held to it — never read back
        // from the state the act produced.
        let effective = match &chosen {
            Some(tag) => wordcraft_engine::Region::from_tag(tag),
            None => self.session.system_region.clone(),
        };
        expected.region = chosen.clone();
        expected.effective_region = if effective.territory.is_empty() {
            effective.language.clone()
        } else {
            format!("{}-{}", effective.language, effective.territory)
        };
        expected.region_paper = effective.paper().0.to_string();
        expected.decimal = effective.decimal();
        if expected.units.is_none() {
            expected.effective_unit = MeasurementUnit::from_engine(effective.units());
        }
        Self::verified_options_answer(&value, &expected)?;
        record_expected.region = chosen;
        let after = self.verified_preference_act("the region", expected, record_expected)?;
        Ok(after.region)
    }

    /// The folder the new-file dialogs
    /// start in (batch 48): the standing
    /// default local file location while
    /// it still stands eligible, else
    /// `None` — a saved folder that has
    /// since gone (or turned into a file)
    /// starts no dialog nowhere, and a
    /// restored value typing would refuse
    /// (relative, network, the `auto`
    /// sentinel) starts none either (Dot
    /// PR #65 P2); the shell falls back
    /// and the panel states the standing
    /// value, retained verbatim, with its
    /// warning. Reading mutates nothing.
    pub fn default_file_location_dir(&self) -> Option<std::path::PathBuf> {
        self.session
            .prefs
            .default_file_location
            .as_deref()
            .and_then(|folder| Self::eligible_default_file_location(folder, |path| path.is_dir()))
    }

    /// A standing default file location
    /// as a dialog may use it (batch 48,
    /// Dot PR #65 P2): the local /
    /// absolute-path rules typing is held
    /// to, applied at use time to a
    /// restored record, which is retained
    /// verbatim whether it passes or not.
    /// The reserved `auto` sentinel, an
    /// empty, overlong, or
    /// control-carrying value, a network
    /// spelling (`//…`, `\\…`, and the
    /// mixed forms), and anything not
    /// absolute after the engine's `~/`
    /// expansion refuse before `probe`
    /// runs — a rejected path class is
    /// never probed on the filesystem,
    /// so no network path is touched to
    /// learn it is one. Only an eligible
    /// local absolute folder reaches the
    /// probe, and only a folder the probe
    /// confirms stands is returned.
    fn eligible_default_file_location(
        folder: &str,
        probe: impl FnOnce(&std::path::Path) -> bool,
    ) -> Option<std::path::PathBuf> {
        let network_spelling = |value: &str| {
            value.starts_with("//")
                || value.starts_with("\\\\")
                || value.starts_with("/\\")
                || value.starts_with("\\/")
        };
        if folder.trim().is_empty()
            || folder.trim().eq_ignore_ascii_case("auto")
            || folder.chars().count() > 4096
            || folder.chars().any(char::is_control)
            || network_spelling(folder)
        {
            return None;
        }
        let candidate = Self::expanded_folder(folder).ok()?;
        if candidate.chars().count() > 4096
            || candidate.chars().any(char::is_control)
            || network_spelling(&candidate)
        {
            return None;
        }
        let candidate = std::path::PathBuf::from(candidate);
        if !candidate.is_absolute() {
            return None;
        }
        probe(&candidate).then_some(candidate)
    }

    /// Set the default local file
    /// location (batch 48, engine
    /// `file.options` `defaultFileLocation`):
    /// the folder Save As and the other
    /// new-file dialogs start in when the
    /// document names no better one, or
    /// `None` for the dialog's own choice
    /// again. Exactly that choice moves —
    /// the answer is held to the whole
    /// state and the record beside it
    /// stands. The engine validates the
    /// folder itself (an existing local
    /// folder, never a network one, read
    /// root honoured) and expands a
    /// leading `~/` against the home
    /// folder; the value expected standing
    /// is computed by that same rule
    /// before the command runs, never
    /// read back from the act. A value
    /// this bridge cannot name exactly —
    /// overlong, control characters,
    /// leading or trailing whitespace
    /// (a browsed `Drafts ` must never
    /// persist its `Drafts` sibling), a
    /// `~/` with no home folder known —
    /// refuses before any command runs.
    /// No document edit and no undo step,
    /// a protected document no bar; the
    /// host saves the record after the
    /// act (batch 42).
    pub fn set_default_file_location(
        &mut self,
        folder: Option<&str>,
    ) -> Result<Option<String>, String> {
        let chosen = match folder {
            None => None,
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                    None
                } else {
                    // A path carrying leading
                    // or trailing whitespace
                    // cannot be named exactly
                    // through the engine's
                    // trimming command (Dot
                    // PR #65 P2): a browsed
                    // folder named `Drafts `
                    // must never persist its
                    // `Drafts` sibling. Refuse
                    // before any command runs.
                    if raw != trimmed {
                        return Err(
                            "the default file location cannot stand with leading or trailing spaces — remove surrounding spaces, or rename a folder whose name ends with a space; nothing changed"
                                .into(),
                        );
                    }
                    let raw = trimmed;
                    if raw.chars().count() > 4096 || raw.chars().any(char::is_control) {
                        return Err(
                            "the default file location is a folder path of at most 4,096 characters with no control characters — nothing changed"
                                .into(),
                        );
                    }
                    Some(Self::expanded_folder(raw)?)
                }
            }
        };
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        let value = self.run(
            "file.options",
            serde_json::json!({
                "defaultFileLocation": folder.map_or("auto", str::trim)
            }),
        )?;
        expected.default_file_location = chosen.clone();
        Self::verified_options_answer(&value, &expected)?;
        record_expected.default_file_location = chosen;
        let after =
            self.verified_preference_act("the default file location", expected, record_expected)?;
        Ok(after.default_file_location)
    }

    /// The custom dictionary's words as
    /// they stand (batch 49), sorted as
    /// the engine keeps them: the words
    /// proofing accepts in every language
    /// and never squiggles. The list is
    /// the process's user dictionary —
    /// loaded from the wired file at
    /// wiring, kept in memory beside it —
    /// not a document's and not the
    /// preferences record's, so it stands
    /// outside [`OptionsState`] and its
    /// equality. Reading mutates nothing.
    pub fn custom_dictionary_words(&self) -> Vec<String> {
        wordcraft_engine::proof::user_dictionary()
    }

    /// A typed word as the dictionary
    /// stores it (batch 49): the engine's
    /// own word rule — trimmed,
    /// lower-cased, composed, one word of
    /// at most 64 characters. Anything
    /// else refuses before any command
    /// runs, naming the rule.
    pub fn custom_dictionary_word_key(typed: &str) -> Result<String, String> {
        Self::checked_dictionary_word(typed)
    }

    fn checked_dictionary_word(typed: &str) -> Result<String, String> {
        wordcraft_engine::proof::custom_word(typed).ok_or_else(|| {
            let shown: String = typed.trim().chars().take(40).collect();
            if shown.is_empty() {
                "type one word for the custom dictionary — at most 64 \
                 characters, no spaces; nothing changed"
                    .into()
            } else {
                format!(
                    "“{shown}” is not a dictionary word — one word of at \
                     most 64 characters, no spaces; nothing changed"
                )
            }
        })
    }

    /// Hold a dictionary act's answer to
    /// the list as it then stands (batch
    /// 49): the answer names the whole
    /// dictionary, sorted, every entry a
    /// word as stored, with the acted
    /// word standing exactly as the act
    /// left it — or the act refuses as a
    /// report instead of claiming the
    /// intent alone landed. The list is
    /// process-global, so the whole set
    /// beside the word is not held to the
    /// snapshot the act started from:
    /// another window's word is not this
    /// act's side change to refuse.
    fn verified_dictionary_answer(
        value: &serde_json::Value,
        word: &str,
        standing: bool,
    ) -> Result<(), String> {
        let bad = |what: &str| {
            format!(
                "the engine's Options answer {what} — the act may have \
                 landed; reload the panel"
            )
        };
        let answered = value
            .get("dictionary")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| bad("named no custom dictionary"))?;
        let mut previous: Option<&str> = None;
        let mut found = false;
        for entry in answered {
            let entry = entry
                .as_str()
                .ok_or_else(|| bad("named a dictionary entry that is not a word"))?;
            if wordcraft_engine::proof::custom_word(entry).as_deref() != Some(entry) {
                return Err(bad("named a dictionary entry not as stored"));
            }
            if previous.is_some_and(|standing| standing >= entry) {
                return Err(bad("named the custom dictionary out of order"));
            }
            previous = Some(entry);
            found |= entry == word;
        }
        if found != standing {
            return Err(bad(if standing {
                "does not list the word as standing"
            } else {
                "still lists the word as standing"
            }));
        }
        Ok(())
    }

    /// The advisory lock coordinating
    /// dictionary acts between instances
    /// of this frontend sharing one file
    /// (batch 49, Dot PR #66 P2): held
    /// from the sync read through the
    /// act's save, so a removal or
    /// re-add in another instance cannot
    /// interleave between the read and
    /// the write and be undone by stale
    /// memory. The wait is short — a
    /// held lock refuses by name for a
    /// retry, never sleeping the click
    /// handler for seconds (Dot PR #66
    /// P3). When the lock file cannot be
    /// opened or locked although a
    /// dictionary is wired, the act is
    /// strictly memory-only: it invokes
    /// no persistence command at all, so
    /// an uncoordinated save can never
    /// interleave with a coordinated one,
    /// and the word stands for this
    /// session as the status states.
    fn dictionary_lock(&self) -> Result<DictionaryLock, String> {
        let Some(path) = &self.custom_dictionary else {
            return Ok(DictionaryLock::Unwired);
        };
        let mut lock_path = path.clone().into_os_string();
        lock_path.push(".lock");
        let file = match std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
        {
            Ok(file) => file,
            Err(_) => return Ok(DictionaryLock::Unavailable),
        };
        for _ in 0..25 {
            match file.try_lock() {
                Ok(()) => return Ok(DictionaryLock::Held(file)),
                Err(std::fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(std::fs::TryLockError::Error(_)) => {
                    return Ok(DictionaryLock::Unavailable);
                }
            }
        }
        Err(
            "the custom dictionary is busy in another window — nothing changed; \
             try again"
                .into(),
        )
    }

    /// Local removals not yet saved
    /// (batch 49, Dot PR #66 P2): words
    /// the baseline file holds that
    /// memory no longer does — a removal
    /// whose save could not land. Every
    /// coordinated act carries them in
    /// its removal delta even though
    /// they are already absent from
    /// memory, or the engine's save
    /// merge would restore them from
    /// disk; and they are re-applied to
    /// memory after an act whose save
    /// still could not land.
    fn pending_dictionary_removals(&self) -> Vec<String> {
        let Some(last) = &self.dictionary_disk_words else {
            return Vec::new();
        };
        let memory: HashSet<String> = self.custom_dictionary_words().into_iter().collect();
        last.difference(&memory).cloned().collect()
    }

    /// Note the wired file's words as
    /// last verified on disk (batch 49):
    /// the baseline the next sync tells
    /// external changes from local
    /// unsaved deltas against. A file
    /// that no longer decodes notes
    /// nothing, keeping the last
    /// baseline that stood.
    fn note_dictionary_disk_words(&mut self) {
        if let Some(path) = &self.custom_dictionary
            && let Some(words) = Self::dictionary_disk_state(path)
        {
            self.dictionary_disk_words = Some(words);
        }
    }

    /// The authoritative disk state
    /// (batch 49, Dot PR #66 P2): the
    /// file's words, an empty set for a
    /// confirmed absent file — an
    /// external reset the next act must
    /// preserve, retaining only unsaved
    /// local deltas — or `None` for a
    /// file that stands but cannot be
    /// decoded, which syncs nothing and
    /// reports not saved. Absent and
    /// unreadable never share a path:
    /// the engine saver recreates a
    /// missing file from live memory, so
    /// treating deletion as corruption
    /// would resurrect every old word.
    fn dictionary_disk_state(path: &Path) -> Option<HashSet<String>> {
        match wordcraft_engine::custom_dict::read_custom_dictionary_words_checked(path) {
            Ok(words) => Some(words.into_iter().collect()),
            // Only a positively identified
            // NotFound is an external reset
            // (Dot PR #66 P2): a metadata or
            // read failure that cannot
            // establish absence is unknown,
            // and unknown never synthesizes
            // deletion intent.
            Err(_) => match std::fs::metadata(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(HashSet::new()),
                _ => None,
            },
        }
    }

    /// Sync the in-memory dictionary to
    /// the wired file as it now stands,
    /// under the dictionary lock (batch
    /// 49, Dot PR #66 P2). The baseline
    /// is the file as last verified: if
    /// the file still stands there, no
    /// external change happened and local
    /// unsaved words — added while a save
    /// could not land, standing for this
    /// session as the status said — are
    /// kept, never classified as another
    /// instance's deletion. If the file
    /// moved, the merge is the latest
    /// file plus the local unsaved delta
    /// (adds kept, removals kept), so a
    /// confirmed removal cannot be
    /// resurrected by stale memory and a
    /// confirmed re-add cannot be deleted
    /// by a stale cleanup. A file that no
    /// longer decodes syncs nothing: the
    /// act then reports not saved.
    /// Returns whether the disk state
    /// was reconciled: `false` is
    /// Unknown — the caller must act
    /// strictly memory-only, invoking no
    /// persistence, because a later
    /// engine read succeeding would merge
    /// stale memory over a disk state
    /// never established (Dot PR #66 P2).
    fn sync_dictionary_to_disk(&mut self) -> Result<bool, String> {
        let Some(path) = self.custom_dictionary.clone() else {
            return Ok(true);
        };
        // Test-only transient fault (batch 50, Dot
        // PR #66 P3): this one reconciliation read
        // fails while the file stays writable, so
        // the unknown-state path is proven against
        // a writer that would have landed a save.
        #[cfg(test)]
        if self.dictionary_read_faults > 0 {
            self.dictionary_read_faults -= 1;
            return Ok(false);
        }
        let Some(disk) = Self::dictionary_disk_state(&path) else {
            return Ok(false);
        };
        let Some(last) = self.dictionary_disk_words.clone() else {
            self.dictionary_disk_words = Some(disk);
            return Ok(true);
        };
        let memory: HashSet<String> = self.custom_dictionary_words().into_iter().collect();
        let pending_removals: HashSet<String> = last.difference(&memory).cloned().collect();
        if disk == last && pending_removals.is_empty() {
            return Ok(true);
        }
        let mut target: HashSet<String> = disk.clone();
        for word in memory.difference(&last) {
            target.insert(word.clone());
        }
        for word in &pending_removals {
            target.remove(word);
        }
        // The removal delta names pending
        // removals still on disk too, even
        // though memory already lacks them:
        // the engine's save excludes only
        // the current command's removals
        // from its disk merge (Dot PR #66
        // P2).
        let remove: Vec<String> = memory
            .difference(&target)
            .chain(pending_removals.intersection(&disk))
            .cloned()
            .collect();
        let add: Vec<String> = target.difference(&memory).cloned().collect();
        if remove.is_empty() && add.is_empty() {
            self.dictionary_disk_words = Some(disk);
            return Ok(true);
        }
        let before = self.options_state()?;
        for chunk in remove.chunks(1000) {
            let value = self.run("file.options", serde_json::json!({ "removeWords": chunk }))?;
            Self::verified_options_answer(&value, &before)?;
            for word in chunk {
                Self::verified_dictionary_answer(&value, word, false)?;
            }
        }
        for chunk in add.chunks(1000) {
            let value = self.run("file.options", serde_json::json!({ "addWords": chunk }))?;
            Self::verified_options_answer(&value, &before)?;
            for word in chunk {
                Self::verified_dictionary_answer(&value, word, true)?;
            }
        }
        // Reconcile pending intent once,
        // after every intermediate save
        // (Dot PR #66 P2): a sync command
        // whose write could not land
        // merges disk back into memory on
        // its way, and that merge must
        // never overwrite a removal whose
        // save is still pending.
        for word in &pending_removals {
            wordcraft_engine::proof::remove_word(word);
        }
        self.refresh_proofing_paint();
        self.note_dictionary_disk_words();
        Ok(true)
    }

    /// Run one custom-dictionary act
    /// (batch 49, engine `file.options`
    /// `addWords` / `removeWords`):
    /// exactly that word joins or leaves
    /// the list — the command carries the
    /// one intent, its answer is held to
    /// the whole options state and the
    /// dictionary as they then stand, and
    /// the preferences record beside the
    /// act stands as it stood, so a side
    /// change refuses as a report instead
    /// of persisting unclaimed. No
    /// document edit and no undo step;
    /// the engine classifies the command
    /// pure, so a protected document is
    /// no bar, and the content revision
    /// does not move. The squiggles
    /// repaint at once: an added word
    /// stops flagging wherever it stands,
    /// a removed word flags again.
    /// Persistence is the dictionary
    /// file's, not the preferences
    /// record's — the engine saves it
    /// inside the act when a file is
    /// wired, swallowing a save failure,
    /// so the report verifies the file
    /// itself under the loader's exact
    /// rules and never claims a save
    /// that did not land.
    fn dictionary_word_act(
        &mut self,
        typed: &str,
        add: bool,
    ) -> Result<DictionaryWordReport, String> {
        let word = Self::checked_dictionary_word(typed)?;
        let lock = self.dictionary_lock()?;
        if matches!(lock, DictionaryLock::Unavailable) {
            // Strictly memory-only (Dot
            // PR #66 P2): the word stands
            // or leaves for this session,
            // no persistence command runs
            // uncoordinated, and the disk
            // baseline is untouched so a
            // later coordinated act carries
            // the delta.
            let words_before = self.custom_dictionary_words();
            let standing_before = words_before.contains(&word);
            if add && !standing_before && words_before.len() >= MAX_CUSTOM_DICTIONARY_WORDS {
                return Err(format!(
                    "the custom dictionary already carries {} words, the most \
                     the engine keeps — remove one before adding a new word; \
                     nothing changed",
                    MAX_CUSTOM_DICTIONARY_WORDS
                ));
            }
            if add {
                wordcraft_engine::proof::add_word(&word);
            } else {
                wordcraft_engine::proof::remove_word(&word);
            }
            self.refresh_proofing_paint();
            return Ok(DictionaryWordReport {
                changed: standing_before != add,
                word,
                persistence: DictionaryPersistence::NotSaved,
            });
        }
        let pending = self.pending_dictionary_removals();
        if !self.sync_dictionary_to_disk()? {
            // Unknown disk state: strictly
            // memory-only, no persistence
            // until a reconciliation read
            // succeeds (Dot PR #66 P2). The
            // cap stands as on every path.
            let words_before = self.custom_dictionary_words();
            let standing_before = words_before.contains(&word);
            if add && !standing_before && words_before.len() >= MAX_CUSTOM_DICTIONARY_WORDS {
                return Err(format!(
                    "the custom dictionary already carries {} words, the most \
                     the engine keeps — remove one before adding a new word; \
                     nothing changed",
                    MAX_CUSTOM_DICTIONARY_WORDS
                ));
            }
            if add {
                wordcraft_engine::proof::add_word(&word);
            } else {
                wordcraft_engine::proof::remove_word(&word);
            }
            self.refresh_proofing_paint();
            return Ok(DictionaryWordReport {
                changed: standing_before != add,
                word,
                persistence: DictionaryPersistence::NotSaved,
            });
        }
        let before_words = self.custom_dictionary_words();
        let standing_before = before_words.iter().any(|standing| standing == &word);
        if add && !standing_before && before_words.len() >= MAX_CUSTOM_DICTIONARY_WORDS {
            return Err(format!(
                "the custom dictionary already carries {} words, the most \
                 the engine keeps — remove one before adding a new word; \
                 nothing changed",
                MAX_CUSTOM_DICTIONARY_WORDS
            ));
        }
        let before = self.options_state()?;
        let record_before = self.preferences_snapshot();
        let value = self.run(
            "file.options",
            if add {
                serde_json::json!({ "addWords": [word] })
            } else {
                serde_json::json!({ "removeWords": [word] })
            },
        )?;
        Self::verified_options_answer(&value, &before)?;
        Self::verified_dictionary_answer(&value, &word, add)?;
        if self.options_state()? != before {
            return Err("the engine set the custom dictionary but another option \
                 moved beside it — reload the panel"
                .into());
        }
        if self.preferences_snapshot() != record_before {
            return Err("the engine set the custom dictionary but another \
                 preference moved beside it — reload the panel"
                .into());
        }
        let standing_after = self
            .custom_dictionary_words()
            .iter()
            .any(|standing| standing == &word);
        if standing_after != add {
            return Err("the engine set the custom dictionary but the word does \
                 not stand as the act left it — reload the panel"
                .into());
        }
        self.refresh_proofing_paint();
        // Persistence verified against the
        // file itself, exact entry only
        // (Dot PR #35 P2): an add persists
        // exactly when the file holds the
        // word; a removal persists exactly
        // when a wired file no longer holds
        // it. Unwired, both stand in this
        // process only.
        let persistence = match &self.custom_dictionary {
            None => DictionaryPersistence::SessionOnly,
            Some(path) => {
                // The checked reader, not a
                // plain contains: a file that
                // no longer decodes reads as
                // holding nothing, and a
                // removal over it must not
                // claim persistence from that
                // silence.
                if wordcraft_engine::custom_dict::read_custom_dictionary_words_checked(path)
                    .is_ok_and(|words| words.iter().any(|w| w == &word) == add)
                {
                    DictionaryPersistence::SavedToFile
                } else {
                    DictionaryPersistence::NotSaved
                }
            }
        };
        for pending_word in &pending {
            if !(add && *pending_word == word) {
                wordcraft_engine::proof::remove_word(pending_word);
            }
        }
        self.refresh_proofing_paint();
        self.note_dictionary_disk_words();
        Ok(DictionaryWordReport {
            word,
            changed: standing_before != add,
            persistence,
        })
    }

    /// Add a word to the custom
    /// dictionary (batch 49), verified as
    /// [`Self::dictionary_word_act`]
    /// states. Adding a word already
    /// standing still runs and verifies,
    /// and the report says nothing
    /// changed.
    pub fn add_custom_dictionary_word(
        &mut self,
        typed: &str,
    ) -> Result<DictionaryWordReport, String> {
        self.dictionary_word_act(typed, true)
    }

    /// Remove a word from the custom
    /// dictionary (batch 49), verified as
    /// [`Self::dictionary_word_act`]
    /// states: the word squiggles again
    /// wherever it occurs. Removing a
    /// word not standing still runs and
    /// verifies, and the report says
    /// nothing changed.
    pub fn remove_custom_dictionary_word(
        &mut self,
        typed: &str,
    ) -> Result<DictionaryWordReport, String> {
        self.dictionary_word_act(typed, false)
    }

    /// A folder path as the engine stores
    /// it (batch 48): a leading `~/` (on
    /// Windows also `~\`) expanded
    /// against the home folder — the
    /// engine's own rule, mirrored so the
    /// act's expected standing is known
    /// before the command runs. Anything
    /// else stands as typed, as a path.
    fn expanded_folder(raw: &str) -> Result<String, String> {
        let prefix = if cfg!(windows) && raw.starts_with("~\\") {
            "~\\"
        } else {
            "~/"
        };
        let Some(rest) = raw.strip_prefix(prefix) else {
            return Ok(std::path::PathBuf::from(raw).to_string_lossy().into_owned());
        };
        let home = {
            let (first, second) = if cfg!(windows) {
                ("USERPROFILE", "HOME")
            } else {
                ("HOME", "USERPROFILE")
            };
            [first, second]
                .into_iter()
                .filter_map(std::env::var_os)
                .find(|value| !value.is_empty())
                .map(std::path::PathBuf::from)
        };
        let Some(home) = home else {
            return Err(format!(
                "cannot expand `{prefix}` because HOME or USERPROFILE is not set — nothing changed"
            ));
        };
        if prefix == "~\\"
            && matches!(
                std::path::Path::new(rest).components().next(),
                Some(std::path::Component::Prefix(_) | std::path::Component::RootDir)
            )
        {
            return Err(
                "the default file location must be relative to the home folder — nothing changed"
                    .into(),
            );
        }
        Ok(home.join(rest).to_string_lossy().into_owned())
    }

    /// Hold a `review.trackingOptions`
    /// answer to the record as the act left
    /// it (batch 46): every field the
    /// command names — the exposed toggles,
    /// marks, colours, and move marks
    /// (batch 47), and the unexposed ink
    /// and comment display beside
    /// them, plus the
    /// document's own track-moves setting
    /// the command also reports — each
    /// describing the standing record, or
    /// the act refuses as a report instead
    /// of claiming the intent alone landed.
    /// A side change in a field this panel
    /// does not expose is still a change a
    /// save would persist unclaimed.
    fn verified_tracking_answer(
        value: &serde_json::Value,
        record: &Preferences,
        track_moves: bool,
    ) -> Result<(), String> {
        let bad = |what: &str| {
            format!(
                "the engine's Track Changes Options answer does not describe {what} as it now stands — the act may have landed; reload the panel"
            )
        };
        let markup = &record.markup;
        for (key, want) in [
            ("comments", markup.comments),
            ("ink", markup.ink),
            ("insertionsDeletions", markup.insertions_deletions),
            ("formatting", markup.formatting),
            ("trackFormatting", markup.track_formatting),
            ("trackMoves", track_moves),
        ] {
            if value.get(key).and_then(serde_json::Value::as_bool) != Some(want) {
                return Err(bad(key));
            }
        }
        for (key, want) in [
            ("balloons", markup.balloons.name()),
            ("commentDisplay", markup.comment_display.name()),
            ("insertMark", markup.insert_mark.name()),
            ("deleteMark", markup.delete_mark.name()),
            ("changedLines", markup.changed_lines.name()),
            ("moveFromMark", markup.move_from_mark.name()),
            ("moveToMark", markup.move_to_mark.name()),
        ] {
            if value.get(key).and_then(serde_json::Value::as_str) != Some(want) {
                return Err(bad(key));
            }
        }
        for (key, colour, automatic) in [
            ("insertColor", markup.insert_color, "byAuthor"),
            ("deleteColor", markup.delete_color, "byAuthor"),
            ("changedLinesColor", markup.changed_lines_color, "auto"),
            ("moveFromColor", markup.move_from_color, "byAuthor"),
            ("moveToColor", markup.move_to_color, "byAuthor"),
        ] {
            let want = colour.map_or_else(|| automatic.to_string(), |colour| colour.hex());
            if value.get(key).and_then(serde_json::Value::as_str) != Some(want.as_str()) {
                return Err(bad(key));
            }
        }
        Ok(())
    }

    /// Run one Track Changes Options intent
    /// (batch 46, engine
    /// `review.trackingOptions`): exactly
    /// the named field moves — the command
    /// carries the one intent, its answer
    /// is held to the whole markup record
    /// as the act left it (unexposed fields
    /// included), and the whole preferences
    /// record beside the intended field
    /// stands as it stood. The document's
    /// track-moves setting is never sent:
    /// it is the document's, an undo step
    /// under protection, and this panel
    /// sets the user's options only — so a
    /// protected document is no bar, no
    /// document edit and no undo step stand,
    /// and the content revision does not
    /// move. The layout refreshes and the
    /// paint generation bumps: hidden
    /// deletions join or leave the layout,
    /// and the marks paint or clear at
    /// once. Setting the value already
    /// standing still runs and verifies.
    /// The host saves the record after the
    /// act (batch 42).
    fn set_tracking_option(
        &mut self,
        what: &str,
        params: serde_json::Value,
        expected: OptionsState,
        record_expected: Preferences,
    ) -> Result<OptionsState, String> {
        let track_moves = self.session.doc.settings.track_moves;
        let value = self.run("review.trackingOptions", params)?;
        Self::verified_tracking_answer(&value, &record_expected, track_moves)?;
        self.verified_preference_act(what, expected, record_expected)
    }

    /// Set one Track Changes toggle (batch
    /// 46): comments, insertions and
    /// deletions, formatting, or track
    /// formatting, verified as
    /// [`Self::set_tracking_option`] states.
    pub fn set_tracking_toggle(
        &mut self,
        toggle: TrackingToggle,
        on: bool,
    ) -> Result<bool, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        for (standing, value) in &mut expected.tracking {
            if *standing == toggle {
                *value = on;
            }
        }
        match toggle {
            TrackingToggle::Comments => record_expected.markup.comments = on,
            TrackingToggle::InsertionsDeletions => record_expected.markup.insertions_deletions = on,
            TrackingToggle::Formatting => record_expected.markup.formatting = on,
            TrackingToggle::TrackFormatting => record_expected.markup.track_formatting = on,
        }
        let mut params = serde_json::Map::new();
        params.insert(toggle.key().to_string(), serde_json::json!(on));
        let after = self.set_tracking_option(
            &format!("the {:?} tracking option", toggle.key()),
            serde_json::Value::Object(params),
            expected,
            record_expected,
        )?;
        Ok(after.tracking_on(toggle))
    }

    /// Set how inserted text is marked
    /// (batch 46), verified as
    /// [`Self::set_tracking_option`] states.
    pub fn set_insert_mark(
        &mut self,
        choice: InsertMarkChoice,
    ) -> Result<InsertMarkChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        expected.insert_mark = choice;
        record_expected.markup.insert_mark = choice.engine();
        let after = self.set_tracking_option(
            "the insertions mark",
            serde_json::json!({ "insertMark": choice.key() }),
            expected,
            record_expected,
        )?;
        Ok(after.insert_mark)
    }

    /// Set how deleted text is marked
    /// (batch 46), verified as
    /// [`Self::set_tracking_option`] states.
    /// `Hidden` takes the deleted text out
    /// of the layout with it.
    pub fn set_delete_mark(
        &mut self,
        choice: DeleteMarkChoice,
    ) -> Result<DeleteMarkChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        expected.delete_mark = choice;
        record_expected.markup.delete_mark = choice.engine();
        let after = self.set_tracking_option(
            "the deletions mark",
            serde_json::json!({ "deleteMark": choice.key() }),
            expected,
            record_expected,
        )?;
        Ok(after.delete_mark)
    }

    /// Set where the changed-lines bar
    /// stands (batch 46), verified as
    /// [`Self::set_tracking_option`] states.
    pub fn set_changed_lines(
        &mut self,
        choice: ChangedLinesChoice,
    ) -> Result<ChangedLinesChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        expected.changed_lines = choice;
        record_expected.markup.changed_lines = choice.engine();
        let after = self.set_tracking_option(
            "the changed-lines bar",
            serde_json::json!({ "changedLines": choice.key() }),
            expected,
            record_expected,
        )?;
        Ok(after.changed_lines)
    }

    /// Set one markup colour (batch 47),
    /// verified as
    /// [`Self::set_tracking_option`]
    /// states: exactly that colour moves,
    /// the answer is held to the whole
    /// markup record, and the record beside
    /// it stands. `None` restores the
    /// automatic standing (by author;
    /// automatic for the changed-lines
    /// bar). A colour past `0xFF_FFFF`
    /// refuses before any command runs —
    /// it names no `RRGGBB` the engine
    /// could store. The revisions repaint
    /// in the colour at once through the
    /// display record; no document edit and
    /// no undo step stand, and a protected
    /// document is no bar. The host saves
    /// the record after the act (batch 42).
    pub fn set_markup_colour(
        &mut self,
        target: MarkupColourTarget,
        colour: Option<u32>,
    ) -> Result<Option<u32>, String> {
        if let Some(rgb) = colour
            && rgb > 0xFF_FFFF
        {
            return Err(format!(
                "{rgb:#X} is not a colour like #C00000 — nothing changed"
            ));
        }
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        match target {
            MarkupColourTarget::Insertions => {
                expected.insert_colour = colour;
                record_expected.markup.insert_color = colour.map(rgb_engine);
            }
            MarkupColourTarget::Deletions => {
                expected.delete_colour = colour;
                record_expected.markup.delete_color = colour.map(rgb_engine);
            }
            MarkupColourTarget::ChangedLines => {
                expected.changed_lines_colour = colour;
                record_expected.markup.changed_lines_color = colour.map(rgb_engine);
            }
            MarkupColourTarget::MoveFrom => {
                expected.move_from_colour = colour;
                record_expected.markup.move_from_color = colour.map(rgb_engine);
            }
            MarkupColourTarget::MoveTo => {
                expected.move_to_colour = colour;
                record_expected.markup.move_to_color = colour.map(rgb_engine);
            }
        }
        let mut params = serde_json::Map::new();
        params.insert(
            target.key().to_string(),
            serde_json::json!(colour.map_or_else(
                || target.automatic_key().to_string(),
                |rgb| format!("{rgb:06X}")
            )),
        );
        let after = self.set_tracking_option(
            &format!("the {}", target.label().to_lowercase()),
            serde_json::Value::Object(params),
            expected,
            record_expected,
        )?;
        Ok(after.markup_colour(target))
    }

    /// Set how moved-from text is marked
    /// (batch 47), verified as
    /// [`Self::set_tracking_option`]
    /// states. `Hidden` takes the
    /// moved-away text out of the layout
    /// with it, as the deletions mark does
    /// for ordinary deletions — and only
    /// for moved-away text: an ordinary
    /// deletion follows its own mark.
    pub fn set_move_from_mark(
        &mut self,
        choice: DeleteMarkChoice,
    ) -> Result<DeleteMarkChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        expected.move_from_mark = choice;
        record_expected.markup.move_from_mark = choice.engine();
        let after = self.set_tracking_option(
            "the moved-from mark",
            serde_json::json!({ "moveFromMark": choice.key() }),
            expected,
            record_expected,
        )?;
        Ok(after.move_from_mark)
    }

    /// Set how moved-to text is marked
    /// (batch 47), verified as
    /// [`Self::set_tracking_option`]
    /// states. `None` stands it plain, in
    /// no colour, as the engine states.
    pub fn set_move_to_mark(
        &mut self,
        choice: InsertMarkChoice,
    ) -> Result<InsertMarkChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        expected.move_to_mark = choice;
        record_expected.markup.move_to_mark = choice.engine();
        let after = self.set_tracking_option(
            "the moved-to mark",
            serde_json::json!({ "moveToMark": choice.key() }),
            expected,
            record_expected,
        )?;
        Ok(after.move_to_mark)
    }

    /// Set where revisions stand (batch
    /// 47), verified as
    /// [`Self::set_tracking_option`]
    /// states. `Revisions` takes tracked
    /// body deletions out of the screen
    /// layout for balloons this frontend
    /// does not paint — they stand hidden
    /// while insertions and deletions stand
    /// shown, which the panel states where
    /// the choice stands; `Inline` and
    /// `CommentsAndFormatting` bring them
    /// back into the text. The layout
    /// refreshes with the act, so the
    /// deletions hide or return at once.
    pub fn set_balloons(&mut self, choice: BalloonChoice) -> Result<BalloonChoice, String> {
        let mut expected = self.options_state()?;
        let mut record_expected = self.preferences_snapshot();
        expected.balloons = choice;
        record_expected.markup.balloons = choice.engine();
        let after = self.set_tracking_option(
            "the balloons choice",
            serde_json::json!({ "balloons": choice.key() }),
            expected,
            record_expected,
        )?;
        Ok(after.balloons)
    }

    /// The Insert key (batch 44): switch
    /// overtype on or off, but only while
    /// the Insert-key preference stands on
    /// — off, the key does nothing and
    /// `None` says so, as in Word. The
    /// switch runs the same verified act
    /// as the panel's overtype toggle, so
    /// the host saves the record after it
    /// the same way.
    pub fn toggle_overtype_insert_key(&mut self) -> Result<Option<bool>, String> {
        if !self.session.prefs.insert_key_overtype {
            return Ok(None);
        }
        let on = !self.session.prefs.overtype;
        self.set_options_toggle(OptionsToggle::Overtype, on)
            .map(Some)
    }

    /// Add or replace an AutoCorrect entry
    /// (batch 41, engine `tools.autocorrect`
    /// `add`): the trimmed `from` becomes the
    /// user's entry for the trimmed `to`,
    /// replacing a built-in entry of that
    /// `from` (which stands shadowed) or the
    /// user's own earlier one, and the report
    /// says which. An unusable `from` or `to`
    /// refuses before any command runs. A new
    /// user entry at the engine's limit —
    /// including one replacing a built-in,
    /// which still adds a user entry —
    /// refuses before any command runs;
    /// replacing the user's own entry adds no
    /// row and stands allowed at the limit.
    pub fn add_autocorrect_entry(
        &mut self,
        from: &str,
        to: &str,
    ) -> Result<AutoCorrectEntryReport, String> {
        let from = Self::checked_autocorrect_from(from)?;
        let to = Self::checked_autocorrect_to(to)?;
        let before = self.autocorrect_state()?;
        let standing = before.entries.iter().find(|row| row.from == from);
        let replaced_built_in = standing.is_some_and(|row| row.built_in);
        let replaced_user = standing.is_some_and(|row| !row.built_in);
        if !replaced_user && before.user_entries() >= Self::MAX_AUTOCORRECT_ENTRIES {
            return Err(format!(
                "this session already carries {} AutoCorrect entries of \
                 your own, the most the engine keeps — delete one before \
                 adding a new entry; nothing changed",
                Self::MAX_AUTOCORRECT_ENTRIES
            ));
        }
        let after = self.run_autocorrect(serde_json::json!({
            "add": { "from": from, "to": to }
        }))?;
        let mut expected = before;
        expected.entries.retain(|row| row.from != from);
        expected.entries.push(AutoCorrectEntryRow {
            from: from.to_string(),
            to: to.to_string(),
            built_in: false,
        });
        // The engine's own list order: by the
        // lowercased `from`, then the `from`
        // itself.
        expected.entries.sort_by(|x, y| {
            x.from
                .to_lowercase()
                .cmp(&y.from.to_lowercase())
                .then_with(|| x.from.cmp(&y.from))
        });
        Self::verified_autocorrect(after, &expected, "added an AutoCorrect entry")?;
        Ok(AutoCorrectEntryReport {
            from: from.to_string(),
            to: to.to_string(),
            replaced_built_in,
            replaced_user,
        })
    }

    /// Delete an AutoCorrect entry (batch 41,
    /// engine `tools.autocorrect` `delete`):
    /// the captured row — `from`, `to`, and
    /// built-in or the user's — must still
    /// stand exactly, or the delete refuses
    /// with nothing changed. Deleting a
    /// built-in marks it removed; deleting the
    /// user's entry removes it, and one that
    /// shadowed a built-in takes the built-in
    /// with it (the engine marks it removed
    /// too) until the entry is re-added — the
    /// report says when that happened.
    pub fn delete_autocorrect_entry(
        &mut self,
        row: &AutoCorrectEntryRow,
    ) -> Result<AutoCorrectDeleteReport, String> {
        let before = self.autocorrect_state()?;
        if !before.entries.iter().any(|standing| standing == row) {
            return Err(format!(
                "AutoCorrect entry {:?} no longer stands as shown — \
                 reload the panel; nothing deleted",
                row.from
            ));
        }
        let shadowed_built_in = !row.built_in
            && wordcraft_engine::cmd::tools::AUTOCORRECT
                .iter()
                .any(|(from, _)| *from == row.from);
        let after = self.run_autocorrect(serde_json::json!({ "delete": row.from }))?;
        let mut expected = before;
        expected.entries.retain(|standing| standing != row);
        Self::verified_autocorrect(after, &expected, "deleted an AutoCorrect entry")?;
        Ok(AutoCorrectDeleteReport {
            from: row.from.clone(),
            built_in: row.built_in,
            shadowed_built_in,
        })
    }

    /// Add an AutoCorrect exception (batch 41,
    /// engine `tools.autocorrect`
    /// `addException` /
    /// `addInitialCapsException`): one word,
    /// checked before any command runs, a
    /// first-letter exception lowercased as
    /// stored. Adding a word that already
    /// stands changes nothing and the report
    /// says it already stood; adding a
    /// built-in first-letter exception that
    /// had been deleted restores it. A new
    /// INitial CAps exception at the engine's
    /// limit refuses before any command runs;
    /// a first-letter word at the limit still
    /// runs, because it may be a deleted
    /// built-in restoring (the engine does not
    /// export its built-in list to tell here) —
    /// and if it was new, the engine's silent
    /// no-op is caught and named, with nothing
    /// changed.
    pub fn add_autocorrect_exception(
        &mut self,
        kind: AutoCorrectExceptionKind,
        word: &str,
    ) -> Result<AutoCorrectExceptionReport, String> {
        let word = Self::checked_autocorrect_exception(kind, word)?;
        let before = self.autocorrect_state()?;
        let list = match kind {
            AutoCorrectExceptionKind::FirstLetter => &before.exceptions,
            AutoCorrectExceptionKind::InitialCaps => &before.initial_caps_exceptions,
        };
        let standing = list.iter().find(|row| row.word == word);
        let already_standing = standing.is_some();
        if kind == AutoCorrectExceptionKind::InitialCaps
            && !already_standing
            && list.iter().filter(|row| !row.built_in).count() >= Self::MAX_AUTOCORRECT_ENTRIES
        {
            return Err(format!(
                "this session already carries {} INitial CAps exceptions \
                 of your own, the most the engine keeps — delete one \
                 before adding another; nothing changed",
                Self::MAX_AUTOCORRECT_ENTRIES
            ));
        }
        let params = match kind {
            AutoCorrectExceptionKind::FirstLetter => {
                serde_json::json!({ "addException": word })
            }
            AutoCorrectExceptionKind::InitialCaps => {
                serde_json::json!({ "addInitialCapsException": word })
            }
        };
        let after = self.run_autocorrect(params)?;
        let after_list = match kind {
            AutoCorrectExceptionKind::FirstLetter => &after.exceptions,
            AutoCorrectExceptionKind::InitialCaps => &after.initial_caps_exceptions,
        };
        let Some(row) = after_list.iter().find(|row| row.word == word) else {
            // The engine kept nothing: at the
            // limit its add is a silent no-op,
            // and nothing else changed either —
            // verified whole before saying so.
            Self::verified_autocorrect(after, &before, "added an exception")?;
            return Err(format!(
                "this session already carries {} {} of your own, the \
                 most the engine keeps — delete one before adding \
                 another; nothing changed",
                Self::MAX_AUTOCORRECT_ENTRIES,
                kind.label()
            ));
        };
        let report = AutoCorrectExceptionReport {
            kind,
            word: word.clone(),
            built_in: row.built_in,
            restored_built_in: !already_standing && row.built_in,
            already_standing,
        };
        let mut expected = before;
        if !already_standing {
            match kind {
                AutoCorrectExceptionKind::FirstLetter => {
                    expected.exceptions.push(row.clone());
                    expected.exceptions.sort_by(|x, y| x.word.cmp(&y.word));
                }
                AutoCorrectExceptionKind::InitialCaps => {
                    expected.initial_caps_exceptions.push(row.clone());
                }
            }
        }
        Self::verified_autocorrect(after, &expected, "added an exception")?;
        Ok(report)
    }

    /// Delete an AutoCorrect exception (batch
    /// 41, engine `tools.autocorrect`
    /// `deleteException` /
    /// `deleteInitialCapsException`): the
    /// captured row must still stand exactly,
    /// or the delete refuses with nothing
    /// changed. A built-in first-letter
    /// exception deletes (and can be re-added);
    /// a built-in INitial CAps exception
    /// cannot — the engine keeps no removed
    /// list for it — so that row refuses here,
    /// before any command runs, rather than
    /// silently standing.
    pub fn delete_autocorrect_exception(
        &mut self,
        row: &AutoCorrectExceptionRow,
    ) -> Result<(), String> {
        if row.kind == AutoCorrectExceptionKind::InitialCaps && row.built_in {
            return Err(format!(
                "{:?} is a built-in INitial CAps exception and the \
                 engine cannot delete it — nothing changed",
                row.word
            ));
        }
        let before = self.autocorrect_state()?;
        let list = match row.kind {
            AutoCorrectExceptionKind::FirstLetter => &before.exceptions,
            AutoCorrectExceptionKind::InitialCaps => &before.initial_caps_exceptions,
        };
        if !list.iter().any(|standing| standing == row) {
            return Err(format!(
                "{} {:?} no longer stands as shown — reload the panel; \
                 nothing deleted",
                row.kind.label(),
                row.word
            ));
        }
        let params = match row.kind {
            AutoCorrectExceptionKind::FirstLetter => {
                serde_json::json!({ "deleteException": row.word })
            }
            AutoCorrectExceptionKind::InitialCaps => {
                serde_json::json!({ "deleteInitialCapsException": row.word })
            }
        };
        let after = self.run_autocorrect(params)?;
        let mut expected = before;
        match row.kind {
            AutoCorrectExceptionKind::FirstLetter => {
                if let Some(index) = expected
                    .exceptions
                    .iter()
                    .position(|standing| standing == row)
                {
                    expected.exceptions.remove(index);
                }
            }
            AutoCorrectExceptionKind::InitialCaps => {
                if let Some(index) = expected
                    .initial_caps_exceptions
                    .iter()
                    .position(|standing| standing == row)
                {
                    expected.initial_caps_exceptions.remove(index);
                }
            }
        }
        Self::verified_autocorrect(after, &expected, "deleted an exception")?;
        Ok(())
    }

    /// Macros for the panel (batch 43,
    /// engine `tools.macros`): this
    /// session's macros and the recording
    /// standing, read from the session's
    /// own store — the engine command with
    /// no parameters answers the same map,
    /// but reading it here mutates nothing
    /// at all and a protected document
    /// still lists, as the building-block
    /// and AutoCorrect lists read. Macros
    /// live in this session only: in no
    /// document and no preferences file,
    /// gone when the session ends. A
    /// session carrying more macros than
    /// the panel lists refuses whole,
    /// named; one macro past the step or
    /// parameter caps, or carrying a step
    /// the panel will not run, lists with
    /// the refusal in its row and still
    /// deletes.
    pub fn macros_state(&self) -> Result<MacrosState, String> {
        if self.session.macros.len() > MAX_MACROS {
            return Err(format!(
                "this session carries {} macros, more than the {} the \
                 panel lists — nothing changed",
                self.session.macros.len(),
                MAX_MACROS
            ));
        }
        Ok(MacrosState {
            macros: self
                .session
                .macros
                .iter()
                .map(|(name, steps)| self.macro_row(name, steps))
                .collect(),
            recording: self
                .session
                .recording
                .as_ref()
                .map(|(name, steps)| MacroRecording {
                    name: name.clone(),
                    steps: steps.len(),
                }),
        })
    }

    /// One macro row as it stands (batch
    /// 43): name and steps whole, with the
    /// run refusal the audit finds, if any.
    fn macro_row(&self, name: &str, steps: &[(String, serde_json::Value)]) -> MacroRow {
        let steps: Vec<MacroStep> = steps
            .iter()
            .map(|(command, params)| MacroStep {
                command: command.clone(),
                params: params.clone(),
            })
            .collect();
        let blocked = self.macro_blocked(&steps);
        MacroRow {
            name: name.to_string(),
            steps,
            blocked,
        }
    }

    /// Why the panel will not run these
    /// steps (batch 43), or `None` when it
    /// may. The audit stands before any
    /// step runs, so a refused macro lands
    /// nothing — the engine itself would
    /// run the steps in order and stop at
    /// the failure with the earlier steps
    /// standing. Refused: more steps than
    /// the engine's own run cap, more
    /// parameter bytes than the panel
    /// allows, a step carrying a password
    /// parameter (recording strips one, so
    /// it arrived by another route), a
    /// path-backed step (one that reads or
    /// writes a file by a recorded path:
    /// replay would reread whatever the
    /// file holds then, and a failure
    /// could print the path), an unknown
    /// command (the engine would fail on
    /// it partway), and a dangerous
    /// command — macro and recording
    /// commands themselves (recursion and
    /// the recording toggle), undo / redo /
    /// repeat, file commands, session and
    /// preference tools, template defaults,
    /// and protection changes. What a
    /// recording legitimately captures —
    /// typing, formatting, caret and
    /// selection moves, ordinary edits —
    /// runs.
    fn macro_blocked(&self, steps: &[MacroStep]) -> Option<String> {
        if steps.len() > MAX_MACRO_STEPS {
            return Some(format!(
                "{} steps, more than the {} the panel runs",
                steps.len(),
                MAX_MACRO_STEPS
            ));
        }
        let params_bytes: usize = steps.iter().map(|step| step.params.to_string().len()).sum();
        if params_bytes > MAX_MACRO_PARAMS_BYTES {
            return Some(format!(
                "step parameters of {params_bytes} bytes, more than the \
                 {} the panel runs",
                MAX_MACRO_PARAMS_BYTES
            ));
        }
        for (index, step) in steps.iter().enumerate() {
            let id: String = step.command.chars().take(64).collect();
            if Self::macro_params_carry_password(&step.params) {
                return Some(format!(
                    "step {} ({id}) carries a password parameter",
                    index + 1
                ));
            }
            if let Some(key) = Self::macro_step_path_backed(&step.command, &step.params) {
                if key == "url" {
                    return Some(format!(
                        "step {} ({id}) carries a `url` parameter in a \
                         form the panel will not run — only a web \
                         (`http:` / `https:`), `mailto:`, in-document \
                         anchor (`#…`), or plain relative document \
                         target (one filename, no directory) hyperlink \
                         stands, stored as document content and never \
                         read on replay; every local path form and \
                         every other scheme refuses",
                        index + 1
                    ));
                }
                return Some(format!(
                    "step {} ({id}) carries a `{key}` parameter — the \
                     panel will not run a step that reads or writes a \
                     file by a recorded path, so a changed file is \
                     never reread on replay",
                    index + 1
                ));
            }
            if Self::macro_step_dangerous(&step.command) {
                return Some(format!(
                    "step {} ({id}) is a command the panel will not run \
                     from a macro",
                    index + 1
                ));
            }
            if self.session.registry.get(&step.command).is_none() {
                return Some(format!(
                    "step {} ({id}) is not a command this version knows",
                    index + 1
                ));
            }
        }
        None
    }

    /// Whether a step's parameters carry a
    /// password anywhere inside them (batch
    /// 43). Recording strips a top-level
    /// password before a step is captured,
    /// so one standing here arrived by
    /// another route and never runs.
    fn macro_params_carry_password(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(map) => map.iter().any(|(key, value)| {
                key.eq_ignore_ascii_case("password") || Self::macro_params_carry_password(value)
            }),
            serde_json::Value::Array(items) => items.iter().any(Self::macro_params_carry_password),
            _ => false,
        }
    }

    /// The parameter key that makes a step
    /// path-backed (batch 43, Dot PR #60
    /// P2), or `None` when the step carries
    /// no file by path. Judged by effect
    /// and parameters, not by command
    /// prefix: the audit enumerates every
    /// registered command whose spec or
    /// handler takes a path — recorded
    /// `insert.picture` / `picture.change`
    /// (a `data` step beside the path still
    /// refuses: the path stands recorded),
    /// `insert.textFromFile`,
    /// `insert.object`, `styles.copyFrom`,
    /// `styles.organizer`,
    /// `mailings.recipients`,
    /// `mailings.finish` (saves the merged
    /// document to the path),
    /// `review.compare` / `review.combine`
    /// (`path` and `original`),
    /// `references.sources` (`import`),
    /// `font.add`, `tools.attachTemplate`,
    /// `tools.updateStyles`,
    /// `file.listTemplates` (`dir`), and
    /// the `file.*` path commands — plus a
    /// generic rule for a command added
    /// later: a string parameter, at any
    /// depth, under a path / file / folder
    /// / dictionary / template key. The
    /// value's shape keeps structural
    /// parameters standing: a shape or
    /// equation `path` is an array of node
    /// indices, and `dir` / `template`
    /// enums (`equation.move`,
    /// `shape.textDirection`) are not
    /// folders, so those keys refuse only
    /// on the commands enumerated above.
    /// A hyperlink is document content, not
    /// a file read, and its form is
    /// validated explicitly
    /// ([`Self::macro_link_url_allowed`]):
    /// a web, `mailto:`, in-document
    /// anchor, or plain relative document
    /// target stands stored in the
    /// document, read by no replay; a
    /// `file:` address, every other local
    /// path form, and every other scheme
    /// refuses. The key name is all a
    /// refusal ever prints — never the
    /// address itself.
    fn macro_step_path_backed(command: &str, params: &serde_json::Value) -> Option<&'static str> {
        // Commands whose whole effect is a
        // file, a download, or a preference
        // outside the document, whatever
        // parameters they carry: adding a
        // word writes the custom dictionary,
        // a language pack downloads and
        // installs (or is removed), a font
        // installs into the user font folder
        // (or is removed), and the preferred
        // proofing language saves a default.
        // None is recordable — each is pure
        // and not caret / selection — so one
        // standing here arrived by another
        // route and never runs.
        if matches!(
            command,
            "review.addToDictionary"
                | "review.language.preferred"
                | "proof.installPack"
                | "proof.removePack"
                | "font.add"
                | "font.remove"
                | "font.loadSystem"
        ) {
            return Some("file");
        }
        // Enumerated command + key pairs
        // whose key is not path-shaped on
        // its own (`import`, `original`,
        // `dir`), or whose command must
        // refuse even beside embedded data.
        const ENUMERATED: &[(&str, &str)] = &[
            ("insert.picture", "path"),
            ("picture.change", "path"),
            ("insert.textFromFile", "path"),
            ("insert.object", "path"),
            ("styles.copyFrom", "path"),
            ("styles.organizer", "path"),
            ("mailings.recipients", "path"),
            ("mailings.finish", "path"),
            ("review.compare", "path"),
            ("review.compare", "original"),
            ("review.combine", "path"),
            ("review.combine", "original"),
            ("references.sources", "import"),
            ("font.add", "path"),
            ("tools.attachTemplate", "path"),
            ("tools.updateStyles", "path"),
            ("file.listTemplates", "dir"),
        ];
        if let Some(map) = params.as_object() {
            for (listed, key) in ENUMERATED {
                if command == *listed && map.get(*key).is_some_and(serde_json::Value::is_string) {
                    return Some(key);
                }
            }
            if command == "insert.link"
                && map
                    .get("url")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|url| !Self::macro_link_url_allowed(url))
            {
                return Some("url");
            }
            if command == "proof.packs"
                && map.get("refresh").and_then(serde_json::Value::as_bool) == Some(true)
            {
                return Some("file");
            }
        }
        Self::macro_params_carry_path(params)
    }

    /// Whether a recorded hyperlink address
    /// stands in a form the panel runs
    /// (batch 43, Dot PR #60 P3), validated
    /// explicitly rather than by refusing a
    /// list of local spellings. Exactly
    /// four forms stand, each stored as
    /// document content and read by no
    /// replay: a web address (`http://` or
    /// `https://` with an authority), a
    /// `mailto:` address, an in-document
    /// anchor (`#` and a name), and a plain
    /// relative document target — one
    /// filename segment such as
    /// `quarterly-notes.docx`, optionally
    /// carrying a `?query` or `#fragment`,
    /// with no directory. Everything else
    /// refuses: a `file:` address, an
    /// absolute, home-relative, `./` or
    /// `../` path, a directory-relative
    /// path (`folder/notes.docx`), a drive
    /// or UNC path, a protocol-relative
    /// address, and every other scheme
    /// (`tel:`, `data:`, `javascript:`, …).
    /// No form carries a space, a control
    /// character, a backslash, or a quote. The
    /// relative target is judged decoded as well
    /// as spelled (batch 44, Dot PR #60 P3):
    /// every percent escape must be well-formed
    /// hex, and what it decodes to must not be a
    /// separator (`%2F`, `%5C`), a drive colon
    /// (`%3A`), or a control — `a%2Fb.docx` is a
    /// directory wearing one filename's spelling
    /// and refuses like `a/b.docx`, while a valid
    /// encoded filename (`my%20notes.docx`)
    /// stands. The decoded name must not be a
    /// dot segment (`%2e%2e`) or end in a dot
    /// either. The query / fragment suffix keeps
    /// its escapes well-formed; a decoded
    /// separator there names no path.
    fn macro_link_url_allowed(url: &str) -> bool {
        let url = url.trim();
        if url.is_empty()
            || url
                .chars()
                .any(|c| c.is_control() || matches!(c, ' ' | '\\' | '"' | '<' | '>'))
        {
            return false;
        }
        let lower = url.to_ascii_lowercase();
        for scheme in ["https://", "http://"] {
            if let Some(rest) = lower.strip_prefix(scheme) {
                let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
                return !authority.is_empty()
                    && authority
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphanumeric() || c == '[')
                    && authority.chars().all(|c| {
                        c.is_alphanumeric() || matches!(c, '.' | '-' | ':' | '@' | '_' | '[' | ']')
                    })
                    && !authority.contains("..");
            }
        }
        if let Some(rest) = lower.strip_prefix("mailto:") {
            let address = rest.split('?').next().unwrap_or_default();
            return !address.contains('/')
                && address
                    .split_once('@')
                    .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty());
        }
        if let Some(anchor) = url.strip_prefix('#') {
            return !anchor.is_empty()
                && anchor
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
        }
        // A plain relative document target:
        // one filename segment, then an
        // optional query or fragment. A
        // colon anywhere in the segment is a
        // scheme or a drive, a slash is a
        // directory — both refuse above by
        // never matching this form.
        let (name, suffix) = match url.find(['?', '#']) {
            Some(at) => (&url[..at], Some(&url[at + 1..])),
            None => (url, None),
        };
        // The name decoded: `None` on a malformed
        // escape or a decoded separator, colon,
        // or control (batch 44). A decoded space
        // stands — `my%20notes.docx` is one
        // filename, encoded.
        let Some(decoded) = Self::macro_link_name_decoded(name) else {
            return false;
        };
        !name.is_empty()
            && name.chars().next().is_some_and(char::is_alphanumeric)
            && !name.contains("..")
            && !name.ends_with('.')
            && decoded != "."
            && decoded != ".."
            && !decoded.ends_with('.')
            && name.chars().all(|c| {
                c.is_alphanumeric()
                    || matches!(
                        c,
                        '.' | '_'
                            | '~'
                            | '%'
                            | '+'
                            | '-'
                            | '('
                            | ')'
                            | '\''
                            | '@'
                            | '&'
                            | '='
                            | ';'
                            | ','
                    )
            })
            && suffix.is_none_or(|suffix| {
                !suffix.is_empty()
                    && Self::macro_link_escapes_well_formed(suffix)
                    && suffix.chars().all(|c| {
                        c.is_alphanumeric()
                            || matches!(c, '.' | '_' | '~' | '%' | '+' | '-' | '=' | '&' | ';')
                    })
            })
    }

    /// Whether every percent escape in `text`
    /// is well-formed hex (batch 44): a bare
    /// `%`, a short escape (`%2`), or a non-hex
    /// escape (`%zz`) is malformed and refuses,
    /// so a target no decoder could read the
    /// same way twice never stands.
    fn macro_link_escapes_well_formed(text: &str) -> bool {
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'%' {
                if at + 2 >= bytes.len()
                    || !bytes[at + 1].is_ascii_hexdigit()
                    || !bytes[at + 2].is_ascii_hexdigit()
                {
                    return false;
                }
                at += 3;
            } else {
                at += 1;
            }
        }
        true
    }

    /// A relative target's filename segment
    /// percent-decoded (batch 44), or `None`
    /// when an escape is malformed or decodes
    /// to a separator (`/`, `\`), a drive /
    /// scheme colon, or a control character —
    /// the decoded form is what a file system
    /// or another reader would open, so it is
    /// judged, not only the spelling. Bytes
    /// past ASCII decode as their Latin-1
    /// character for the dot-segment check;
    /// the name's own charset already bounds
    /// what stands unencoded.
    fn macro_link_name_decoded(name: &str) -> Option<String> {
        if !Self::macro_link_escapes_well_formed(name) {
            return None;
        }
        let bytes = name.as_bytes();
        let mut decoded = String::new();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'%' {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).ok()?;
                let byte = u8::from_str_radix(hex, 16).ok()?;
                if matches!(byte, b'/' | b'\\' | b':') || byte.is_ascii_control() {
                    return None;
                }
                decoded.push(byte as char);
                at += 3;
            } else {
                // The segment's charset is ASCII
                // by the caller's check; copy the
                // whole character regardless.
                let rest = &name[at..];
                let c = rest.chars().next()?;
                decoded.push(c);
                at += c.len_utf8();
            }
        }
        Some(decoded)
    }

    /// The path-shaped parameter key a
    /// step's parameters carry a string
    /// under, at any depth (batch 43), or
    /// `None`. The generic half of the
    /// path audit: a command added to the
    /// engine later that takes a `path`,
    /// `file`, `folder`, `directory`,
    /// `filename`, `dictionary`,
    /// `customDictionary`, `templatePath`,
    /// or `templatesFolder` string stands
    /// refused until it is judged, exactly
    /// as a new command in a dangerous
    /// family does. Only a string value
    /// counts — a structural `path` array
    /// of node indices is not a file.
    fn macro_params_carry_path(value: &serde_json::Value) -> Option<&'static str> {
        const KEYS: &[&str] = &[
            "path",
            "file",
            "folder",
            "directory",
            "filename",
            "dictionary",
            "customDictionary",
            "templatePath",
            "templatesFolder",
        ];
        match value {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    if value.is_string()
                        && let Some(listed) =
                            KEYS.iter().find(|listed| key.eq_ignore_ascii_case(listed))
                    {
                        return Some(listed);
                    }
                    if let Some(found) = Self::macro_params_carry_path(value) {
                        return Some(found);
                    }
                }
                None
            }
            serde_json::Value::Array(items) => items.iter().find_map(Self::macro_params_carry_path),
            _ => None,
        }
    }

    /// The safe category of an engine
    /// error (batch 43, Dot PR #60 P2):
    /// the engine's own error kinds, named
    /// from the message's fixed prefix and
    /// nothing else. The message itself is
    /// never interpolated into a macro
    /// error or status — it can quote a
    /// recorded parameter whole, in part
    /// (a two-character bookmark name), or
    /// transformed (quoted, escaped,
    /// prefixed), and no substring
    /// redaction can promise to catch
    /// every form. A category and the
    /// command identity are what a failure
    /// reports instead.
    fn macro_error_category(error: &str) -> &'static str {
        if error.starts_with("bad parameters") {
            "bad parameters"
        } else if error.starts_with("not available") {
            "not available"
        } else if error.starts_with("unknown command") {
            "unknown command"
        } else if error.starts_with("the clipboard is empty") {
            "clipboard empty"
        } else {
            "command failed"
        }
    }

    /// The command identities a macro's
    /// steps carry, distinct, in step
    /// order (batch 43): what a run
    /// failure may name. The audit has
    /// already held every step to a
    /// command this version knows, so
    /// these are the registry's own ids —
    /// never a recorded parameter.
    fn macro_step_commands(steps: &[MacroStep]) -> String {
        let mut commands: Vec<&str> = Vec::new();
        for step in steps {
            if !commands.contains(&step.command.as_str()) {
                commands.push(step.command.as_str());
            }
        }
        if commands.is_empty() {
            "no steps".into()
        } else {
            commands.join(", ")
        }
    }

    /// A macro run failure as the panel
    /// reports it (batch 43, Dot PR #60
    /// P2): the safe category and the
    /// step commands, never the engine's
    /// message, which can quote a recorded
    /// parameter in a form no redaction
    /// catches. The engine runner does not
    /// say which step stopped, so none is
    /// claimed — the commands the macro
    /// carries are named, and the steps
    /// before the failure stand.
    fn macro_run_failure(row: &MacroRow, error: &str) -> String {
        format!(
            "macro {:?} stopped: a step failed (category: {}; step \
             commands: {}) — any steps before the failure stand, and \
             the edits they landed undo as the commands they were; \
             reload the panel",
            row.name,
            Self::macro_error_category(error),
            Self::macro_step_commands(&row.steps)
        )
    }

    /// The engine status a macro act
    /// leaves (batch 43, Dot PR #60 P2):
    /// always a safe summary written
    /// here, never the engine's own
    /// status, which a failing step sets
    /// to its message — recorded
    /// parameters quoted whole, in part,
    /// or transformed included. Every
    /// macro act starts from the session
    /// summary and overwrites it with its
    /// own outcome, so no refusal, failure,
    /// or success leaves an earlier
    /// command's quoting standing either.
    fn macro_leave_status(&mut self, status: String) {
        self.session.status = status;
    }

    /// Whether a command may never run from
    /// a macro the panel runs (batch 43):
    /// the macro and recording commands
    /// (the engine skips a nested
    /// `tools.macros` step itself, but a
    /// `tools.recordMacro` step would toggle
    /// recording mid-run), every other
    /// session tool, file commands, undo /
    /// redo / repeat, template defaults,
    /// and protection changes. The refusal
    /// is by command family, so a command
    /// added to one of those families later
    /// stands refused until it is judged.
    fn macro_step_dangerous(id: &str) -> bool {
        id.starts_with("tools.")
            || id.starts_with("file.")
            || id.starts_with("defaults.")
            || id.ends_with(".setDefault")
            || matches!(
                id,
                "edit.undo" | "edit.redo" | "edit.repeat" | "review.restrict"
            )
    }

    /// A macro name as the panel may store
    /// it (batch 43): trimmed, 1–255
    /// characters, no control characters —
    /// the building-block rule. The engine
    /// stores a name exactly as typed, an
    /// empty one included, so the check
    /// stands here before any command runs
    /// and the trimmed name is the name
    /// stored and reported. A macro already
    /// standing under an unusable name
    /// still lists, runs, and deletes by
    /// its whole row; only naming a new
    /// one is checked.
    fn checked_macro_name(name: &str) -> Result<&str, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 255 || name.chars().any(char::is_control) {
            return Err("a macro name has 1 to 255 characters and no control \
                 characters — nothing changed"
                .into());
        }
        Ok(name)
    }

    /// Parse a `tools.macros` answer
    /// strictly (batch 43): the whole map,
    /// name to steps, each step exactly a
    /// command and its parameters. The
    /// answer is checked after the act it
    /// reports, so a report that does not
    /// stand says the act may have landed
    /// and to reload — never "nothing
    /// changed" over a change that
    /// happened.
    fn parse_macros_answer(&self, value: &serde_json::Value) -> Result<Vec<MacroRow>, String> {
        let bad = |what: &str| {
            format!(
                "the engine's macros answer {what} — the act may have \
                 landed; reload the panel"
            )
        };
        let map = value
            .as_object()
            .ok_or_else(|| bad("was not the macro map"))?;
        let mut rows = Vec::new();
        for (name, steps) in map {
            let steps = steps
                .as_array()
                .ok_or_else(|| bad("named a macro with no step list"))?;
            let mut parsed = Vec::new();
            for step in steps {
                let step = step
                    .as_object()
                    .filter(|step| step.len() == 2)
                    .ok_or_else(|| bad("named a step that is not a command and its parameters"))?;
                let command = step
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| bad("named a step with no command"))?;
                let params = step
                    .get("params")
                    .ok_or_else(|| bad("named a step with no parameters"))?;
                parsed.push((command.to_string(), params.clone()));
            }
            rows.push(self.macro_row(name, &parsed));
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
    }

    /// Run one `tools.macros` act that
    /// changes the macro store — define or
    /// delete, exactly one intent per call,
    /// never combined (the engine would run
    /// a define, a delete, and a run from
    /// one call in that order) — and hold
    /// it to its answer and to the store as
    /// it then stands: both must describe
    /// exactly the expected state, recording
    /// included, or the act is reported as
    /// one that may have landed. The engine
    /// classifies the command pure: it
    /// edits no document, books no undo
    /// step or dirty flag, and a protected
    /// document is no bar — the macros are
    /// the session's, not the document's.
    fn run_macros_store(
        &mut self,
        params: serde_json::Value,
        expected: &MacrosState,
        what: &str,
    ) -> Result<(), String> {
        // The engine's message is never
        // interpolated: it can quote the
        // name or a step parameter the act
        // carried, whole, in part, or
        // transformed. The category and the
        // command identity report instead,
        // and the status left is the same
        // safe summary.
        let value = match self.run("tools.macros", params) {
            Ok(value) => value,
            Err(e) => {
                let failure = format!(
                    "tools.macros failed (category: {}) — the act may \
                     have landed; reload the panel",
                    Self::macro_error_category(&e)
                );
                self.macro_leave_status(failure.clone());
                return Err(failure);
            }
        };
        let answered = match self.parse_macros_answer(&value) {
            Ok(answered) => answered,
            Err(e) => {
                self.macro_leave_status(
                    "The macros answer did not stand — reload the panel".into(),
                );
                return Err(e);
            }
        };
        let after = match self.macros_state() {
            Ok(after) => after,
            Err(e) => {
                self.macro_leave_status(
                    "The macro list could not be re-read — reload the panel".into(),
                );
                return Err(format!("{e} — the act may have landed; reload the panel"));
            }
        };
        if answered != expected.macros || after != *expected {
            self.macro_leave_status(
                "The macros do not stand as the act left them — reload the panel".into(),
            );
            return Err(format!(
                "the engine {what} but the macros do not stand as the \
                 act left them — reload the panel"
            ));
        }
        self.macro_leave_status("Macros live in this session only".into());
        Ok(())
    }

    /// Define a macro from the preset
    /// palette (batch 43, engine
    /// `tools.macros` define): the trimmed
    /// name over the chosen preset steps in
    /// order, each with no parameters — no
    /// arbitrary command and no JSON stands
    /// behind this act. An unusable name,
    /// an empty palette, or a new name at
    /// the list limit refuses before any
    /// command runs; a name already
    /// standing is replaced and the report
    /// says so. While a recording stands
    /// under a name not yet saved, its slot
    /// is reserved: a define that would
    /// fill the list past it refuses, so
    /// stopping the recording can never
    /// overflow the list it saves into. No
    /// document edit, no undo step, the
    /// document not marked changed, a
    /// protected document no bar.
    pub fn define_macro(
        &mut self,
        name: &str,
        presets: &[MacroPreset],
    ) -> Result<MacroDefineReport, String> {
        self.macro_leave_status("Macros live in this session only".into());
        let name = Self::checked_macro_name(name)?;
        if presets.is_empty() {
            return Err("add at least one preset step first — a macro defined \
                 from the palette needs a step; nothing changed"
                .into());
        }
        if presets.len() > MAX_MACRO_STEPS {
            return Err(format!(
                "a macro defined from the palette carries at most {} \
                 steps — nothing changed",
                MAX_MACRO_STEPS
            ));
        }
        let before = self.macros_state()?;
        let replaced = before.macros.iter().any(|row| row.name == name);
        let reserved = before.recording.as_ref().is_some_and(|recording| {
            recording.name != name && !before.macros.iter().any(|row| row.name == recording.name)
        });
        if !replaced && before.macros.len() + usize::from(reserved) >= MAX_MACROS {
            return Err(format!(
                "this session already carries {} macros, the most the \
                 panel lists — delete one before defining a new name; \
                 nothing changed",
                MAX_MACROS
            ));
        }
        let steps: Vec<(String, serde_json::Value)> = presets
            .iter()
            .map(|preset| (preset.command().to_string(), serde_json::json!({})))
            .collect();
        let row = self.macro_row(name, &steps);
        let mut expected = before;
        expected.macros.retain(|standing| standing.name != name);
        expected.macros.push(row);
        expected.macros.sort_by(|a, b| a.name.cmp(&b.name));
        let params = serde_json::json!({
            "define": {
                "name": name,
                "steps": steps
                    .iter()
                    .map(|(command, params)| {
                        serde_json::json!({ "command": command, "params": params })
                    })
                    .collect::<Vec<_>>(),
            }
        });
        self.run_macros_store(params, &expected, "defined a macro")?;
        Ok(MacroDefineReport {
            name: name.to_string(),
            steps: presets.len(),
            replaced,
        })
    }

    /// Delete a macro (batch 43, engine
    /// `tools.macros` delete): the captured
    /// row — name and steps whole — must
    /// still stand exactly, or the delete
    /// refuses with nothing changed; the
    /// engine's delete of a name that
    /// stands nowhere is a silent success,
    /// so the refusal for a stale row
    /// stands here. A blocked macro deletes
    /// like any other. No document edit,
    /// no undo step, a protected document
    /// no bar.
    pub fn delete_macro(&mut self, row: &MacroRow) -> Result<(), String> {
        self.macro_leave_status("Macros live in this session only".into());
        let before = self.macros_state()?;
        if !before.macros.iter().any(|standing| standing == row) {
            return Err(format!(
                "macro {:?} no longer stands as shown — reload the \
                 panel; nothing deleted",
                row.name
            ));
        }
        let mut expected = before;
        expected.macros.retain(|standing| standing != row);
        self.run_macros_store(
            serde_json::json!({ "delete": row.name }),
            &expected,
            "deleted a macro",
        )
    }

    /// Run a macro (batch 43, engine
    /// `tools.macros` run): the captured
    /// row — name and steps whole — must
    /// still stand exactly, or nothing
    /// runs. The audit stands first: a
    /// blocked macro (unknown or dangerous
    /// step, password or path-backed
    /// parameter, past the caps) refuses
    /// before any step runs,
    /// and so does a macro with a mutating
    /// step on a protected document —
    /// the engine guard would refuse that
    /// step partway with the steps before
    /// it standing, so the refusal stands
    /// here whole instead; a macro of
    /// caret and selection steps alone
    /// still runs there. Running while
    /// recording refuses: the engine would
    /// capture the macro's own steps into
    /// the recording. The steps then run
    /// in order, each its own engine
    /// command: an edit a step lands
    /// undoes as that command normally
    /// undoes — a macro is not one undo
    /// step — and a navigation or no-op
    /// step books no undo entry at all, as
    /// it would run by hand; the status
    /// says so. A step that
    /// fails for a reason the audit cannot
    /// see (a table command with the caret
    /// outside a table, say) stops the
    /// macro there with the earlier steps
    /// standing; the error and the status
    /// left name the safe category and the
    /// step commands, never the engine's
    /// message, which can quote a recorded
    /// parameter whole, in part, or
    /// transformed. The
    /// engine classifies `tools.macros`
    /// pure, so the bridge books the
    /// mutation the steps actually made —
    /// layout, revision, dirty — from the
    /// undo mark they moved, exactly as
    /// the header/footer commands book
    /// theirs; a macro that changed
    /// nothing books nothing.
    pub fn run_macro(&mut self, row: &MacroRow) -> Result<MacroRunReport, String> {
        self.macro_leave_status("Macros live in this session only".into());
        let before = self.macros_state()?;
        if !before.macros.iter().any(|standing| standing == row) {
            return Err(format!(
                "macro {:?} no longer stands as shown — reload the \
                 panel; nothing ran",
                row.name
            ));
        }
        if let Some(recording) = &before.recording {
            return Err(format!(
                "macro {:?} is recording — stop the recording before \
                 running a macro, or its steps would be captured into \
                 the recording; nothing ran",
                recording.name
            ));
        }
        if let Some(blocked) = &row.blocked {
            return Err(format!(
                "macro {:?} will not run from the panel: {blocked} — \
                 nothing ran; delete it, or record it again without \
                 that step",
                row.name
            ));
        }
        if self.session.doc.settings.protection.is_some()
            && row.steps.iter().any(|step| {
                self.session
                    .registry
                    .get(&step.command)
                    .is_some_and(|spec| spec.mutates)
            })
        {
            return Err(format!(
                "this document is protected and macro {:?} carries a \
                 step that edits it — nothing ran",
                row.name
            ));
        }
        let undo_mark_before = self.session.undo_mark();
        let result = self.run("tools.macros", serde_json::json!({ "run": row.name }));
        if self.session.undo_mark() != undo_mark_before {
            // The pure outer command did not
            // clear the navigated-change target
            // the steps' edits invalidated, as
            // a mutating command's run would.
            self.change_target = None;
            self.finish_mutation();
        }
        // A step's own message can quote a
        // recorded parameter — whole, in
        // part, or transformed — and the
        // engine keeps it as its status, so
        // neither the error nor the status
        // left carries the engine's text:
        // the safe category and the step
        // commands report instead, landed or
        // failed.
        let value = match result {
            Ok(value) => value,
            Err(e) => {
                let failure = Self::macro_run_failure(row, &e);
                self.macro_leave_status(format!(
                    "Macro stopped: a step failed (category: {}; step \
                     commands: {})",
                    Self::macro_error_category(&e),
                    Self::macro_step_commands(&row.steps)
                ));
                return Err(failure);
            }
        };
        let answered = value.as_object().filter(|answer| answer.len() == 2);
        let ran = answered
            .and_then(|answer| answer.get("ran"))
            .and_then(|ran| ran.as_str());
        let steps = answered
            .and_then(|answer| answer.get("steps"))
            .and_then(|steps| steps.as_u64());
        if ran != Some(row.name.as_str()) || steps != Some(row.steps.len() as u64) {
            self.macro_leave_status(
                "The macros answer did not report the run — reload the panel".into(),
            );
            return Err(format!(
                "the engine's macros answer did not report macro {:?} \
                 running its {} steps — the run may have landed; reload \
                 the panel",
                row.name,
                row.steps.len()
            ));
        }
        let after = match self.macros_state() {
            Ok(after) => after,
            Err(e) => {
                self.macro_leave_status(
                    "The macro list could not be re-read — reload the panel".into(),
                );
                return Err(format!("{e} — the run may have landed; reload the panel"));
            }
        };
        if after != before {
            self.macro_leave_status(
                "The macro store changed while the macro ran — reload the panel".into(),
            );
            return Err("the macro store changed while the macro ran — reload \
                 the panel"
                .into());
        }
        self.macro_leave_status(format!(
            "Ran a macro in this session only — {} step{}",
            row.steps.len(),
            if row.steps.len() == 1 { "" } else { "s" }
        ));
        Ok(MacroRunReport {
            name: row.name.clone(),
            steps: row.steps.len(),
        })
    }

    /// Start recording a macro (batch 43,
    /// engine `tools.recordMacro`): the
    /// trimmed name, checked before any
    /// command runs, and a new name at the
    /// list limit refuses here so stopping
    /// can never overflow the list. The
    /// engine command is a toggle — called
    /// while a recording stands it would
    /// stop and save that one — so a start
    /// while recording refuses here and
    /// the standing recording is untouched.
    /// From here the engine captures the
    /// mutating, caret, and selection
    /// commands the person runs (never the
    /// macro commands, undo / redo /
    /// repeat, or template defaults, and
    /// never a password parameter) until
    /// [`Self::stop_recording_macro`]
    /// saves them under the name, replacing
    /// a macro standing there — the report
    /// says when one stands. No document
    /// edit, no undo step, a protected
    /// document no bar to starting.
    pub fn start_recording_macro(&mut self, name: &str) -> Result<MacroRecordReport, String> {
        self.macro_leave_status("Macros live in this session only".into());
        let name = Self::checked_macro_name(name)?;
        let before = self.macros_state()?;
        if let Some(recording) = &before.recording {
            return Err(format!(
                "macro {:?} is already recording — stop it before \
                 recording another; nothing changed",
                recording.name
            ));
        }
        let replaced = before.macros.iter().any(|row| row.name == name);
        if !replaced && before.macros.len() >= MAX_MACROS {
            return Err(format!(
                "this session already carries {} macros, the most the \
                 panel lists — delete one before recording a new name; \
                 nothing changed",
                MAX_MACROS
            ));
        }
        let value = match self.run("tools.recordMacro", serde_json::json!({ "name": name })) {
            Ok(value) => value,
            Err(e) => {
                let failure = format!(
                    "tools.recordMacro failed (category: {}) — recording \
                     may have started; reload the panel",
                    Self::macro_error_category(&e)
                );
                self.macro_leave_status(failure.clone());
                return Err(failure);
            }
        };
        let answered = value.as_object().filter(|answer| answer.len() == 2);
        let recording = answered
            .and_then(|answer| answer.get("recording"))
            .and_then(|recording| recording.as_bool());
        let answered_name = answered
            .and_then(|answer| answer.get("name"))
            .and_then(|answered| answered.as_str());
        if recording != Some(true) || answered_name != Some(name) {
            self.macro_leave_status(
                "The record answer did not report recording — reload the panel".into(),
            );
            return Err(format!(
                "the engine's record answer did not report recording \
                 {name:?} — recording may have started; reload the panel"
            ));
        }
        let after = match self.macros_state() {
            Ok(after) => after,
            Err(e) => {
                self.macro_leave_status(
                    "The macro list could not be re-read — reload the panel".into(),
                );
                return Err(format!(
                    "{e} — recording may have started; reload the panel"
                ));
            }
        };
        let mut expected = before;
        expected.recording = Some(MacroRecording {
            name: name.to_string(),
            steps: 0,
        });
        if after != expected {
            self.macro_leave_status(
                "The macros do not stand as starting the recording left \
                 them — reload the panel"
                    .into(),
            );
            return Err("the macros do not stand as starting the recording left \
                 them — reload the panel"
                .into());
        }
        self.macro_leave_status("Recording a macro in this session only".into());
        Ok(MacroRecordReport {
            name: name.to_string(),
            replaced,
        })
    }

    /// Stop recording and save the macro
    /// (batch 43, engine
    /// `tools.recordMacro`): the captured
    /// steps save under the recording's
    /// name, replacing a macro standing
    /// there, and the report counts them
    /// and names a run refusal the saved
    /// macro carries. With no recording
    /// standing this refuses — the engine
    /// toggle would start recording a
    /// default-named macro instead, which
    /// is never what a Stop click means.
    /// An empty recording saves an empty
    /// macro, as the engine keeps it;
    /// running it changes nothing. No
    /// document edit of its own, no undo
    /// step, a protected document no bar.
    pub fn stop_recording_macro(&mut self) -> Result<MacroStopReport, String> {
        self.macro_leave_status("Macros live in this session only".into());
        let before = self.macros_state()?;
        let Some((name, captured)) = self.session.recording.clone() else {
            return Err("no macro is recording — nothing changed".into());
        };
        let replaced = before.macros.iter().any(|row| row.name == name);
        let row = self.macro_row(&name, &captured);
        let blocked = row.blocked.clone();
        let steps = captured.len();
        let mut expected = before;
        expected.macros.retain(|standing| standing.name != name);
        expected.macros.push(row);
        expected.macros.sort_by(|a, b| a.name.cmp(&b.name));
        expected.recording = None;
        let value = match self.run("tools.recordMacro", serde_json::json!({})) {
            Ok(value) => value,
            Err(e) => {
                // The captured steps are the
                // recording's parameters: the
                // engine's message and the status
                // it left can quote them, so the
                // category and the command
                // identity report instead.
                let failure = format!(
                    "tools.recordMacro failed (category: {}) — the save \
                     may have landed; reload the panel",
                    Self::macro_error_category(&e)
                );
                self.macro_leave_status(failure.clone());
                return Err(failure);
            }
        };
        let answered = value.as_object().filter(|answer| answer.len() == 3);
        let recording = answered
            .and_then(|answer| answer.get("recording"))
            .and_then(|recording| recording.as_bool());
        let saved = answered
            .and_then(|answer| answer.get("saved"))
            .and_then(|saved| saved.as_str());
        let answered_steps = answered
            .and_then(|answer| answer.get("steps"))
            .and_then(|steps| steps.as_u64());
        if recording != Some(false)
            || saved != Some(name.as_str())
            || answered_steps != Some(steps as u64)
        {
            self.macro_leave_status(
                "The record answer did not report saving — reload the panel".into(),
            );
            return Err(format!(
                "the engine's record answer did not report saving \
                 {name:?} with {steps} steps — the save may have \
                 landed; reload the panel"
            ));
        }
        let after = match self.macros_state() {
            Ok(after) => after,
            Err(e) => {
                self.macro_leave_status(
                    "The macro list could not be re-read — reload the panel".into(),
                );
                return Err(format!("{e} — the save may have landed; reload the panel"));
            }
        };
        if after != expected {
            self.macro_leave_status(
                "The macros do not stand as stopping the recording left \
                 them — reload the panel"
                    .into(),
            );
            return Err("the macros do not stand as stopping the recording left \
                 them — reload the panel"
                .into());
        }
        self.macro_leave_status(format!(
            "Saved a macro in this session only — {steps} recorded step{}",
            if steps == 1 { "" } else { "s" }
        ));
        Ok(MacroStopReport {
            name,
            steps,
            replaced,
            blocked,
        })
    }

    fn checked_family(family: &str) -> Result<&str, String> {
        let family = family.trim();
        if family.is_empty() || family.len() > 128 {
            return Err("font family must be a non-empty name of at most 128 bytes".into());
        }
        Ok(family)
    }

    /// Set the Latin (and complex-script) font family
    /// (engine `format.font` `name`) on the selection; at a
    /// collapsed caret inside a word it formats that whole
    /// word, and only between words (or in an empty
    /// paragraph, whose mark also takes it) does it set
    /// the pending format typed text inherits. The East
    /// Asian slot is left as it was — except that picking
    /// an installed East Asian face as the Latin family
    /// also sets the East Asian slot to it, as Word does
    /// (engine rule). Undoable; a protected document
    /// refuses through the engine guard with no mutation.
    /// An empty/overlong name is refused here, before any
    /// command runs, so it cannot dirty or checkpoint.
    pub fn set_font_family(&mut self, family: &str) -> Result<(), String> {
        let family = Self::checked_family(family)?;
        self.run("format.font", serde_json::json!({ "name": family }))?;
        Ok(())
    }

    /// Set only the East Asian font family (engine
    /// `format.font` `eastAsia`, `w:rFonts/@w:eastAsia`):
    /// the Latin/complex-script family is untouched, so a
    /// mixed-script selection keeps each script's family.
    /// Targeting matches [`Self::set_font_family`]:
    /// selection, whole word at a caret inside one, or
    /// pending format between words / in an empty
    /// paragraph. Undoable, protected guard applies, and
    /// an empty/overlong name is refused before any
    /// command runs.
    pub fn set_east_asian_font_family(&mut self, family: &str) -> Result<(), String> {
        let family = Self::checked_family(family)?;
        self.run("format.font", serde_json::json!({ "eastAsia": family }))?;
        Ok(())
    }

    /// Set the font size in points (engine `format.size`,
    /// which rounds to half points) on the selection, the
    /// whole word at a caret inside one, or the pending
    /// format between words / in an empty paragraph.
    /// Undoable, protected guard applies. Non-finite or
    /// out-of-range sizes are refused before any command
    /// runs.
    pub fn set_font_size(&mut self, size: f32) -> Result<(), String> {
        if !size.is_finite() || !(1.0..=1638.0).contains(&size) {
            return Err("font size must be between 1 and 1638 points".into());
        }
        self.run("format.size", serde_json::json!({ "size": size }))?;
        Ok(())
    }

    /// Step the font size to the next value in
    /// [`FONT_SIZES`] (engine `format.growFont`): each run
    /// steps from its own size, so a mixed selection keeps
    /// its relative sizes instead of flattening to one.
    pub fn grow_font(&mut self) -> Result<(), String> {
        self.run("format.growFont", serde_json::json!({}))?;
        Ok(())
    }

    /// Step the font size down [`FONT_SIZES`] (engine
    /// `format.shrinkFont`), per run like [`Self::grow_font`].
    pub fn shrink_font(&mut self) -> Result<(), String> {
        self.run("format.shrinkFont", serde_json::json!({}))?;
        Ok(())
    }

    /// Set the font color (engine `format.color`): `Auto`
    /// restores the automatic color, `Rgb` is `0xRRGGBB`.
    /// Undoable, protected guard applies. A value wider
    /// than 24 bits is refused before any command runs.
    pub fn set_font_color(&mut self, color: FontColor) -> Result<(), String> {
        let value = match color {
            FontColor::Auto => "auto".to_string(),
            FontColor::Rgb(rgb) if rgb <= 0xFF_FFFF => format!("{rgb:06X}"),
            FontColor::Rgb(_) => {
                return Err("font color must be a 0xRRGGBB value".into());
            }
        };
        self.run("format.color", serde_json::json!({ "color": value }))?;
        Ok(())
    }

    /// Families for the font dropdowns: the document's own
    /// first, per slot (style-resolved, so a heading's
    /// family counts even with no direct run formatting;
    /// the East Asian list is the named/theme-resolved
    /// `w:eastAsia` face, never the Latin family standing
    /// in for an unset slot), then every available family
    /// the engine lists, deduped per menu against that
    /// menu's document list only (see [`FontFamilies`]).
    /// Read-only: no mutation, dirty
    /// flag, undo step, or revision bump — `font.list` is
    /// a pure engine command and the document scan only
    /// reads.
    pub fn font_families(&mut self) -> FontFamilies {
        let mut document: Vec<String> = Vec::new();
        let mut document_east_asian: Vec<String> = Vec::new();
        let push = |family: &str, list: &mut Vec<String>| {
            let family = family.trim();
            if !family.is_empty() && !list.iter().any(|f| f.eq_ignore_ascii_case(family)) {
                list.push(family.to_string());
            }
        };
        for story in self.session.doc.shown_stories() {
            for path in self.session.doc.para_paths(story) {
                let Some(para) = self.session.doc.para(story, &path) else {
                    continue;
                };
                let style = para.props.style.as_deref();
                // The paragraph mark too: an empty paragraph's
                // families are what its caret shows.
                let mark = self.session.doc.styles.resolve_char(style, &para.mark);
                let runs = para
                    .run_ranges()
                    .map(|(_, props)| self.session.doc.styles.resolve_char(style, props));
                for resolved in std::iter::once(mark).chain(runs) {
                    push(&resolved.font, &mut document);
                    if let Some(east_asian) = wordcraft_engine::layout::para::east_asian_font(
                        &self.session.doc,
                        &resolved,
                    ) {
                        push(east_asian, &mut document_east_asian);
                    }
                }
            }
        }
        let listed = self
            .run("font.list", serde_json::json!({ "all": true }))
            .unwrap_or_default();
        // Dedupe per menu, separately: each available list
        // drops only its own slot's document families. A
        // shared list deduped against both slots would make
        // an installed family used in one slot unselectable
        // in the other slot's menu.
        let mut available: Vec<String> = Vec::new();
        let mut available_east_asian: Vec<String> = Vec::new();
        if let Some(families) = listed.get("families").and_then(|x| x.as_array()) {
            for family in families.iter().filter_map(|x| x.as_str()) {
                let family = family.trim();
                if !document.iter().any(|f| f.eq_ignore_ascii_case(family)) {
                    push(family, &mut available);
                }
                if !document_east_asian
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(family))
                {
                    push(family, &mut available_east_asian);
                }
            }
        }
        FontFamilies {
            document,
            document_east_asian,
            available,
            available_east_asian,
        }
    }

    /// Style-resolved paragraph formatting of the caret
    /// paragraph (toolbar active states). A selection ending
    /// exactly at the next paragraph's start reports the last
    /// paragraph it covers, matching the engine's
    /// paragraph-formatting state.
    fn caret_resolved_para(&self) -> wordcraft_engine::doc::resolve::ResolvedPara {
        let (a, b) = self.session.sel.ordered();
        let mut at = self.session.sel.focus.clone();
        if let Some(last) = self.session.doc.para_paths_in(&a, &b).pop()
            && last != at.path
            && at == b
        {
            at = Pos {
                path: last,
                off: 0,
                ..at
            };
        }
        let props = self
            .session
            .doc
            .para_at(&at)
            .map(|p| p.props.clone())
            .unwrap_or_default();
        self.session.doc.styles.resolve_para(&props)
    }

    /// Alignment of the caret paragraph as seen on the page.
    pub fn alignment(&self) -> Alignment {
        let resolved = self.caret_resolved_para();
        match resolved.align.visual(resolved.bidi) {
            EngineAlign::Left => Alignment::Left,
            EngineAlign::Center => Alignment::Center,
            EngineAlign::Right => Alignment::Right,
            EngineAlign::Justify | EngineAlign::Distribute => Alignment::Justify,
        }
    }

    /// Set alignment on every paragraph the selection touches
    /// (engine `para.align`, explicit value: re-applying the
    /// active alignment keeps it, unlike the toggling
    /// `para.alignCenter` button commands). Undoable.
    pub fn set_alignment(&mut self, align: Alignment) -> Result<(), String> {
        self.run("para.align", serde_json::json!({ "value": align.value() }))?;
        Ok(())
    }

    /// Paragraph style of the caret paragraph (toolbar active
    /// state), style-resolved: an unstyled paragraph is
    /// `Normal`, a list item is `Other` (List Paragraph), and
    /// headings report their level.
    pub fn para_style(&self) -> ParaStyle {
        match self.caret_resolved_para().style.as_str() {
            "Normal" => ParaStyle::Normal,
            "Heading1" => ParaStyle::Heading1,
            "Heading2" => ParaStyle::Heading2,
            "Heading3" => ParaStyle::Heading3,
            _ => ParaStyle::Other,
        }
    }

    /// Apply Normal / Heading 1–3 to every paragraph the
    /// selection touches (engine `para.normal` /
    /// `para.headingN`). Explicit set, not a toggle:
    /// re-applying the active style keeps it. Applying a
    /// heading or Normal also clears direct list numbering
    /// (engine behavior, as in Word). `Other` is report-only
    /// and is refused without mutating anything. Undoable.
    pub fn set_para_style(&mut self, style: ParaStyle) -> Result<(), String> {
        let Some(command) = style.command() else {
            return Err("no toolbar style to apply".into());
        };
        self.run(command, serde_json::json!({}))?;
        Ok(())
    }

    /// List kind of the caret paragraph (toolbar active
    /// state), from its style-resolved numbering: `None`
    /// outside a list (or when the numbering names no defined
    /// level, so no marker shows), else by the marker format
    /// of the paragraph's own list level.
    pub fn list_kind(&self) -> Option<ListKind> {
        let numbering = self.caret_resolved_para().numbering?;
        let level = self
            .session
            .doc
            .numbering
            .level(numbering.num, numbering.level)?;
        match level.format {
            wordcraft_engine::doc::section::NumFormat::Bullet => Some(ListKind::Bullet),
            wordcraft_engine::doc::section::NumFormat::None => None,
            _ => Some(ListKind::Numbered),
        }
    }

    /// List level (0–8) of the caret paragraph, or `None`
    /// outside a list. Follows the same resolved numbering as
    /// `list_kind`, so the two never disagree about being in
    /// a list.
    pub fn list_level(&self) -> Option<u8> {
        self.list_kind()?;
        self.caret_resolved_para().numbering.map(|n| n.level)
    }

    /// Toggle a bullet/numbered list on every paragraph the
    /// selection touches (engine `para.bullets` /
    /// `para.numbering`): applying the kind the selection
    /// already has removes the list, applying the other kind
    /// converts it in place at the same level. Undoable.
    pub fn toggle_list(&mut self, kind: ListKind) -> Result<(), String> {
        let label = match kind {
            ListKind::Bullet => "Bullets",
            ListKind::Numbered => "Numbering",
        };
        self.run_list_command(kind.command(), label, None)
    }

    /// Increase indent (engine `para.indent`): in a list this
    /// demotes the item one level, capped at the last level
    /// the list actually defines with a visible marker (a
    /// list defining only level 0 stays there rather than
    /// climbing into an undefined level and losing its
    /// marker); outside a list it moves the paragraph indent
    /// one tab stop. Undoable.
    pub fn indent(&mut self) -> Result<(), String> {
        self.run_list_command("para.indent", "Increase Indent", Some(1))
    }

    /// Decrease indent (engine `para.outdent`): in a list this
    /// promotes the item one level (floored at 0, staying in
    /// the list, and never into a marker-less level);
    /// outside a list it moves the paragraph indent back one
    /// tab stop. Undoable.
    pub fn outdent(&mut self) -> Result<(), String> {
        self.run_list_command("para.outdent", "Decrease Indent", Some(-1))
    }

    /// Run a list command (`para.bullets` / `para.numbering` /
    /// `para.indent` / `para.outdent`) so it acts on the list
    /// the toolbar and Tab key identify: the style-resolved
    /// numbering. The engine commands edit only a paragraph's
    /// *direct* numbering, so a style-only list item (a Word
    /// "List Number 2" paragraph, whose `w:numPr` lives on the
    /// style) was indented as a plain paragraph and converted
    /// at level 0 instead of its nested level (Dot PR #27 P2).
    ///
    /// Normalization is part of the same guarded transaction
    /// as the engine command, never a write before it (Dot
    /// PR #27 round 2 P1): the engine's protected-edit check
    /// compares against the document as the command starts,
    /// so writing direct numbering first moved that baseline
    /// and let a mixed selection retain normalization on a
    /// protected paragraph outside the editable exceptions
    /// (the capped item the engine itself left unchanged).
    /// Here the guard is evaluated on the pre-command
    /// document before any write — normalization may only
    /// touch a paragraph whose mark is inside an editable
    /// exception, and formatting-restricted documents refuse
    /// outright, mirroring the engine — then the engine
    /// command runs under its own guard for everything else,
    /// joining the normalization's undo checkpoint: one undo
    /// step restores the exact pre-command document,
    /// style-only numbering included. A refused command
    /// restores the pre-command snapshot, so neither
    /// normalization nor a cleared redo stack leaks out of a
    /// failed edit.
    ///
    /// `shift` is the indent/outdent level step (`None` for a
    /// list toggle). A list item may only move to a level its
    /// list defines with a visible marker: the engine alone
    /// increments toward 8 whether or not the level exists,
    /// so a single-level list lost its marker on the first
    /// Tab (Dot PR #27 round 2 P2). An item at its
    /// defined visible boundary — cap, floor, undefined or
    /// marker-less adjacent level — is blocked: it keeps its
    /// numbering and indents exactly, while movable
    /// paragraphs in a mixed selection still move. A
    /// paragraph whose direct numbering shows no marker is
    /// likewise blocked rather than level-shifted behind the
    /// toolbar's back. When nothing selected can move, the
    /// command is a total no-op: no normalization residue,
    /// no dirty flag, no undo step for a dead Tab. Blocked
    /// items are restored before the first layout of the
    /// edited document, so paint and hit-testing only ever
    /// see the final marker geometry (round 3 P2).
    fn run_list_command(
        &mut self,
        command: &str,
        label: &str,
        shift: Option<i8>,
    ) -> Result<(), String> {
        use wordcraft_engine::doc::Path;
        use wordcraft_engine::doc::props::NumRef;
        use wordcraft_engine::doc::section::NumFormat;

        // The paragraphs the engine command will touch,
        // mirroring its `selected_paths` (column selections
        // included).
        let (a, b) = self.session.sel.ordered();
        let story = a.story;
        let paths: Vec<Path> = if self.session.cell_range().is_some()
            && let Some(segs) = self.session.column_segments()
        {
            segs.iter().map(|(a, _)| a.path.clone()).collect()
        } else {
            self.session.doc.para_paths_in(&a, &b)
        };

        // A level the list defines with a marker — exactly
        // what `list_kind` reports, so the mutation can never
        // disagree with the toolbar about being in a list.
        let visible_level = |num: u32, level: u8| {
            self.session
                .doc
                .numbering
                .level(num, level)
                .is_some_and(|l| l.format != NumFormat::None)
        };

        struct Plan {
            path: Path,
            /// Style-resolved visible numbering, if any.
            effective: Option<NumRef>,
            /// Direct numbering as the engine command sees it.
            direct: Option<NumRef>,
            /// Direct indents, restored on a blocked item (the
            /// engine drops them when it shifts a level).
            indents: [Option<f32>; 4],
            blocked: bool,
            movable: bool,
        }
        let plans: Vec<Plan> = paths
            .iter()
            .map(|path| {
                let para = self.session.doc.para(story, path);
                let direct = para.and_then(|p| p.props.numbering);
                let effective = para.and_then(|p| {
                    let numbering = self.session.doc.styles.resolve_para(&p.props).numbering?;
                    visible_level(numbering.num, numbering.level).then_some(numbering)
                });
                let indents = para.map_or([None; 4], |p| {
                    [
                        p.props.indent_left,
                        p.props.indent_first,
                        p.props.indent_left_chars,
                        p.props.indent_first_chars,
                    ]
                });
                let (blocked, movable) = match (shift, effective) {
                    (None, _) => (false, true),
                    (Some(step), Some(n)) => {
                        let target = (i16::from(n.level) + i16::from(step)).clamp(0, 8) as u8;
                        let blocked =
                            n.level > 8 || target == n.level || !visible_level(n.num, target);
                        (blocked, !blocked)
                    }
                    // No visible marker, but direct numbering
                    // the engine would level-shift: block it,
                    // so Indent cannot mutate a paragraph the
                    // toolbar reports as plain.
                    (Some(_), None) if direct.is_some_and(|n| n.num != 0) => (true, false),
                    (Some(_), None) => (false, true),
                };
                Plan {
                    path: path.clone(),
                    effective,
                    direct,
                    indents,
                    blocked,
                    movable,
                }
            })
            .collect();

        if shift.is_some() && !plans.is_empty() && plans.iter().all(|p| !p.movable) {
            return Ok(());
        }

        // Style-only items get their effective numbering
        // written as direct numbering — the same list at the
        // same level, so nothing on the page changes — or the
        // engine would paragraph-indent them. Blocked items
        // are normalized too, then restored below after the
        // engine shifts them past their defined boundary.
        let normalize: Vec<(Path, NumRef)> = plans
            .iter()
            .filter_map(|p| {
                let numbering = p.effective?;
                (p.direct != Some(numbering)).then(|| (p.path.clone(), numbering))
            })
            .collect();
        let blocked: Vec<(Path, Option<NumRef>, [Option<f32>; 4])> = plans
            .iter()
            .filter(|p| p.blocked)
            .map(|p| (p.path.clone(), p.direct, p.indents))
            .collect();
        if normalize.is_empty() && blocked.is_empty() {
            self.run(command, serde_json::json!({}))?;
            return Ok(());
        }

        // The guard runs on the pre-command document, before
        // the first normalization write: a refusal here has
        // mutated nothing, undo/redo included.
        self.check_normalization_allowed(command, story, &normalize)?;

        let snapshot = self.session.edit_snapshot();
        self.session.checkpoint(label);
        for (path, numbering) in &normalize {
            if let Ok(para) = self.session.doc.para_mut(story, path) {
                para.props.numbering = Some(*numbering);
                para.touch();
            }
        }
        self.session.dirty = true;
        // The engine command merges into the checkpoint above
        // instead of taking its own: normalization + edit are
        // a single undo step.
        self.session.join_next_undo();
        // Run the engine command directly, not through
        // `run`: `run` lays out and bumps the scene revision
        // immediately, while blocked items are still in
        // their temporarily shifted state. The engine layout
        // cache is keyed by session revision, so that layout
        // was cached under the revision the restored
        // document inherits — paint and hit-testing served
        // the shifted (marker-less) geometry until the next
        // edit (Dot PR #27 round 3 P2). The final state is
        // reached first; only then does `finish_mutation`
        // lay out and bump the revision, once.
        match self
            .session
            .run(command, &serde_json::json!({}))
            .map_err(|e| e.to_string())
        {
            Ok(_) => {
                // Put blocked items back exactly as they were:
                // the engine shifted them toward 8 (or below
                // a marker-less level) and dropped their
                // direct indents; neither may survive. This
                // is inside the same undo step, so redo
                // reapplies the corrected document.
                if !blocked.is_empty() {
                    for (path, numbering, indents) in &blocked {
                        if let Ok(para) = self.session.doc.para_mut(story, path) {
                            para.props.numbering = *numbering;
                            para.props.indent_left = indents[0];
                            para.props.indent_first = indents[1];
                            para.props.indent_left_chars = indents[2];
                            para.props.indent_first_chars = indents[3];
                            para.touch();
                        }
                    }
                    // The restore wrote outside an engine
                    // command, so invalidate the engine's
                    // revision-keyed layout cache explicitly:
                    // anything the command itself laid out
                    // describes the shifted document.
                    self.session.touch();
                }
                self.finish_mutation();
                Ok(())
            }
            Err(e) => {
                // Refused (protected document, …): the
                // normalization must not survive the failure.
                self.session.restore(snapshot);
                Err(e)
            }
        }
    }

    /// May normalization write direct numbering to these
    /// paragraphs? Mirrors the engine's protected-edit guard
    /// for the one write that happens outside its command:
    /// formatting-restricted documents refuse direct
    /// formatting outright, and in a read-only / comments /
    /// forms document a paragraph's formatting may only
    /// change when its mark is inside an editable exception
    /// (the engine's outside-unchanged walk treats the mark
    /// as protected unless an editable range is still open
    /// at the end of the paragraph, or the innermost open
    /// content control is fillable). Everything else the
    /// command changes stays under the engine's own guard,
    /// whose baseline then differs from the pre-command
    /// document only inside those exceptions.
    fn check_normalization_allowed(
        &self,
        command: &str,
        story: StoryRef,
        normalize: &[(
            wordcraft_engine::doc::Path,
            wordcraft_engine::doc::props::NumRef,
        )],
    ) -> Result<(), String> {
        use wordcraft_engine::doc::InlineObject;

        let settings = &self.session.doc.settings;
        if settings.protect_formatting {
            return Err(format!(
                "{command}: formatting is limited to the document's styles"
            ));
        }
        let mode = settings.protection.as_deref();
        if !matches!(mode, Some("readOnly" | "comments" | "forms")) {
            return Ok(());
        }
        let targets: HashSet<&wordcraft_engine::doc::Path> =
            normalize.iter().map(|(path, _)| path).collect();
        // Editable exception ids, as the engine computes
        // them: for everyone, or for this author by name.
        let editable: HashSet<u32> = self
            .session
            .doc
            .perm_ranges()
            .iter()
            .filter(|r| {
                r.everyone()
                    || (!r.editor.is_empty()
                        && r.editor.eq_ignore_ascii_case(self.session.author.trim()))
            })
            .map(|r| r.id)
            .collect();
        // Paired content-control markers (orphans open no
        // hole), for forms mode.
        let paired: HashSet<(wordcraft_engine::doc::Path, usize)> = if mode == Some("forms") {
            self.session
                .doc
                .control_ranges(story)
                .into_iter()
                .flat_map(|r| [(r.start.path, r.start.off), (r.end.path, r.end.off)])
                .collect()
        } else {
            HashSet::new()
        };

        let mut open: Vec<u32> = Vec::new();
        let mut fillable: Vec<bool> = Vec::new();
        let mut allowed: HashSet<&wordcraft_engine::doc::Path> = HashSet::new();
        for path in self.session.doc.para_paths(story) {
            let Some(para) = self.session.doc.para(story, &path) else {
                continue;
            };
            for (off, object) in para.objects_with_offsets() {
                match object {
                    InlineObject::PermStart { id, .. } if editable.contains(id) => {
                        open.push(*id);
                    }
                    InlineObject::PermEnd { id } if editable.contains(id) => {
                        if let Some(j) = open.iter().rposition(|x| x == id) {
                            open.remove(j);
                        }
                    }
                    InlineObject::ControlStart { control }
                        if paired.contains(&(path.clone(), off)) =>
                    {
                        fillable.push(control.lock.can_edit());
                    }
                    InlineObject::ControlEnd if paired.contains(&(path.clone(), off)) => {
                        fillable.pop();
                    }
                    _ => {}
                }
            }
            if let Some(target) = targets.get(&path) {
                let mark_editable = if mode == Some("forms") {
                    fillable.last() == Some(&true)
                } else {
                    !open.is_empty()
                };
                if mark_editable {
                    allowed.insert(*target);
                }
                if allowed.len() == targets.len() {
                    break;
                }
            }
        }
        if allowed.len() == targets.len() {
            Ok(())
        } else {
            Err(format!(
                "{command}: only the editable regions of this protected document can change"
            ))
        }
    }
    // --- Find & replace (batch 11): engine commands only.
    // Search is `edit.advancedFind` (populates every body
    // match without moving the selection, so typing in the
    // find bar never jumps the caret per keystroke),
    // next/previous are `edit.findNext`/`edit.findPrevious`
    // (they re-search and select, wrapping), replace is
    // `edit.replace` / `edit.replaceAll` (one undo step for
    // Replace All; the engine's protected-document guard
    // refuses or limits them — nothing is faked here).
    // Scope honesty (Dot PR #28 P2): highlights/navigation
    // cover the body, but `edit.replaceAll` covers every
    // shown story, so every status also carries the exact
    // all-story `total` counted before the click.
    // Queries and replacements are literal text
    // (`special: false`): `^p` typed in the bar is two
    // characters, not a paragraph mark.

    fn find_params(&self) -> serde_json::Value {
        serde_json::json!({
            "text": self.find_query,
            "matchCase": self.find_match_case,
            "wholeWord": false,
            "regex": false,
            "wildcards": false,
            "special": false,
        })
    }

    /// Re-run the body search without moving the selection
    /// and adopt the engine's match list at this revision.
    /// Also count every match in every other shown story —
    /// exactly the stories engine `edit.replaceAll` covers
    /// (`doc.shown_stories()`: headers, footers, footnotes,
    /// endnotes, text boxes) — so the shell can state the
    /// Replace All total before the click instead of letting
    /// it silently edit outside the highlighted body scope
    /// (Dot PR #28 P2). Per-story counting uses the engine's
    /// own pure `edit.find`, which searches the caret's
    /// story: park a caret at each story's start, count,
    /// then restore the selection exactly and re-run the
    /// body search last so the engine's find state is the
    /// body list the bar highlights. No mutation, no dirty
    /// flag, no undo step, no revision bump.
    fn find_refresh_matches(&mut self) -> Result<(), String> {
        if self.find_query.is_empty() {
            self.find_matches.clear();
            self.find_total = 0;
            self.find_content_revision = self.content_revision;
            return Ok(());
        }
        let saved_sel = self.session.sel.clone();
        let mut outside_body = 0usize;
        let mut count_result: Result<(), String> = Ok(());
        for story in self.session.doc.shown_stories() {
            if story == StoryRef::Body {
                continue;
            }
            let Some(path) = self.session.doc.para_paths(story).into_iter().next() else {
                continue;
            };
            self.session.sel = Selection::caret(Pos {
                story,
                path,
                off: 0,
            });
            match self.run("edit.find", self.find_params()) {
                Ok(_) => outside_body += self.session.find.results.len(),
                Err(e) => {
                    count_result = Err(e);
                    break;
                }
            }
        }
        self.session.sel = saved_sel;
        count_result?;
        let mut params = self.find_params();
        params["in"] = serde_json::json!("main");
        self.run("edit.advancedFind", params)?;
        self.find_matches = self.session.find.results.clone();
        self.find_total = self.find_matches.len() + outside_body;
        self.find_content_revision = self.content_revision;
        Ok(())
    }

    /// Status from the adopted matches: `current` is the
    /// match the selection exactly covers, if any — clicking
    /// away from a match honestly drops the "n of m" anchor.
    pub fn find_status(&self) -> FindStatus {
        if self.find_content_revision != self.content_revision {
            return FindStatus::default();
        }
        let ordered = self.session.sel.ordered();
        FindStatus {
            count: self.find_matches.len(),
            current: self
                .find_matches
                .iter()
                .position(|(a, b)| *a == ordered.0 && *b == ordered.1),
            total: self.find_total,
        }
    }

    /// Whether the adopted matches predate the latest edit
    /// (typing/undo/replace while the bar is open). The shell
    /// refreshes before painting; stale ranges never paint.
    pub fn find_stale(&self) -> bool {
        !self.find_query.is_empty() && self.find_content_revision != self.content_revision
    }

    /// Refresh stale matches after an edit made outside the
    /// find bar, without moving the selection.
    pub fn find_refresh(&mut self) -> Result<FindStatus, String> {
        self.find_refresh_matches()?;
        Ok(self.find_status())
    }

    /// Set the query (typing in the find bar, or toggling
    /// Match Case): highlight every match and select the
    /// first match at or after the current selection start,
    /// wrapping to the first. An empty query clears the
    /// highlights and leaves the selection alone. No match
    /// leaves the selection alone too — the bar reports 0.
    pub fn find(&mut self, query: &str, match_case: bool) -> Result<FindStatus, String> {
        self.find_query = query.to_string();
        self.find_match_case = match_case;
        self.find_refresh_matches()?;
        if !self.find_matches.is_empty() {
            let from = self.session.sel.ordered().0;
            let idx = self
                .find_matches
                .iter()
                .position(|(a, _)| *a >= from)
                .unwrap_or(0);
            let (a, b) = self.find_matches[idx].clone();
            let before = self.session.sel.clone();
            self.session.sel = Selection {
                anchor: a.clone(),
                focus: b,
            };
            if self.session.sel != before {
                self.change_target = None;
            }
            self.session.page_hint = self
                .layout
                .caret_on(&a, self.session.page_hint)
                .map(|c| c.page)
                .unwrap_or(self.session.page_hint);
            self.drag = None;
        }
        Ok(self.find_status())
    }

    /// Next/previous match (Enter / Shift+Enter, buttons):
    /// the engine re-searches from the selection and wraps.
    /// No matches is a status (0), not an error.
    fn find_step(&mut self, next: bool) -> Result<FindStatus, String> {
        if self.find_query.is_empty() {
            return Ok(FindStatus::default());
        }
        // Stepping after an edit outside the bar must recount
        // first, or the all-story total would describe the
        // pre-edit document.
        if self.find_stale() {
            self.find_refresh_matches()?;
        }
        let id = if next {
            "edit.findNext"
        } else {
            "edit.findPrevious"
        };
        match self.run(id, self.find_params()) {
            Ok(_) => {
                self.find_matches = self.session.find.results.clone();
                self.find_content_revision = self.content_revision;
                self.drag = None;
                if let Some((page, _)) = self.caret_rect() {
                    self.session.page_hint = page;
                }
                Ok(self.find_status())
            }
            Err(e) if e.contains("no matches") => {
                // No body match to step to; matches outside
                // the body may still exist and Replace All
                // would change them, so the total must stand
                // (never report a plain 0 here).
                self.find_matches.clear();
                self.find_content_revision = self.content_revision;
                Ok(FindStatus {
                    count: 0,
                    current: None,
                    total: self.find_total,
                })
            }
            Err(e) => Err(e),
        }
    }

    pub fn find_next(&mut self) -> Result<FindStatus, String> {
        self.find_step(true)
    }

    pub fn find_previous(&mut self) -> Result<FindStatus, String> {
        self.find_step(false)
    }

    /// Clear highlights (find bar closed). The query text is
    /// the shell's to keep for the next open.
    pub fn find_clear(&mut self) {
        self.find_matches.clear();
        self.find_total = 0;
        self.find_query.clear();
        self.find_content_revision = self.content_revision;
    }

    /// Highlight rects for every match (page, rect, is the
    /// selected/current match). Empty when stale — the shell
    /// refreshes first. The current match also carries the
    /// ordinary selection overlay; the shell paints it in a
    /// stronger color so it stands out from the rest.
    pub fn find_match_rects(&self) -> Vec<(usize, Rect, bool)> {
        if self.find_content_revision != self.content_revision {
            return Vec::new();
        }
        let ordered = self.session.sel.ordered();
        let mut out = Vec::new();
        for (a, b) in &self.find_matches {
            let current = *a == ordered.0 && *b == ordered.1;
            for (page, r) in
                self.layout
                    .selection_rects(&self.session.doc, a, b, self.session.page_hint)
            {
                out.push((
                    page,
                    Rect {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    },
                    current,
                ));
            }
        }
        out
    }

    /// Replace the selected match and select the next one
    /// (engine `edit.replace`). When the selection is not a
    /// match, nothing is replaced and the next match is
    /// selected instead (`replaced: 0`, Word behavior). A
    /// protected document refuses through the engine guard
    /// and the document is left exactly as it was.
    pub fn replace_one(&mut self, with: &str) -> Result<ReplaceStatus, String> {
        if self.find_query.is_empty() {
            return Err("enter text to find first".into());
        }
        // Selection is not a match: advance only, through the
        // pure find-next, so the click records no edit, no
        // dirty flag, and no undo step. (The engine's
        // `edit.replace` would do the same advance but book
        // it as a mutating command.)
        self.find_refresh_matches()?;
        if self.find_status().current.is_none() {
            let st = self.find_next()?;
            return Ok(ReplaceStatus {
                replaced: 0,
                remaining: st.count,
                current: st.current,
            });
        }
        let mut params = self.find_params();
        params["with"] = serde_json::json!(with);
        // Direct session run: a `replaced: 0` click changed
        // only the selection, so it must not count as an edit
        // (revision/autosave) the way `run` would book it.
        let out = self
            .session
            .run("edit.replace", &params)
            .map_err(|e| e.to_string())?;
        let replaced = out.get("replaced").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let remaining = out.get("remaining").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        if replaced > 0 {
            self.finish_mutation();
        } else {
            self.drag = None;
        }
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        self.find_refresh_matches()?;
        Ok(ReplaceStatus {
            replaced,
            remaining,
            current: self.find_status().current,
        })
    }

    /// Replace every match (engine `edit.replaceAll`): one
    /// undo step for the whole batch, across every shown
    /// story — the `total` the status reported beforehand.
    /// In a protected document only editable regions change;
    /// the returned count is what actually changed, so the
    /// shell can say so when it is fewer than that total.
    pub fn replace_all(&mut self, with: &str) -> Result<usize, String> {
        if self.find_query.is_empty() {
            return Err("enter text to find first".into());
        }
        let mut params = self.find_params();
        params["with"] = serde_json::json!(with);
        let out = self
            .session
            .run("edit.replaceAll", &params)
            .map_err(|e| e.to_string())?;
        let replaced = out.get("replaced").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        if replaced > 0 {
            self.finish_mutation();
            // Replace All leaves the old selection positions
            // pointing into changed text; collapse to a valid
            // caret at the selection start, clamped to its
            // paragraph, instead of painting a stale range.
            let (a, _) = self.session.sel.ordered();
            let len = self.session.doc.para_at(&a).map(|p| p.len()).unwrap_or(0);
            let caret = Pos {
                off: a.off.min(len),
                ..a
            };
            self.session.sel = Selection::caret(caret);
        }
        self.find_refresh_matches()?;
        Ok(replaced)
    }

    /// Snapshot the selection before the find bar moves it.
    pub fn save_selection(&self) -> SavedSelection {
        SavedSelection {
            selection: self.session.sel.clone(),
            content_revision: self.content_revision,
        }
    }

    /// Restore a snapshot (Esc closes the bar). Only at the
    /// same content revision: after a replace the saved
    /// positions describe text that no longer exists, so the
    /// current selection stands. A paint-only spellcheck
    /// toggle in between does not block the restore.
    /// Returns whether it restored.
    pub fn restore_selection(&mut self, saved: &SavedSelection) -> bool {
        if saved.content_revision != self.content_revision {
            return false;
        }
        if self.session.sel != saved.selection {
            self.change_target = None;
        }
        self.session.sel = saved.selection.clone();
        self.drag = None;
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        true
    }

    /// Note the preview record standing at the
    /// current undo-history position (batch 29, Dot
    /// PR #46; see [`MergePreviewAt`]). Called before
    /// and after commands and at every finished
    /// mutation, so each position the history can
    /// land on names the record its document shows,
    /// and a branched history overwrites revisited
    /// positions before redo can reach a stale one.
    /// Positions the engine has evicted past its
    /// undo limit are pruned once the mirror grows
    /// past twice that limit; redo positions ahead
    /// of the current mark are kept.
    fn note_merge_preview_history(&mut self) {
        let mark = self.session.undo_mark();
        self.merge_preview_history.insert(
            mark,
            MergePreviewAt {
                preview: self.session.merge.preview,
                record: self.session.merge.record,
                recipients_generation: self.merge_recipients_generation,
            },
        );
        if self.merge_preview_history.len() > 1024 {
            let evicted = mark.saturating_sub(self.session.undo_depth() as u64);
            self.merge_preview_history
                .retain(|position, _| *position >= evicted);
        }
    }

    /// Restore the preview record noted at the
    /// history position undo/redo just landed on
    /// (batch 29, Dot PR #46), clamped to the list
    /// that stands. When the recipient list was
    /// reloaded since that position was noted, the
    /// restored document's shown results came from
    /// the old list, so they are re-shown from the
    /// standing one at the restored record — the
    /// body never resurrects a replaced list's
    /// values under the new list's heading. A
    /// position with no note (a step taken outside
    /// the bridge's command routes) keeps the
    /// standing record and re-shows the body from
    /// it, so body, heading, and current-record
    /// Finish still name one recipient.
    fn restore_merge_preview_history(&mut self) {
        let mark = self.session.undo_mark();
        match self.merge_preview_history.get(&mark).copied() {
            Some(at) => {
                self.session.merge.preview = at.preview;
                let rows = self.session.merge.rows.len();
                self.session.merge.record = if rows == 0 {
                    0
                } else {
                    at.record.min(rows - 1)
                };
                if at.recipients_generation != self.merge_recipients_generation {
                    self.reshow_merge_fields();
                }
            }
            None => self.reshow_merge_fields(),
        }
    }

    /// Re-show the merge fields from the standing
    /// preview record and recipient list, through
    /// the engine's own refresh — the same rewrite
    /// Preview Results performs, without a history
    /// step of its own, so the redo stack the
    /// undo just made survives it. A protected
    /// document's shown results stay as the engine
    /// leaves them there, as with a recipients load;
    /// a document with no merge fields has nothing
    /// to re-show. Refresh that changes nothing
    /// leaves the dirty flag as undo/redo left it.
    fn reshow_merge_fields(&mut self) {
        if self.session.doc.settings.protection.is_some()
            || !self.mail_merge_state().has_merge_fields
        {
            return;
        }
        let dirty_before = self.session.dirty;
        let doc_before = self.session.doc.clone();
        wordcraft_engine::cmd::mailings::refresh(&mut self.session);
        if self.session.doc.same_content(&doc_before) {
            self.session.dirty = dirty_before;
        }
    }

    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }
    pub fn undo(&mut self) -> Result<(), String> {
        // Disabled undo is a total no-op: running the command would
        // bump the scene revision and invalidate cached scenes for
        // a click that cannot change anything (Dot PR #20 P2).
        if !self.can_undo() {
            return Ok(());
        }
        // `run` restores the preview record standing
        // at the position landed on (batch 29, Dot
        // PR #46), so the heading and a
        // current-record Finish name the recipient
        // the restored body shows.
        self.run("edit.undo", serde_json::json!({}))?;
        // The engine marks undo/redo `.pure()` (no new undo
        // step), but they swap the whole document: without
        // this, layout, scene cache, and caret geometry stay
        // at the pre-undo state (Dot PR #27 P3 geometry).
        self.finish_mutation();
        Ok(())
    }
    pub fn redo(&mut self) -> Result<(), String> {
        if !self.can_redo() {
            return Ok(());
        }
        self.run("edit.redo", serde_json::json!({}))?;
        self.finish_mutation();
        Ok(())
    }

    pub fn selected_text(&self) -> String {
        self.session.selected_text()
    }

    // --- Input model: ranges are UTF-16 offsets into the caret
    // paragraph's plain text. IME composition is deferred (#11)
    // and disabled at the shell input boundary; these accessors
    // serve ordinary typing, selection, and clipboard.

    pub fn paragraph_text(&self) -> String {
        self.session
            .doc
            .para_at(&self.session.sel.focus)
            .map(|p| p.plain_text())
            .unwrap_or_default()
    }

    /// (anchor, focus) byte offsets in the caret paragraph; anchor
    /// collapses to focus when the selection spans paragraphs.
    pub fn paragraph_selection_bytes(&self) -> (usize, usize) {
        let sel = &self.session.sel;
        if sel.anchor.path == sel.focus.path && sel.anchor.story == sel.focus.story {
            (sel.anchor.off, sel.focus.off)
        } else {
            (sel.focus.off, sel.focus.off)
        }
    }

    pub fn set_paragraph_selection_bytes(&mut self, start: usize, end: usize) {
        // Direct selection replacement ends any drag gesture
        // armed against the previous selection.
        self.drag = None;
        let mut anchor = self.session.sel.focus.clone();
        anchor.off = start;
        let mut focus = self.session.sel.focus.clone();
        focus.off = end;
        let selection = Selection { anchor, focus };
        if self.session.sel != selection {
            self.change_target = None;
        }
        self.session.sel = selection;
    }

    /// Accurate page rect for a byte range in the caret paragraph
    /// (engine selection rects; caret rect for an empty range).
    pub fn paragraph_range_rect(&self, start: usize, end: usize) -> Option<(usize, Rect)> {
        if start == end {
            // Geometry at the requested offset, not the live caret.
            let mut pos = self.session.sel.focus.clone();
            pos.off = start;
            let c = self.layout.caret_on(&pos, self.session.page_hint)?;
            return Some((
                c.page,
                Rect {
                    x: c.x,
                    y: c.top,
                    w: c.width,
                    h: c.height,
                },
            ));
        }
        let mut a = self.session.sel.focus.clone();
        a.off = start.min(end);
        let mut b = self.session.sel.focus.clone();
        b.off = start.max(end);
        self.layout
            .selection_rects(&self.session.doc, &a, &b, self.session.page_hint)
            .into_iter()
            .next()
            .map(|(page, r)| {
                (
                    page,
                    Rect {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    },
                )
            })
    }

    /// Keyboard navigation via engine `caret.*` commands.
    pub fn nav(&mut self, id: &str, extend: bool) -> Result<(), String> {
        self.run(id, serde_json::json!({ "extend": extend }))?;
        if let Some((page, _)) = self.caret_rect() {
            self.session.page_hint = page;
        }
        Ok(())
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    pub fn edits_since_save(&self) -> u64 {
        self.edits_since_save
    }
    pub fn edits_since_autosave(&self) -> u64 {
        self.edits_since_autosave
    }
    /// Content revision the last autosave recovery copy
    /// holds, if any. Paint-only changes do not move it, so
    /// a spellcheck toggle never triggers a redundant
    /// recovery rewrite (Dot PR #34 P3).
    pub fn last_autosaved_content_revision(&self) -> Option<u64> {
        self.last_autosaved_content_revision
    }

    /// Working format of the document's current path, if it
    /// has one. `None` for the sample / untitled document,
    /// whose Save As defaults to `.docx` (the primary).
    pub fn format(&self) -> Option<DocFormat> {
        self.path.as_deref().and_then(DocFormat::from_path)
    }

    /// Atomic save (#14): export bytes, validate the format's
    /// magic, write tmp in the same directory, fsync,
    /// first-save `.bak` copy of the previous file, rename
    /// over target, fsync directory. A crash leaves either
    /// the old file or the new file, never a torn one.
    /// `.docx` is the lossless primary; Markdown (batch 14)
    /// also becomes the working format — the path switches
    /// and dirty clears — but the shell must have shown the
    /// lossy warning first. PDF never saves through here:
    /// it is an export ([`Self::export_pdf`]), so choosing
    /// a `.pdf` name in Save As cannot silently turn the
    /// document into a file that cannot be reopened.
    pub fn save_to(&mut self, target: &Path) -> Result<(), String> {
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or("save target has no file name")?;
        let format = match DocFormat::from_name(&name) {
            Some(f @ (DocFormat::Docx | DocFormat::Markdown)) => f,
            Some(DocFormat::Pdf) => {
                return Err(
                    "PDF is export-only — use Export PDF; the document stays .docx/.md".into(),
                );
            }
            None => {
                return Err("save supports .docx (primary) or .md only".into());
            }
        };
        // Dot PR #21 round 2 P1: a recovery copy is never a
        // save target. Saving A.docx onto A.wc-recovery.docx
        // used to succeed, then cleanup deleted the just-saved
        // file while reporting clean. Reject before any write:
        // this document's recovery path, any protected (offered,
        // undecided) copy, and any recovery-named file.
        let previous_recovery = self.recovery_path();
        if target == previous_recovery
            || self.protected_recovery.iter().any(|p| p == target)
            || is_recovery_file_name(&name)
        {
            return Err("cannot save onto a recovery copy — choose another name".into());
        }
        let bytes = io::save_bytes(&name, &self.session.doc)?;
        let overwriting = target.exists();
        atomic_write_format(target, &bytes, format, !self.backed_up.contains(target))?;
        if overwriting {
            // Only an actual overwrite consumes the one backup;
            // creating a new file leaves the first overwrite
            // still to be backed up.
            self.backed_up.insert(target.to_path_buf());
        }
        self.path = Some(target.to_path_buf());
        self.name = name;
        self.session.dirty = false;
        self.edits_since_save = 0;
        self.edits_since_autosave = 0;
        // Explicit save supersedes only recovery copies this
        // session itself wrote — never a protected offered copy
        // (round 2 P1) and never a pre-existing recovery copy
        // belonging to the Save As target (round 3 P1: A -> B
        // deleted B's undecided crash recovery; B.docx.bak only
        // held the last saved B, not the crashed edits).
        self.clear_recovery();
        Ok(())
    }

    pub fn save(&mut self) -> Result<PathBuf, String> {
        let target = self.path.clone().ok_or("no file yet — use Save As")?;
        self.save_to(&target)?;
        Ok(target)
    }

    /// Export a PDF copy (batch 14) through the engine's
    /// PDF writer. Export is not a save: the document's
    /// path, name, dirty flag, edit counters, and recovery
    /// copies are all untouched, so a dirty `.docx` stays
    /// dirty after exporting and Ctrl+S still writes the
    /// primary format. Same atomic write and first-overwrite
    /// `.bak` as a save; a recovery copy is never a valid
    /// export target either. A protected document exports
    /// fine — protection guards editing, not reading — and
    /// the PDF carries no editable protection back.
    pub fn export_pdf(&mut self, target: &Path) -> Result<(), String> {
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or("export target has no file name")?;
        if DocFormat::from_name(&name) != Some(DocFormat::Pdf) {
            return Err("PDF export target must end in .pdf".into());
        }
        if self.protected_recovery.iter().any(|p| p == target) || is_recovery_file_name(&name) {
            return Err("cannot export onto a recovery copy — choose another name".into());
        }
        let bytes = io::save_bytes(&name, &self.session.doc)?;
        let overwriting = target.exists();
        atomic_write_format(
            target,
            &bytes,
            DocFormat::Pdf,
            !self.backed_up.contains(target),
        )?;
        if overwriting {
            self.backed_up.insert(target.to_path_buf());
        }
        Ok(())
    }

    /// The session's Print Markup preference: the
    /// choice a print panel opens with, and later PDF
    /// exports and print jobs start from. Reading
    /// mutates nothing.
    pub fn print_markup_pref(&self) -> bool {
        self.session.prefs.print_markup
    }

    /// Print panel state (batch 30, see [`PrintState`])
    /// for a job carrying `markup` as its Print Markup
    /// choice: page count, caret page, and selection
    /// span read in that job's print layout
    /// (`Session::print_layout`, the layout
    /// `print_to_pdf` draws), never the screen layout
    /// (Dot PR #62 P2) — hidden text the screen shows
    /// under its mark shifts every later screen page,
    /// while the PDF, Current, Selection, and custom
    /// range validation all stand on print pages.
    /// Read-only: the session, selection, and screen
    /// layout stand exactly as they were.
    pub fn print_state(&self, markup: bool) -> PrintState {
        let layout = self.session.print_layout(markup);
        let pages = layout.pages.len();
        // `current_pages` is the ordered selection span
        // (first, last) — the selection's pages, not the
        // caret's. The caret page is the focus end's,
        // which a forward selection puts on `last` and
        // a reverse one on `first`; only a caret the
        // layout cannot place (a story with no page of
        // its own) falls back to the span's first page,
        // as the engine's own `current` would.
        let (first, last) = self.session.current_pages(&layout);
        let caret = layout
            .caret_on(&self.session.sel.focus, self.session.page_hint)
            .map_or(first, |c| c.page);
        let page = |index: usize| {
            if pages == 0 {
                0
            } else {
                index.min(pages - 1) + 1
            }
        };
        PrintState {
            pages,
            caret_page: page(caret),
            selection_first_page: page(first),
            selection_last_page: page(last),
            has_selection: self.has_selection(),
            // The choice these counts were read under,
            // so the heading can never name one Markup
            // choice over another choice's pagination.
            print_markup: markup,
            dirty: self.dirty(),
        }
    }

    /// Set the session's Print Markup preference
    /// (batch 30) through the engine's
    /// `file.printMarkup`: comments and tracked
    /// changes print (balloons beside each page).
    /// A print setting, not part of the document —
    /// no undo step, no dirty, no content revision —
    /// and it is the default later PDF exports and
    /// print jobs start from, as in Word. Returns
    /// the preference as it now stands, read back
    /// from the session.
    pub fn set_print_markup(&mut self, value: bool) -> Result<bool, String> {
        self.run("file.printMarkup", serde_json::json!({ "value": value }))?;
        Ok(self.session.prefs.print_markup)
    }

    /// Print to a PDF file (batch 30): the engine's
    /// print plan (`Session::print_pdf`, the bytes
    /// behind `file.printPdf`) shapes the job —
    /// range, parity, copies, collation, imposition,
    /// paper scaling, Print Markup — and this bridge
    /// writes it with the same atomic write and
    /// first-overwrite `.bak` as [`Self::export_pdf`],
    /// which the engine command's own file write
    /// does not do. Like an export, printing is not
    /// a save: path, name, dirty flag, edit counters,
    /// and recovery copies stand, a protected
    /// document prints (protection guards editing,
    /// not reading), and the document's own file and
    /// recovery copies are refused as targets.
    /// Settings the panel could mistype refuse here
    /// before the engine runs — copies outside
    /// 1–999 (the engine would clamp silently), a
    /// custom range that is empty, over 500
    /// characters, or carries control characters,
    /// and a paper outside [`PRINT_PAPERS`] — so a
    /// refusal writes nothing and the status names
    /// the setting, never a clamped job dressed as
    /// the one asked for. The engine still parses
    /// the range and refuses a page that does not
    /// exist, a parity that leaves no page, and a
    /// job over its 5000-page cap, writing nothing.
    /// One range the bridge resolves itself:
    /// [`PrintRange::Current`] is the caret (focus)
    /// page, but the engine's `current` is the
    /// ordered selection span's first page, so a
    /// forward cross-page selection would export
    /// its anchor page while the panel names the
    /// caret's. The bridge therefore reads the caret
    /// page in the job's own print layout
    /// (`Session::print_layout`, markup as chosen —
    /// the layout `print_pdf` draws, so markup
    /// repagination cannot move the page's identity)
    /// and sends that one page explicitly; parity,
    /// copies, collation, imposition, and paper
    /// still shape the job in the engine, and the
    /// selection itself never moves. The other ranges
    /// need no bridge resolution (audited, Dot PR #62
    /// P2): the engine plans Selection from
    /// `current_pages` of the same print layout and
    /// validates a custom range against its page
    /// count, so every range stands on print pages —
    /// the panel indication now reads there too
    /// ([`Self::print_state`]).
    pub fn print_to_pdf(
        &mut self,
        settings: &PrintSettings,
        target: &Path,
    ) -> Result<PrintOutcome, String> {
        if !(1..=999).contains(&settings.copies) {
            return Err(format!(
                "copies must be between 1 and 999, not {}",
                settings.copies
            ));
        }
        if settings.range == PrintRange::Custom {
            let pages = settings.pages.trim();
            if pages.is_empty() {
                return Err("type the pages to print, like 1-3, 5".into());
            }
            if settings.pages.chars().count() > 500 {
                return Err("the page range is too long".into());
            }
            if settings.pages.chars().any(|c| c.is_control()) {
                return Err("the page range holds control characters".into());
            }
        }
        if let Some(paper) = &settings.paper
            && !PRINT_PAPERS.contains(&paper.as_str())
        {
            return Err(format!("unknown paper `{paper}`"));
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or("print target has no file name")?;
        if DocFormat::from_name(&name) != Some(DocFormat::Pdf) {
            return Err("print-to-PDF target must end in .pdf".into());
        }
        if self.path.as_deref() == Some(target) {
            return Err("cannot print onto the document's own file — choose another name".into());
        }
        if self.protected_recovery.iter().any(|p| p == target) || is_recovery_file_name(&name) {
            return Err("cannot print onto a recovery copy — choose another name".into());
        }
        let mut params = serde_json::json!({
            "range": settings.range.value(),
            "parity": settings.parity.value(),
            "copies": settings.copies,
            "collate": settings.collate,
            "pagesPerSheet": settings.pages_per_sheet.value(),
            "markup": settings.markup,
        });
        if settings.range == PrintRange::Custom {
            params["pages"] = serde_json::json!(settings.pages.trim());
        }
        if settings.range == PrintRange::Current {
            // The caret page, resolved in the job's print
            // layout (see above): the engine's `current`
            // would take the selection span's first page
            // instead. A caret the layout cannot place
            // falls back to that first page, clamped as
            // the engine clamps its own `current`.
            let lay = self.session.print_layout(settings.markup);
            let (first, _) = self.session.current_pages(&lay);
            let caret = lay
                .caret_on(&self.session.sel.focus, self.session.page_hint)
                .map_or(first, |c| c.page);
            let page = caret.min(lay.pages.len().saturating_sub(1)) + 1;
            params["range"] = serde_json::json!("custom");
            params["pages"] = serde_json::json!(page.to_string());
        }
        if let Some(paper) = &settings.paper {
            params["paper"] = serde_json::json!(paper);
        }
        let (bytes, plan) = self.session.print_pdf(&params).map_err(|e| e.to_string())?;
        let overwriting = target.exists();
        atomic_write_format(
            target,
            &bytes,
            DocFormat::Pdf,
            !self.backed_up.contains(target),
        )?;
        if overwriting {
            self.backed_up.insert(target.to_path_buf());
        }
        Ok(PrintOutcome {
            chosen: plan.chosen,
            copies: plan.copies,
            plan_pages: plan.pages.len(),
            bytes: bytes.len(),
        })
    }

    // --- Fields (batch 31): the engine's `insert.field`,
    // `fields.selected` / `next` / `previous` /
    // `toggleCode` / `setCode` / `lock` / `unlock` /
    // `unlink`, and `view.fieldCodes`. Field results,
    // update semantics, the selection rule, range
    // fields, and the protected guard are the engine's;
    // this bridge validates the typed code, refuses the
    // generated lists their own panels own, and keeps
    // the paint-only code view honest.

    /// Fields panel state (batch 31, see
    /// [`FieldsState`]). Read-only: the body count is
    /// read from the document and the selected list
    /// from the engine's pure `fields.selected`, so
    /// the session, selection, dirty flag, and
    /// revisions stand exactly as they were.
    pub fn fields_state(&mut self) -> FieldsState {
        use wordcraft_engine::doc::InlineObject;
        let mut body_fields = 0usize;
        let mut body_locked = 0usize;
        for path in self.session.doc.para_paths(StoryRef::Body) {
            let Some(para) = self.session.doc.para(StoryRef::Body, &path) else {
                continue;
            };
            for object in &para.objects {
                let locked = match object {
                    InlineObject::Field { locked, .. } => Some(*locked),
                    InlineObject::FieldStart { locked, .. } => Some(*locked),
                    _ => None,
                };
                if let Some(locked) = locked {
                    body_fields += 1;
                    body_locked += usize::from(locked);
                }
            }
        }
        let selected = self
            .run("fields.selected", serde_json::json!({}))
            .ok()
            .and_then(|out| out.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .map(|field| SelectedField {
                instr: field
                    .get("instr")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                locked: field
                    .get("locked")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                range: field
                    .get("range")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                code: field
                    .get("code")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
            })
            .collect();
        FieldsState {
            body_fields,
            body_locked,
            selected,
            field_codes: self.session.view.field_codes,
        }
    }

    /// Whether `instr` is a generated list's field —
    /// the table of contents, or one of the batch-25/26/27
    /// lists — whose insert, update, and removal their
    /// own panels own, with the preflight a bare field
    /// edit would skip. The fields panel refuses to
    /// create, re-code, or unlink one rather than
    /// dressing that up as an ordinary field edit;
    /// locking, unlocking, code view, and walking to
    /// one stay available, as in Word.
    fn is_list_instr(instr: &str) -> bool {
        Self::is_generated_instr(instr)
            || wordcraft_engine::cmd::references::FieldCode::parse(instr).name == "TOC"
    }

    /// The body spans a generated list's entries own,
    /// for the field-edit location guard below: the
    /// batch-25/26/27 regions (see
    /// [`DocumentView::generated_regions`]), an
    /// imported TOC range field's result, and the
    /// engine TOC's entry run — the `TOC`-styled
    /// paragraphs after its inline field, which its
    /// update rebuilds whole. A field standing in one
    /// of these spans is part of the list, whatever
    /// its own instruction says: an entry's page
    /// number is an ordinary `PAGEREF` by instruction
    /// and the list's by location (Dot PR #48).
    /// Read-only.
    fn list_entry_regions(
        &self,
    ) -> Vec<(
        wordcraft_engine::doc::Path,
        usize,
        wordcraft_engine::doc::Path,
        usize,
    )> {
        use wordcraft_engine::doc::InlineObject;
        let doc = &self.session.doc;
        let mut regions = self.generated_regions();
        for range in doc.field_ranges(StoryRef::Body) {
            if Self::is_toc_instr(&range.instr) {
                regions.push((
                    range.start.path,
                    range.start.off,
                    range.end.path,
                    range.end.off,
                ));
            }
        }
        for (block, para) in doc
            .body
            .iter()
            .enumerate()
            .filter_map(|(block, b)| b.as_para().map(|para| (block, para)))
        {
            if !para.objects.iter().any(|object| {
                matches!(object, InlineObject::Field { instr, .. }
                    if Self::is_toc_instr(instr))
            }) {
                continue;
            }
            let mut run_end = block;
            while doc
                .body
                .get(run_end + 1)
                .and_then(|b| b.as_para())
                .is_some_and(|para| {
                    para.props
                        .style
                        .as_deref()
                        .is_some_and(|style| style.starts_with("TOC") && style != "TOCHeading")
                })
            {
                run_end += 1;
            }
            if run_end > block {
                regions.push((
                    wordcraft_engine::doc::Path::top(block + 1),
                    0,
                    wordcraft_engine::doc::Path::top(run_end),
                    doc.body[run_end].as_para().map_or(0, |para| para.len()),
                ));
            }
        }
        regions
    }

    /// Whether `field` — one of the engine's selected
    /// fields, by its own selection rule — stands
    /// inside a generated list's entries (see
    /// [`DocumentView::list_entry_regions`]): its start
    /// marker there, or a range field's end marker
    /// there, so a field crossing into the entries
    /// refuses too. The list's own field stands on a
    /// region boundary and counts, though its
    /// instruction already refuses it; a field wholly
    /// before or after the entries, or a range field
    /// containing them with both markers outside,
    /// passes — re-coding or unlinking it touches no
    /// entry. Read-only.
    fn field_in_list_entries(
        regions: &[(
            wordcraft_engine::doc::Path,
            usize,
            wordcraft_engine::doc::Path,
            usize,
        )],
        field: &wordcraft_engine::cmd::fields::FieldAt,
    ) -> bool {
        let inside = |pos: &Pos| {
            pos.story == StoryRef::Body
                && regions
                    .iter()
                    .any(|(start_path, start_off, end_path, end_off)| {
                        (pos.path.0.as_slice(), pos.off) >= (start_path.0.as_slice(), *start_off)
                            && (pos.path.0.as_slice(), pos.off) <= (end_path.0.as_slice(), *end_off)
                    })
        };
        inside(&field.at) || field.end.as_ref().is_some_and(inside)
    }

    /// A typed field code, validated before any command
    /// runs: trimmed, non-empty, at most 4096 bytes (the
    /// engine's own cap), no control characters and no
    /// object markers, and not a generated list's code.
    /// A refusal changes nothing.
    fn field_code(code: &str) -> Result<String, String> {
        let code = code.trim();
        if code.is_empty() {
            return Err("type a field code first — for example PAGE".into());
        }
        if code.len() > 4096 {
            return Err("a field code here is at most 4096 bytes".into());
        }
        if code.chars().any(|c| c.is_control() || c == '\u{fffc}') {
            return Err("the field code holds control characters".into());
        }
        if Self::is_list_instr(code) {
            return Err(
                "that code makes a generated list — use its own panel (TOC, Figures, \
                 Index, Sources, or Authorities) so its entries stay honest"
                    .into(),
            );
        }
        Ok(code.to_string())
    }

    /// Insert a field at the caret (batch 31, engine
    /// `insert.field`), replacing the selection as Word
    /// does, and return the instruction inserted. The
    /// engine updates the caret story's fields as it
    /// inserts, so the result stands computed, not as a
    /// placeholder. Inside a generated list's entries,
    /// or a selection crossing one, refuses — the next
    /// rebuild would delete the field with the old
    /// entries. Undoable; a protected document refuses
    /// through the engine guard.
    pub fn insert_field(&mut self, kind: FieldKind) -> Result<String, String> {
        self.insert_field_code(kind.instr())
    }

    /// Insert a typed field code (batch 31): the custom
    /// half of [`Self::insert_field`], validated by
    /// [`Self::field_code`] before anything runs.
    pub fn insert_field_code(&mut self, code: &str) -> Result<String, String> {
        let code = Self::field_code(code)?;
        if let Some(blocker) = self.generated_span_blocker("insert a field") {
            return Err(blocker);
        }
        if let Some(blocker) = self.generated_replace_blocker("insert a field") {
            return Err(blocker);
        }
        self.run("insert.field", serde_json::json!({ "instr": code }))?;
        Ok(code)
    }

    /// Re-code the first field the selection holds
    /// (batch 31, engine `fields.setCode`): the engine
    /// edits that one field and updates the story, so
    /// its result follows the new code. A generated
    /// list's field refuses — its panel owns it — as
    /// does a code that would make one, and so does a
    /// field standing inside a generated list's
    /// entries (an entry's `PAGEREF` page number, by
    /// location not instruction — see
    /// [`DocumentView::field_in_list_entries`]): the
    /// list's next update owns that field, and
    /// re-coding it here would corrupt the entry
    /// behind a success claim. The refusal is checked
    /// against the engine's own selected field before
    /// anything runs, so it changes nothing. No field
    /// in the selection refuses with the engine's
    /// reason. Undoable; protected guard applies.
    pub fn set_field_code(&mut self, code: &str) -> Result<String, String> {
        let code = Self::field_code(code)?;
        if let Some(field) = wordcraft_engine::cmd::fields::selected(&self.session).first() {
            if Self::is_list_instr(&field.instr) {
                return Err(
                    "that field is a generated list — change it from its own panel, \
                     not by re-coding it here"
                        .into(),
                );
            }
            if Self::field_in_list_entries(&self.list_entry_regions(), field) {
                return Err(
                    "that field stands inside a generated list's entries — update \
                     the list from its own panel, not by re-coding its entry here; \
                     nothing was changed"
                        .into(),
                );
            }
        }
        self.run("fields.setCode", serde_json::json!({ "code": code }))?;
        Ok(code)
    }

    /// Show the selected simple fields' codes instead of
    /// their results, or back (batch 31, engine
    /// `fields.toggleCode`, Word's Shift+F9). Range
    /// fields keep showing their content, as the engine
    /// has it; a selection holding only range fields
    /// refuses instead of claiming a flip that cannot
    /// show. The code flag is a view state the file
    /// never carries, but the engine records the flip
    /// as an undo step, and so does this bridge — undo
    /// brings the result view back. Returns how many
    /// fields flipped.
    pub fn toggle_selected_field_code(&mut self) -> Result<usize, String> {
        let out = self.run("fields.toggleCode", serde_json::json!({}))?;
        Ok(out
            .get("fields")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize)
    }

    /// Lock or unlock the fields the selection holds
    /// (batch 31, engine `fields.lock` / `unlock`): a
    /// locked field keeps its result when fields
    /// update. Returns how many fields the engine
    /// acted on. Undoable; protected guard applies.
    pub fn set_selected_fields_locked(&mut self, locked: bool) -> Result<usize, String> {
        let id = if locked {
            "fields.lock"
        } else {
            "fields.unlock"
        };
        let out = self.run(id, serde_json::json!({}))?;
        Ok(out
            .get("fields")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize)
    }

    /// Unlink the fields the selection holds (batch 31,
    /// engine `fields.unlink`, Word's Ctrl+Shift+F9): a
    /// simple field becomes the text it shows, a range
    /// field loses its markers and keeps its content.
    /// A generated list among them refuses whole —
    /// unlinking it here would bypass its panel's
    /// removal preflight — and so does any field
    /// standing inside a generated list's entries (an
    /// entry's `PAGEREF`, by location — see
    /// [`DocumentView::field_in_list_entries`]), even
    /// beside ordinary fields the selection also
    /// holds: every selected field is checked before
    /// the engine runs, so the refusal is atomic and
    /// nothing changes. Returns how many fields
    /// unlinked. Undoable; protected guard applies.
    pub fn unlink_selected_fields(&mut self) -> Result<usize, String> {
        let selected = wordcraft_engine::cmd::fields::selected(&self.session);
        if selected
            .iter()
            .any(|field| Self::is_list_instr(&field.instr))
        {
            return Err(
                "a generated list is in the selection — remove it from its own \
                 panel, not by unlinking it here; nothing was unlinked"
                    .into(),
            );
        }
        let regions = self.list_entry_regions();
        if selected
            .iter()
            .any(|field| Self::field_in_list_entries(&regions, field))
        {
            return Err(
                "a field inside a generated list's entries is in the selection — \
                 update the list from its own panel, not by unlinking its entry \
                 here; nothing was unlinked"
                    .into(),
            );
        }
        let out = self.run("fields.unlink", serde_json::json!({}))?;
        Ok(out
            .get("fields")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize)
    }

    /// Select the next or previous field in the caret
    /// story, wrapping around (batch 31, engine
    /// `fields.next` / `previous`, Word's Alt+F1 /
    /// Alt+Shift+F1), and return it as the selection
    /// now holds it. Pure navigation: no dirty flag,
    /// no content revision, no undo step. A story with
    /// no fields refuses with the engine's reason and
    /// the selection stands.
    pub fn go_to_field(&mut self, forward: bool) -> Result<SelectedField, String> {
        let id = if forward {
            "fields.next"
        } else {
            "fields.previous"
        };
        self.run(id, serde_json::json!({}))?;
        self.fields_state()
            .selected
            .into_iter()
            .next()
            .ok_or_else(|| "the document has no fields".to_string())
    }

    /// Show every simple field's code instead of its
    /// result, or back (batch 31, engine
    /// `view.fieldCodes`, Word's Alt+F9). A view
    /// preference, not a document edit — no undo step,
    /// no dirty flag, no content revision — but the
    /// scenes change, so the layout refreshes and the
    /// paint generation bumps, like the spellcheck
    /// toggle; setting the value it already has is a
    /// no-op. Returns the state as it now stands.
    pub fn set_field_codes(&mut self, value: bool) -> Result<bool, String> {
        if self.session.view.field_codes == value {
            return Ok(value);
        }
        let out = self.run("view.fieldCodes", serde_json::json!({ "value": value }))?;
        let value = out
            .get("value")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.session.view.field_codes);
        self.layout = self.session.layout();
        self.paint_generation += 1;
        Ok(value)
    }

    // --- Forms (batch 32): the engine's `developer.*`
    // content controls — insert each kind, properties,
    // the control at the caret, tick a check box,
    // choose a list entry, set a date, remove, Design
    // Mode. Placeholder, lock, typing, and protected
    // rules are the engine's; this bridge validates
    // what the engine would silently trim, strip, or
    // drop, and acts only on the control at the caret
    // (a tag can name several controls, and the
    // engine's by-tag rule picks the first — the panel
    // must never edit a control it is not showing).

    /// Forms panel state (batch 32, see
    /// [`FormsState`]). Read-only: the body count is
    /// read from the document and the at-caret control
    /// from the engine's pure `developer.control`, so
    /// the session, selection, dirty flag, and
    /// revisions stand exactly as they were. A control
    /// kind this bridge does not know reports as none
    /// at the caret rather than under a wrong name;
    /// its body count still stands.
    pub fn forms_state(&mut self) -> FormsState {
        let body_controls = self.session.doc.control_ranges(StoryRef::Body).len();
        let at_caret = self
            .run("developer.control", serde_json::json!({}))
            .ok()
            .and_then(|out| Self::form_control(&out));
        FormsState {
            body_controls,
            at_caret,
            design_mode: self.session.view.design_mode,
        }
    }

    /// One `developer.control` / `developer.properties`
    /// answer as a [`FormControl`]; `None` when the
    /// kind is not one this bridge names.
    fn form_control(out: &serde_json::Value) -> Option<FormControl> {
        let kind = FormControlKind::from_name(out.get("type")?.as_str()?)?;
        let text = |key: &str| {
            out.get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let flag = |key: &str| {
            out.get(key)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        };
        Some(FormControl {
            kind,
            title: text("title"),
            tag: text("tag"),
            lock_delete: flag("lockDelete"),
            lock_edit: flag("lockEdit"),
            temporary: flag("temporary"),
            block: flag("block"),
            showing_placeholder: flag("showingPlaceholder"),
            placeholder: text("placeholder"),
            text: text("text"),
            multi_line: out.get("multiLine").and_then(serde_json::Value::as_bool),
            checked: out.get("checked").and_then(serde_json::Value::as_bool),
            items: out
                .get("items")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| FormItem {
                            display: item
                                .get("display")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            value: item
                                .get("value")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            value: text("value"),
            date: text("date"),
            format: text("format"),
        })
    }

    /// A title / tag / placeholder / format / list
    /// entry, validated before any command runs: at
    /// most 1024 characters (the engine's own cap),
    /// no control characters and no object markers —
    /// the engine would silently truncate and strip
    /// them, and the panel must not claim it stored
    /// what was typed when it stored less. A refusal
    /// changes nothing.
    fn form_text(what: &str, text: &str) -> Result<(), String> {
        if text.chars().count() > 1024 {
            return Err(format!("a {what} here is at most 1024 characters"));
        }
        if text.chars().any(|c| c.is_control() || c == '\u{fffc}') {
            return Err(format!("the {what} holds control characters"));
        }
        Ok(())
    }

    /// List entries, validated whole before anything
    /// runs: at most 1000 (the engine's cap), each
    /// non-empty and a valid [`Self::form_text`] — the
    /// engine would silently drop the empty ones and
    /// everything past the cap.
    fn form_items(items: &[String]) -> Result<(), String> {
        if items.len() > 1000 {
            return Err("a list here holds at most 1000 entries".into());
        }
        for item in items {
            if item.trim().is_empty() {
                return Err("a list entry cannot be empty".into());
            }
            Self::form_text("list entry", item)?;
        }
        Ok(())
    }

    /// A `YYYY-MM-DD` date that stands on the
    /// calendar, validated before any command runs:
    /// the engine's insert deletes the selection
    /// before it parses the date, so an impossible
    /// date refused there would already have cost the
    /// selected text. Years 0001–9999, as the engine.
    fn form_date(date: &str) -> Result<(), String> {
        let bad = || format!("{date:?} is not a date — use YYYY-MM-DD, a real calendar day");
        let bytes = date.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(bad());
        }
        let field = |range: std::ops::Range<usize>| -> Result<u32, String> {
            let part = &date[range];
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            part.parse().map_err(|_| bad())
        };
        let (year, month, day) = (field(0..4)?, field(5..7)?, field(8..10)?);
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err(bad()),
        };
        if year == 0 || day == 0 || day > days {
            return Err(bad());
        }
        Ok(())
    }

    /// The reason inserting a content control must
    /// refuse because the selection partially
    /// overlaps an existing control — it holds part
    /// of that control but not all of it, crossing
    /// one of its boundaries (Dot PR #49 P2).
    /// Wrapping such a selection nests the new
    /// markers across the old control's boundary, and
    /// replacing it deletes one of its markers and
    /// orphans the other; either way the existing
    /// control is split behind a success claim. A
    /// selection wholly inside a control's content
    /// (nesting), wholly around it including both
    /// markers, wholly outside it — hard against a
    /// marker included — and a caret anywhere pass.
    /// Read-only.
    fn form_control_boundary_blocker(&self) -> Option<String> {
        let (start, end) = self.session.sel.ordered();
        if start == end || start.story != end.story {
            return None;
        }
        let marker = wordcraft_engine::doc::para::OBJ.len_utf8();
        let sel_start = (start.path.0.as_slice(), start.off);
        let sel_end = (end.path.0.as_slice(), end.off);
        self.session
            .doc
            .control_ranges(start.story)
            .iter()
            .any(|range| {
                // The control whole, markers included,
                // and its content between them.
                let whole_start = (range.start.path.0.as_slice(), range.start.off);
                let whole_end = (range.end.path.0.as_slice(), range.end.off + marker);
                let content_start = (range.start.path.0.as_slice(), range.start.off + marker);
                let content_end = (range.end.path.0.as_slice(), range.end.off);
                let intersects = sel_start < whole_end && sel_end > whole_start;
                let inside_content = sel_start >= content_start && sel_end <= content_end;
                let around_whole = sel_start <= whole_start && sel_end >= whole_end;
                intersects && !inside_content && !around_whole
            })
            .then(|| {
                "insert a content control with a selection that does not cross \
                 an existing control's boundary — this selection holds part of \
                 a control but not all of it, and inserting here would split \
                 that control; select text wholly inside or wholly outside it, \
                 or the whole control, first"
                    .to_string()
            })
    }

    /// Insert a content control at the caret (batch
    /// 32, the engine's `developer.*` inserts), with
    /// the title and tag given (empty leaves them
    /// unset), list entries for a combo box /
    /// drop-down, and a starting date for a date
    /// picker. Rich text, plain text, and picture wrap
    /// a one-paragraph selection, as in Word; the
    /// other kinds replace it, and a whole-paragraph
    /// or multi-paragraph selection becomes a block
    /// control where the engine has it so. Entries or
    /// a date for a kind that holds neither refuse
    /// instead of being silently dropped. Inside a
    /// generated list's entries — a table of
    /// contents' entries included — or a selection
    /// crossing one, refuses: the next rebuild would
    /// delete the control with the old entries. A
    /// selection partially overlapping an existing
    /// control refuses too (see
    /// [`DocumentView::form_control_boundary_blocker`]).
    /// Returns the control now at the caret.
    /// Undoable; a protected document, and a control
    /// locked against editing around the caret, refuse
    /// through the engine guard.
    pub fn insert_form_control(
        &mut self,
        kind: FormControlKind,
        title: &str,
        tag: &str,
        items: &[String],
        date: Option<&str>,
    ) -> Result<FormControl, String> {
        let Some(command) = kind.command() else {
            return Err(
                "a repeating section item is made by its section — insert a \
                 repeating section instead"
                    .into(),
            );
        };
        Self::form_text("title", title)?;
        Self::form_text("tag", tag)?;
        if kind.is_list() {
            Self::form_items(items)?;
        } else if !items.is_empty() {
            return Err(format!(
                "a {} holds no list entries — clear the entries field first",
                kind.label().to_lowercase()
            ));
        }
        match (kind, date) {
            (FormControlKind::DatePicker, Some(date)) => Self::form_date(date)?,
            (FormControlKind::DatePicker, None) => {}
            (_, Some(_)) => {
                return Err(format!(
                    "a {} holds no date — clear the date field first",
                    kind.label().to_lowercase()
                ));
            }
            (_, None) => {}
        }
        // The list-entry regions, not only the
        // generated ones: a table of contents' entries
        // refuse too (Dot PR #49 P2).
        let regions = self.list_entry_regions();
        if let Some(blocker) = self.span_blocker("insert a content control", &regions) {
            return Err(blocker);
        }
        if let Some(blocker) = self.replace_blocker("insert a content control", &regions) {
            return Err(blocker);
        }
        if let Some(blocker) = self.form_control_boundary_blocker() {
            return Err(blocker);
        }
        let mut params = serde_json::json!({});
        if !title.is_empty() {
            params["title"] = serde_json::json!(title);
        }
        if !tag.is_empty() {
            params["tag"] = serde_json::json!(tag);
        }
        if kind.is_list() && !items.is_empty() {
            params["items"] = serde_json::json!(items);
        }
        if let Some(date) = date {
            params["date"] = serde_json::json!(date);
        }
        self.run(command, params)?;
        self.forms_state()
            .at_caret
            .ok_or_else(|| "the control was inserted but does not stand at the caret".to_string())
    }

    /// Apply properties to the control at the caret
    /// (batch 32, engine `developer.properties`; see
    /// [`FormProperties`]). No control at the caret
    /// refuses with the engine's reason. A placeholder
    /// given empty or all-whitespace refuses — the
    /// engine would silently keep the old one — as
    /// does a multi-line flag on a kind that is not
    /// plain text, or a display format on a kind that
    /// is not a date picker. Returns the control as
    /// it now stands. Undoable; a protected document
    /// refuses through the engine guard.
    pub fn apply_form_properties(
        &mut self,
        properties: &FormProperties,
    ) -> Result<FormControl, String> {
        Self::form_text("title", &properties.title)?;
        Self::form_text("tag", &properties.tag)?;
        if let Some(placeholder) = &properties.placeholder {
            if placeholder.trim().is_empty() {
                return Err("the placeholder cannot be emptied here — type the text it \
                     should show, or leave the field as it stands"
                    .into());
            }
            Self::form_text("placeholder", placeholder)?;
        }
        if let Some(format) = &properties.format {
            if format.trim().is_empty() {
                return Err("the date format cannot be empty — for example M/d/yyyy".into());
            }
            Self::form_text("date format", format)?;
        }
        if let Some(at) = self.forms_state().at_caret {
            if properties.multi_line.is_some() && at.kind != FormControlKind::PlainText {
                return Err(format!(
                    "only a plain text control has a multi-line setting — the \
                     control at the caret is a {}",
                    at.kind.label().to_lowercase()
                ));
            }
            if properties.format.is_some() && at.kind != FormControlKind::DatePicker {
                return Err(format!(
                    "only a date picker has a display format — the control at \
                     the caret is a {}",
                    at.kind.label().to_lowercase()
                ));
            }
        }
        let mut params = serde_json::json!({
            "title": properties.title,
            "tag": properties.tag,
            "lockDelete": properties.lock_delete,
            "lockEdit": properties.lock_edit,
            "temporary": properties.temporary,
        });
        if let Some(placeholder) = &properties.placeholder {
            params["placeholder"] = serde_json::json!(placeholder);
        }
        if let Some(multi_line) = properties.multi_line {
            params["multiLine"] = serde_json::json!(multi_line);
        }
        if let Some(format) = &properties.format {
            params["format"] = serde_json::json!(format);
        }
        let out = self.run("developer.properties", params)?;
        Self::form_control(&out)
            .ok_or_else(|| "the properties applied but the control cannot be read back".to_string())
    }

    /// Replace the list entries of the combo box /
    /// drop-down at the caret (batch 32, engine
    /// `developer.properties` with `items`): each
    /// entry's value becomes its display text, as the
    /// panel's one field can only say — an imported
    /// control that kept display and value apart
    /// loses that split here, and the panel says so
    /// before this runs. Any other kind at the caret
    /// refuses. Returns the control as it now stands.
    /// Undoable; protected guard applies.
    pub fn set_form_items(&mut self, items: &[String]) -> Result<FormControl, String> {
        Self::form_items(items)?;
        match self.forms_state().at_caret {
            Some(at) if at.kind.is_list() => {}
            Some(at) => {
                return Err(format!(
                    "only a combo box or drop-down holds list entries — the \
                     control at the caret is a {}",
                    at.kind.label().to_lowercase()
                ));
            }
            None => return Err("the caret is not in a content control".into()),
        }
        let out = self.run(
            "developer.properties",
            serde_json::json!({ "items": items }),
        )?;
        Self::form_control(&out)
            .ok_or_else(|| "the entries applied but the control cannot be read back".to_string())
    }

    /// Tick or untick the check box at the caret
    /// (batch 32, engine `developer.toggleCheckBox`)
    /// and return its new state. Any other kind at
    /// the caret, and a check box locked against
    /// editing, refuse with the engine's reason.
    /// Undoable; filling a form in a protected
    /// document still ticks, as in Word.
    pub fn toggle_form_check_box(&mut self) -> Result<bool, String> {
        let out = self.run("developer.toggleCheckBox", serde_json::json!({}))?;
        Ok(out
            .get("checked")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false))
    }

    /// Choose the entry at `index` in the combo box /
    /// drop-down at the caret (batch 32, engine
    /// `developer.chooseItem` by position, so entries
    /// sharing a display choose the one clicked) and
    /// return it. An index past the list, any other
    /// kind at the caret, and a list locked against
    /// editing refuse with the engine's reason.
    /// Undoable; form filling under protection works.
    pub fn choose_form_item(&mut self, index: usize) -> Result<FormItem, String> {
        let out = self.run(
            "developer.chooseItem",
            serde_json::json!({ "index": index }),
        )?;
        Ok(FormItem {
            display: out
                .get("display")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
            value: out
                .get("value")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }

    /// Set the date picker's date at the caret (batch
    /// 32, engine `developer.setDate`), shown in the
    /// control's own display format, and return that
    /// shown text. The date is validated here first
    /// (see [`Self::form_date`]); any other kind at
    /// the caret, and a picker locked against editing,
    /// refuse with the engine's reason. Undoable;
    /// form filling under protection works.
    pub fn set_form_date(&mut self, date: &str) -> Result<String, String> {
        Self::form_date(date)?;
        let out = self.run("developer.setDate", serde_json::json!({ "date": date }))?;
        Ok(out
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// Remove the content control at the caret (batch
    /// 32, engine `developer.removeControl`): its
    /// real content stays as ordinary text, its
    /// placeholder goes with it, and the returned
    /// control is the one that stood there. A control
    /// locked against deletion refuses with the
    /// engine's reason. Undoable; a protected document
    /// refuses through the engine guard.
    pub fn remove_form_control(&mut self) -> Result<FormControl, String> {
        let at = self
            .forms_state()
            .at_caret
            .ok_or_else(|| "the caret is not in a content control".to_string())?;
        self.run("developer.removeControl", serde_json::json!({}))?;
        Ok(at)
    }

    /// Show Design Mode frames around the body's
    /// content controls, or hide them (batch 32,
    /// engine `developer.designMode`). A view
    /// preference, not a document edit — no undo step,
    /// no dirty flag, no content revision; the shell
    /// paints the frames from
    /// [`Self::control_frame_rects`]. Returns the
    /// state as it now stands.
    pub fn set_design_mode(&mut self, value: bool) -> Result<bool, String> {
        let out = self.run(
            "developer.designMode",
            serde_json::json!({ "value": value }),
        )?;
        Ok(out
            .get("designMode")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.session.view.design_mode))
    }

    /// Design Mode frame rects (batch 32): page and
    /// rect in page points for the content of each
    /// body control, from the engine's own selection
    /// geometry — the same rects a selection over the
    /// content would shade, so a control wrapping
    /// lines frames per line. Empty when Design Mode
    /// is off. At most 400 controls frame (the
    /// upstream frontend's cap); a control whose
    /// content has no geometry (an empty picture
    /// control) frames its caret instead of vanishing.
    /// Controls outside the body do not frame.
    pub fn control_frame_rects(&self) -> Vec<(usize, Rect)> {
        if !self.session.view.design_mode {
            return Vec::new();
        }
        let mut rects = Vec::new();
        for range in self
            .session
            .doc
            .control_ranges(StoryRef::Body)
            .into_iter()
            .take(400)
        {
            let start = range.content_start();
            let framed = wordcraft_engine::cmd::table_mouse::selection_rects(
                &self.layout,
                &self.session.doc,
                &start,
                &range.end,
                self.session.page_hint,
            );
            if framed.is_empty() {
                if let Some(caret) = self.layout.caret_on(&start, self.session.page_hint) {
                    rects.push((
                        caret.page,
                        Rect {
                            x: caret.x,
                            y: caret.top,
                            w: caret.width.max(8.0),
                            h: caret.height,
                        },
                    ));
                }
            } else {
                rects.extend(framed.into_iter().map(|(page, r)| {
                    (
                        page,
                        Rect {
                            x: r.x,
                            y: r.y,
                            w: r.w,
                            h: r.h,
                        },
                    )
                }));
            }
        }
        rects
    }

    // --- Navigation + accessibility checker (batch
    // 33): the outline is the engine's own heading /
    // bookmark targets (`link.targets`, batch 23) and
    // the findings are the engine's own checker
    // (`file.accessibility`, pure) — no heading rule,
    // contrast ratio, or alt-text judgement is
    // reimplemented here. This bridge only parses
    // the report, lands the caret where a finding
    // stands, and runs a one-click fix the engine
    // itself offered, from a short allowlist.

    /// The accessibility checker's findings (batch
    /// 33, see [`AccessibilityState`]). Read-only:
    /// `file.accessibility` is a pure engine command,
    /// so the selection, dirty flag, and revisions
    /// stand exactly as they were.
    pub fn accessibility_state(&mut self) -> AccessibilityState {
        let value = self
            .run("file.accessibility", serde_json::json!({}))
            .unwrap_or_default();
        Self::accessibility_parse(&value)
    }

    /// One `file.accessibility` answer as an
    /// [`AccessibilityState`]. A malformed item (no
    /// kind or no issue wording) is dropped rather
    /// than shown as a finding nobody can act on;
    /// the engine's own items always carry both.
    /// The one fix wording the engine states as a
    /// command (`file.properties {title}`) is said
    /// in words here — the panel is not a console.
    fn accessibility_parse(value: &serde_json::Value) -> AccessibilityState {
        let issues: Vec<A11yIssue> = value
            .get("issues")
            .and_then(|issues| issues.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|item| {
                        let kind = A11yKind::from_name(item.get("kind")?.as_str()?);
                        let issue = item.get("issue")?.as_str()?.to_string();
                        let fix =
                            item.get("fix")
                                .and_then(|fix| fix.as_str())
                                .map(|fix| match fix {
                                    "file.properties {title}" => {
                                        "Set a document title in the file properties".to_string()
                                    }
                                    other => other.to_string(),
                                });
                        Some(A11yIssue {
                            kind,
                            rule: item
                                .get("rule")
                                .and_then(|rule| rule.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            issue,
                            fix,
                            navigable: item.get("pos").is_some() || item.get("select").is_some(),
                            action_label: Self::a11y_action(item)
                                .map(|(label, _, _)| label.to_string()),
                            raw: item.clone(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let count = |kind: &A11yKind| issues.iter().filter(|issue| &issue.kind == kind).count();
        AccessibilityState {
            errors: count(&A11yKind::Error),
            warnings: count(&A11yKind::Warning),
            tips: count(&A11yKind::Tip),
            capped: issues.len() >= 500,
            issues,
        }
    }

    /// The one-click fix an engine finding offers,
    /// when this bridge will run it: the label, the
    /// command, and its parameters, from the exact
    /// allowlist of actions the pinned engine
    /// offers (mark an object decorative, place it
    /// in line with text, repeat a table's header
    /// row), parameters exact. Anything else — a
    /// future engine action, a changed parameter —
    /// is not offered as a button here; the fix
    /// wording still stands, and no command string
    /// from a report is ever run blind.
    fn a11y_action(item: &serde_json::Value) -> Option<(&str, &'static str, serde_json::Value)> {
        let action = item.get("action")?;
        let label = action.get("label")?.as_str()?;
        let command = action.get("command")?.as_str()?;
        let params = action.get("params")?;
        let (command, want): (&'static str, serde_json::Value) = match command {
            "object.altText" => ("object.altText", serde_json::json!({ "decorative": true })),
            "arrange.wrap" => ("arrange.wrap", serde_json::json!({ "wrap": "inline" })),
            "table.repeatHeader" => ("table.repeatHeader", serde_json::json!({ "value": true })),
            _ => return None,
        };
        (params == &want).then_some((label, command, want))
    }

    /// The finding at `index` as it stands now,
    /// verified against the snapshot row the panel
    /// showed: the checker re-runs and the item
    /// must be exactly the clicked one. A document
    /// edited since the snapshot (or an index past
    /// the end) refuses instead of acting on
    /// whatever finding moved into that place.
    fn a11y_verified(&mut self, index: usize, shown: &A11yIssue) -> Result<A11yIssue, String> {
        let state = self.accessibility_state();
        match state.issues.into_iter().nth(index) {
            Some(current) if current.raw == shown.raw => Ok(current),
            _ => Err(
                "the accessibility findings changed since the panel snapshot — \
                 recheck and pick the finding again"
                    .into(),
            ),
        }
    }

    /// Land the caret (or the selection) where a
    /// finding stands: its `select` range when the
    /// engine gives one (the object or link text
    /// the finding is about), else its `pos`.
    /// Returns whether the selection moved. Pure
    /// navigation: no dirty flag, no revision bump.
    fn a11y_land(&mut self, issue: &A11yIssue) -> Result<bool, String> {
        let before = self.session.sel.clone();
        if let Some(select) = issue.raw.get("select") {
            let anchor: Pos = serde_json::from_value(
                select
                    .get("anchor")
                    .cloned()
                    .ok_or("the finding's selection is malformed")?,
            )
            .map_err(|_| "the finding's selection is malformed".to_string())?;
            let focus: Pos = serde_json::from_value(
                select
                    .get("focus")
                    .cloned()
                    .ok_or("the finding's selection is malformed")?,
            )
            .map_err(|_| "the finding's selection is malformed".to_string())?;
            self.session.sel = Selection {
                anchor: self.session.doc.clamp(&anchor),
                focus: self.session.doc.clamp(&focus),
            };
        } else if let Some(pos) = issue.raw.get("pos") {
            let pos: Pos = serde_json::from_value(pos.clone())
                .map_err(|_| "the finding's position is malformed".to_string())?;
            let pos = self.session.doc.clamp(&pos);
            self.session.sel = Selection {
                anchor: pos.clone(),
                focus: pos,
            };
        } else {
            return Err(
                "this finding is about the whole document — there is nowhere to jump to".into(),
            );
        }
        let moved = self.session.sel != before;
        if moved {
            self.drag = None;
            self.change_target = None;
            self.session.close_typing();
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
        }
        Ok(moved)
    }

    /// Jump to the finding the panel showed at
    /// `index` (batch 33), verified as it now
    /// stands (see [`Self::a11y_verified`]).
    /// Returns whether the selection moved.
    pub fn goto_accessibility_issue(
        &mut self,
        index: usize,
        shown: &A11yIssue,
    ) -> Result<bool, String> {
        let issue = self.a11y_verified(index, shown)?;
        self.a11y_land(&issue)
    }

    /// Run the one-click fix the panel showed at
    /// `index` (batch 33): verified as it now
    /// stands, landed on first (the engine's action
    /// runs with the caret at the finding, or the
    /// object selected), then the allowlisted
    /// command. Returns the fix label and how many
    /// findings the recheck still reports, so the
    /// status can say what remains instead of
    /// claiming the document is now clean. A
    /// protected document refuses through the
    /// engine guard, with its reason.
    pub fn fix_accessibility_issue(
        &mut self,
        index: usize,
        shown: &A11yIssue,
    ) -> Result<(String, usize), String> {
        let issue = self.a11y_verified(index, shown)?;
        let (label, command, params) = Self::a11y_action(&issue.raw).ok_or_else(|| {
            "this finding has no one-click fix here — its fix wording says what to do".to_string()
        })?;
        let label = label.to_string();
        // Land first (the action runs at the finding),
        // but a refused fix restores the selection it
        // found: the refusal changes nothing, and the
        // panel pin stays current for the next click.
        let before = self.session.sel.clone();
        let page_hint = self.session.page_hint;
        self.a11y_land(&issue)?;
        if let Err(e) = self.run(command, params) {
            self.session.sel = before;
            self.session.page_hint = page_hint;
            return Err(e);
        }
        Ok((label, self.accessibility_state().total()))
    }

    // --- Document properties / inspector (batch 34):
    // the engine's core + custom properties
    // (`file.properties`). Reading goes to the
    // document the session holds, never through the
    // command: `file.properties` is a mutating spec,
    // so even an empty call would checkpoint undo
    // and bump revisions behind a read-only panel.
    // Every write runs the command, so undo, dirty,
    // and the protected-document refusal stay the
    // engine's; this bridge validates what the
    // engine would store unchecked (core text past
    // its stated 1 MiB, characters that cannot go
    // into the saved XML) and refuses a
    // typed custom property instead of converting
    // it to text behind a success claim.

    /// The document's properties as they stand
    /// (batch 34, see [`DocumentProperties`]).
    /// Read-only: selection, dirty flag, undo, and
    /// revisions stand exactly as they were.
    pub fn document_properties(&self) -> DocumentProperties {
        let core = &self.session.doc.core;
        DocumentProperties {
            title: core.title.clone(),
            subject: core.subject.clone(),
            author: core.creator.clone(),
            keywords: core.keywords.clone(),
            comments: core.description.clone(),
            category: core.category.clone(),
            last_modified_by: core.last_modified_by.clone(),
            created: core.created.clone(),
            modified: core.modified.clone(),
            revision: core.revision,
            custom: self
                .session
                .doc
                .custom_props
                .iter()
                .map(|prop| CustomDocumentProperty {
                    name: prop.name.clone(),
                    kind: prop.kind.clone(),
                    value: prop.value.clone(),
                    link_target: prop.link_target.clone(),
                    odf_user_field: prop.odf_user_field,
                })
                .collect(),
        }
    }

    /// A property value, validated before any
    /// command runs: at most 1 MiB (the engine's
    /// stated cap for property text), no control
    /// characters but tab and line breaks — an
    /// existing comments value may carry those, and
    /// an untouched field must preserve it exactly —
    /// no object markers, and no U+FFFE / U+FFFF.
    /// Those two are not control characters, but
    /// XML 1.0 cannot carry them even as character
    /// references, so the saved file's serializer
    /// drops them silently; accepting them here
    /// would claim a value the next save loses.
    /// The refusal set matches what the serializer
    /// drops (its `is_xml_char`), plus the object
    /// marker and the other controls this panel
    /// already refused. A refusal changes nothing.
    fn property_text(what: &str, text: &str) -> Result<(), String> {
        if text.len() > 1024 * 1024 {
            return Err(format!("the {what} here is at most 1 MiB of text"));
        }
        if text.chars().any(|c| {
            (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
                || matches!(c, '\u{fffc}' | '\u{fffe}' | '\u{ffff}')
        }) {
            return Err(format!(
                "the {what} holds characters the saved XML cannot carry"
            ));
        }
        Ok(())
    }

    /// Apply the editable six (batch 34, engine
    /// `file.properties`). Returns whether anything
    /// changed: an edit that already stands is a
    /// no-op — no command, no undo step, no dirty
    /// flag, even on a protected document, because
    /// nothing was asked to change. A real change
    /// is one undo step; a protected document
    /// refuses through the engine guard with its
    /// reason and changes nothing. Values stand
    /// literally — leading and trailing spaces are
    /// the user's, never trimmed behind their back.
    pub fn apply_document_properties(
        &mut self,
        edit: &DocumentPropertyEdit,
    ) -> Result<bool, String> {
        for (what, text) in [
            ("title", &edit.title),
            ("subject", &edit.subject),
            ("author", &edit.author),
            ("keywords", &edit.keywords),
            ("comments", &edit.comments),
            ("category", &edit.category),
        ] {
            Self::property_text(what, text)?;
        }
        let now = self.document_properties();
        if now.title == edit.title
            && now.subject == edit.subject
            && now.author == edit.author
            && now.keywords == edit.keywords
            && now.comments == edit.comments
            && now.category == edit.category
        {
            return Ok(false);
        }
        self.run(
            "file.properties",
            serde_json::json!({
                "title": edit.title,
                "subject": edit.subject,
                "author": edit.author,
                "keywords": edit.keywords,
                "comments": edit.comments,
                "category": edit.category,
            }),
        )?;
        let after = self.document_properties();
        if after.title != edit.title
            || after.subject != edit.subject
            || after.author != edit.author
            || after.keywords != edit.keywords
            || after.comments != edit.comments
            || after.category != edit.category
        {
            return Err(
                "the properties applied but do not read back as typed — recheck the panel".into(),
            );
        }
        Ok(true)
    }

    /// The custom properties matching `name` the way
    /// Word and the engine match them:
    /// case-insensitively. More than one is a file
    /// this panel will not guess at — the engine's
    /// set would update only the first and its
    /// removal would delete every match, either way
    /// acting on a property the row did not show.
    fn custom_matches(&self, name: &str) -> Vec<CustomDocumentProperty> {
        self.document_properties()
            .custom
            .into_iter()
            .filter(|prop| prop.name.eq_ignore_ascii_case(name))
            .collect()
    }

    /// Add or update a custom text property (batch
    /// 34, engine `file.properties` custom). The
    /// name is trimmed (the engine would store the
    /// spaces and match past them) and must stand
    /// 1–255 characters with no control characters
    /// and no U+FFFE / U+FFFF (the name is saved as
    /// an XML attribute value, whose serializer
    /// drops those two silently, like a value);
    /// the value stands literally. An existing
    /// property of the same name in another case
    /// keeps its file spelling — the returned
    /// property is the one that now stands, so the
    /// status names it as the file does. A linked
    /// property keeps its bookmark link (the
    /// engine's string form). A typed (non-text)
    /// property of that name refuses instead of
    /// being converted to text; delete it first if
    /// that is really meant. Setting the value that
    /// already stands is a no-op. One undo step; a
    /// protected document refuses through the
    /// engine guard.
    pub fn set_custom_document_property(
        &mut self,
        name: &str,
        value: &str,
    ) -> Result<CustomDocumentProperty, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 255 {
            return Err("a custom property name here is 1–255 characters".into());
        }
        if name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffc}' | '\u{fffe}' | '\u{ffff}'))
        {
            return Err(
                "the custom property name holds characters the saved XML cannot carry".into(),
            );
        }
        Self::property_text("custom property value", value)?;
        // Match past surrounding spaces too: a file
        // property spelled " Project" is the one the
        // row showed, and setting the trimmed name
        // must update it — not add a second property
        // beside it. The command then runs under the
        // file's exact spelling, which stands.
        let matches: Vec<CustomDocumentProperty> = self
            .document_properties()
            .custom
            .into_iter()
            .filter(|prop| prop.name.trim().eq_ignore_ascii_case(name))
            .collect();
        if matches.len() > 1 {
            return Err(format!(
                "more than one custom property is named {name} (names match \
                 ignoring case) — this panel will not guess which one to change"
            ));
        }
        if let Some(existing) = matches.first() {
            if !existing.is_text() {
                return Err(format!(
                    "custom property {} holds {} data, not text — setting it \
                     here would convert it to text; delete it first if that \
                     is really meant",
                    existing.name, existing.kind
                ));
            }
            if existing.value == value {
                return Ok(existing.clone());
            }
        }
        let key = matches
            .first()
            .map(|existing| existing.name.clone())
            .unwrap_or_else(|| name.to_string());
        self.run(
            "file.properties",
            serde_json::json!({ "custom": { key.as_str(): value } }),
        )?;
        self.custom_matches(&key)
            .into_iter()
            .next()
            .filter(|prop| prop.value == value && prop.is_text())
            .ok_or_else(|| {
                "the custom property applied but cannot be read back — recheck the panel"
                    .to_string()
            })
    }

    /// Delete the custom property the panel showed
    /// (batch 34), by its exact name — typed and
    /// linked properties included, because the
    /// delete is the explicit act. A name that no
    /// longer stands refuses instead of claiming a
    /// deletion, and duplicate names (case aside)
    /// refuse rather than deleting every match
    /// behind one row. One undo step; a protected
    /// document refuses through the engine guard.
    pub fn remove_custom_document_property(&mut self, name: &str) -> Result<(), String> {
        let matches = self.custom_matches(name);
        if matches.is_empty() {
            return Err(format!(
                "no custom property named {name} stands — recheck the panel"
            ));
        }
        if matches.len() > 1 {
            return Err(format!(
                "more than one custom property is named {name} (names match \
                 ignoring case) — this panel will not delete them all behind \
                 one row"
            ));
        }
        self.run(
            "file.properties",
            serde_json::json!({ "custom": { name: null } }),
        )?;
        if !self.custom_matches(name).is_empty() {
            return Err(
                "the custom property was deleted but still reads back — recheck the panel".into(),
            );
        }
        Ok(())
    }

    /// Jump to the heading the outline showed
    /// (batch 33): that exact heading — block, level,
    /// and text — must still stand in the engine's
    /// list, so a stale row refuses instead of
    /// landing on whatever heading (or paragraph)
    /// moved into its block under the old label.
    /// Returns whether the selection moved. Pure
    /// navigation: no dirty flag, no revision bump,
    /// redo kept.
    pub fn goto_heading(&mut self, shown: &HeadingTarget) -> Result<bool, String> {
        if !self.link_targets().headings.contains(shown) {
            return Err("that heading is no longer there — recheck and pick it again".into());
        }
        let pos = Pos {
            story: StoryRef::Body,
            path: wordcraft_engine::doc::Path(vec![shown.block as u32]),
            off: 0,
        };
        let before = self.session.sel.clone();
        self.session.sel = Selection {
            anchor: pos.clone(),
            focus: pos,
        };
        let moved = self.session.sel != before;
        if moved {
            self.drag = None;
            self.change_target = None;
            self.session.close_typing();
            if let Some((page, _)) = self.caret_rect() {
                self.session.page_hint = page;
            }
        }
        Ok(moved)
    }

    /// The heading the caret stands under (batch
    /// 33): the last body heading at or before the
    /// caret's block, by body block, or `None` when
    /// the caret is before the first heading or
    /// outside the body (a header caret is under no
    /// body heading, and the outline must not claim
    /// one). Read-only.
    pub fn current_heading_block(&mut self) -> Option<usize> {
        let focus = &self.session.sel.focus;
        if focus.story != StoryRef::Body {
            return None;
        }
        // The first path index is the top-level body
        // block even inside a table cell.
        let caret_block = *focus.path.0.first()? as usize;
        self.link_targets()
            .headings
            .iter()
            .map(|heading| heading.block)
            .rfind(|block| *block <= caret_block)
    }

    /// Recovery file beside the document (never the document
    /// itself): autosave must never silently overwrite the
    /// user's file. Untitled/sample docs recover from temp dir.
    pub fn recovery_path(&self) -> PathBuf {
        recovery_path_for(self.path.as_deref())
    }

    /// Autosave (#15): atomic recovery write; dirty/path/edits
    /// are untouched — only an explicit save clears them.
    pub fn autosave_recovery(&mut self) -> Result<PathBuf, String> {
        let target = self.recovery_path();
        self.autosave_recovery_to(&target)
    }

    /// Autosave to an explicit target (shell uses a separate
    /// session path while an older recovery offer is pending,
    /// so the offered copy is never overwritten before the user
    /// chooses). Same-content-revision autosaves are skipped:
    /// the copy already holds this exact content (a paint-only
    /// spellcheck toggle since then changes nothing to save).
    pub fn autosave_recovery_to(&mut self, target: &Path) -> Result<PathBuf, String> {
        if self.last_autosaved_content_revision == Some(self.content_revision) && target.exists() {
            self.own_recovery
                .insert(target.to_path_buf(), recovery_identity(target));
            return Ok(target.to_path_buf());
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let bytes = io::save_bytes(&name, &self.session.doc)?;
        atomic_write_docx(target, &bytes, false)?;
        self.own_recovery
            .insert(target.to_path_buf(), recovery_identity(target));
        self.edits_since_autosave = 0;
        self.last_autosaved_content_revision = Some(self.content_revision);
        Ok(target.to_path_buf())
    }

    /// Delete this session's own recovery copies, preserving
    /// protected (offered, undecided) ones for a later decision.
    pub fn clear_recovery(&mut self) {
        let protected = &self.protected_recovery;
        self.own_recovery.retain(|recovery, identity| {
            if protected.contains(recovery) {
                return true;
            }
            // Serialize against another instance's Discard /
            // promotion on this path (round 9 P1): try_lock
            // on the sibling .reserve marker — never blocking,
            // because this session may itself hold the slot
            // reservation lock on its own autosave slot.
            // Lock unavailable: keep ownership, delete nothing;
            // a later cleanup retries.
            let Ok(lock) = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(recovery.with_extension("reserve"))
            else {
                return true;
            };
            if lock.try_lock().is_err() {
                return true;
            }
            // Delete only the exact version this session owns.
            // A different file at the path (another instance
            // promoted its autosave there after ours) is not
            // ours: drop ownership, keep the file.
            if identity.is_some() && recovery_identity(recovery) == *identity {
                let _ = std::fs::remove_file(recovery);
            }
            false
        });
    }

    /// Claim a recovery file as this session's own (shell
    /// promotes its session autosave to the main recovery copy
    /// after the last offer is discarded; save cleanup may
    /// then delete it like any autosave this session wrote).
    pub fn mark_own_recovery(&mut self, path: &Path) {
        self.own_recovery
            .insert(path.to_path_buf(), recovery_identity(path));
    }

    /// Move ownership from one recovery path to another
    /// (shell promotes its session slot to the main copy):
    /// the slot path must stop being "ours" before its lock
    /// is released, or a later Save cleanup would delete the
    /// next instance's autosave written into that same slot
    /// (Dot PR #21 round 7 P1).
    pub fn transfer_own_recovery(&mut self, from: &Path, to: &Path) {
        self.own_recovery.remove(from);
        self.own_recovery
            .insert(to.to_path_buf(), recovery_identity(to));
    }

    /// Drop ownership of a recovery path this session no
    /// longer holds (slot released): save cleanup must never
    /// delete whatever another instance writes there next.
    pub fn unmark_own_recovery(&mut self, path: &Path) {
        self.own_recovery.remove(path);
    }

    /// Whether this session wrote (or explicitly recovered)
    /// the recovery copy at `path`: such copies are this
    /// session's autosave, never undecided candidates to offer.
    pub fn is_own_recovery(&self, path: &Path) -> bool {
        self.own_recovery.contains_key(path)
    }

    /// Mark recovery copies as offered-but-undecided: save
    /// cleanup preserves them and they cannot be save targets.
    /// The shell sets this for every candidate it displays and
    /// clears a path only after Recover/Discard decides it.
    pub fn protect_recovery(&mut self, paths: &[PathBuf]) {
        self.protected_recovery = paths.to_vec();
    }

    /// Load a recovery file as the document, keeping the
    /// original path so explicit Save writes back there.
    /// Dirty stays true: recovered content is unsaved by
    /// definition until the user saves.
    pub fn open_recovery(recovery: &Path, original: Option<&Path>) -> Result<Self, String> {
        let mut view = Self::open_path(recovery)?;
        view.path = original.map(|p| p.to_path_buf());
        if let Some(orig) = original {
            view.name = orig
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| orig.display().to_string());
        }
        // User explicitly chose this copy: it is ours to clean
        // up after a successful save.
        view.own_recovery
            .insert(recovery.to_path_buf(), recovery_identity(recovery));
        view.session.dirty = true;
        view.edits_since_save = 1;
        view.edits_since_autosave = 1;
        Ok(view)
    }

    /// Hybrid slot raster: engine page raster at `scale`, cropped to
    /// the slot rect, premultiplied BGRA8 for GPUI RenderImage.
    /// Returns (width, height, pixels).
    pub fn slot_raster(&self, page: usize, rect: Rect, scale: f32) -> Option<(u32, u32, Vec<u8>)> {
        let page_layout = self.layout.pages.get(page)?;
        // The raster slot paints on the same
        // paper and with the same marks as
        // the native scene (batch 45), so a
        // fallback run never stands on white
        // beside tinted paper or drops a mark
        // the scene shows.
        let options = RenderOptions {
            display: self.display_options(),
            paper: self.session.prefs.paper_color.color(),
            ..RenderOptions::default()
        };
        let img = render_page(&self.session.doc, page_layout, scale, &options);
        let x0 = (rect.x * scale).floor().max(0.0) as u32;
        let y0 = (rect.y * scale).floor().max(0.0) as u32;
        let x1 = ((rect.x + rect.w) * scale).ceil() as u32;
        let y1 = ((rect.y + rect.h) * scale).ceil() as u32;
        let x1 = x1.min(img.width);
        let y1 = y1.min(img.height);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y1 {
            let row = ((y * img.width + x0) * 4) as usize;
            out.extend_from_slice(&img.pixels[row..row + (w * 4) as usize]);
        }
        // Premultiplied RGBA -> BGRA for RenderImage.
        for px in out.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        Some((w, h, out))
    }
}

/// Recovery-copy file names (`*.wc-recovery.docx`,
/// `*.wc-session-recovery.docx`, `*.wc-session2-recovery.docx`,
/// …) are reserved: never valid explicit save targets.
pub fn is_recovery_file_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let Some(stem) = lower.strip_suffix("-recovery.docx") else {
        return false;
    };
    stem.ends_with(".wc")
        || stem
            .rsplit(".wc-session")
            .next()
            .is_some_and(|n| stem.contains(".wc-session") && n.chars().all(|c| c.is_ascii_digit()))
}

pub fn recovery_path_for(path: Option<&Path>) -> PathBuf {
    match path {
        Some(p) => p.with_extension("wc-recovery.docx"),
        None => std::env::temp_dir().join("wordcraft-gpui-untitled.wc-recovery.docx"),
    }
}

/// Autosave policy (#15): dirty, idle at least 2s, and either
/// 30s since the last autosave or 50 edits since save.
pub fn autosave_due(dirty: bool, idle_ms: u64, since_autosave_ms: u64, edits: u64) -> bool {
    dirty && idle_ms >= 2_000 && (since_autosave_ms >= 30_000 || edits >= 50)
}

/// Write docx bytes atomically. `backup` copies an existing
/// target to `<target>.bak` before the rename (first save only,
/// decided by the caller).
pub fn atomic_write_docx(target: &Path, bytes: &[u8], backup: bool) -> Result<(), String> {
    atomic_write_format(target, bytes, DocFormat::Docx, backup)
}

/// Atomic write for any interop format (batch 14): validate
/// the format's magic before touching the target (ZIP for
/// `.docx`, `%PDF-` for PDF, UTF-8 text for Markdown), then
/// tmp + fsync + optional first-overwrite `.bak` + rename +
/// directory fsync, exactly as the docx save always did.
/// The backup keeps the whole file name (`notes.md.bak`,
/// `doc.pdf.bak`), never replacing the extension.
pub fn atomic_write_format(
    target: &Path,
    bytes: &[u8],
    format: DocFormat,
    backup: bool,
) -> Result<(), String> {
    match format {
        DocFormat::Docx => {
            if bytes.len() < 4 || &bytes[..4] != b"PK\x03\x04" {
                return Err("export is not a ZIP/docx package".into());
            }
        }
        DocFormat::Pdf => {
            if !bytes.starts_with(b"%PDF-") {
                return Err("export is not a PDF document".into());
            }
        }
        DocFormat::Markdown => {
            if std::str::from_utf8(bytes).is_err() {
                return Err("export is not UTF-8 Markdown text".into());
            }
        }
    }
    let dir = target
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let tmp = dir.join(format!(
        ".wc-tmp-{}-{}",
        std::process::id(),
        target.file_name().unwrap_or_default().to_string_lossy()
    ));
    let write_tmp = || -> Result<(), String> {
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())
    };
    if let Err(e) = write_tmp() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if backup && target.exists() {
        let ext = target
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        let bak = target.with_extension(format!("{ext}.bak"));
        if let Err(e) = std::fs::copy(target, &bak) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("backup failed: {e}"));
        }
    }
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Batch 8 selection/caret expansion (plan Batch 1): hit-test,
/// drag, keyboard extension, word/line units, replace/delete,
/// undo restore. Separate module so doc_view tests stay readable.
#[cfg(test)]
mod selection_tests;

/// Batch 10 heading-style/list tests: H1–H3 + Normal, bullet/
/// numbered toggle, indent/outdent levels, Enter continuation,
/// active state, undo, save/reopen.
#[cfg(test)]
mod style_list_tests;

/// Batch 11 find/replace tests: count/current, next/previous
/// wrap, match case, highlight rects, stale fencing, replace
/// one/all, one-undo Replace All, protected guard, Esc
/// snapshot, save/reopen.
#[cfg(test)]
mod find_replace_tests;

/// Batch 12 rich font tests: family/size/color apply,
/// mixed state, per-run stepper, pending caret format,
/// invalid-input refusal, document/available family list,
/// protected guard, save/reopen.
#[cfg(test)]
mod font_tests;

/// Batch 13 table tests: insert sizes, Tab/Shift+Tab cell
/// navigation, add/delete row/column, cell selection
/// shading, invalid-size refusal, protected guard,
/// save/reopen.
#[cfg(test)]
mod table_tests;

/// Batch 14 interop tests: format detection, Markdown
/// open/save-as round-trips, PDF export (not a save),
/// lossy classification, protected export, spanning-table
/// page transition (Dot PR #30 P3).
#[cfg(test)]
mod interop_tests;

/// Batch 15 perf tests: pure navigation never relayouts or
/// bumps the scene revision, scene-cache hits skip draw
/// extraction, word count is cached per revision, and the
/// unsupported-element scan is budget-bounded per call.
#[cfg(test)]
mod perf_tests;

/// Batch 16 hardening tests: deterministic malformed-input
/// fuzzing (docx/markdown open never panics), property-style
/// random edit sequences (undo-all/redo-all invariant), and
/// autosave/recovery + large-document soaks.
#[cfg(test)]
mod hardening_tests;

/// Batch 17 spellcheck tests: squiggle toggle (view-only,
/// no dirty/undo), proofing language per selection,
/// do-not-check, mixed-language state, invalid-tag
/// refusal, offered languages really proof. Batch 18
/// adds suggestions/apply/ignore/add-to-dictionary.
#[cfg(test)]
mod spellcheck_tests;

/// Batch 18 image-insert tests: real PNG insert, scene
/// slot, undo, .docx round-trip, refusal honesty.
#[cfg(test)]
mod image_tests;

/// Batch 19 tests: picture resize/alt and header/footer
/// create/edit/close, refusal and no-op honesty,
/// .docx round-trips.
#[cfg(test)]
mod picture_header_tests;

/// Batch 20 page-setup tests: margins, orientation,
/// columns, multi-section and protected honesty.
#[cfg(test)]
mod page_setup_tests;

/// Batch 21 notes/comments tests: footnote/endnote
/// insert/type/return, comment threads, navigation,
/// refusal and protected honesty, .docx round-trips.
#[cfg(test)]
mod notes_tests;

/// Batch 22 track-changes tests: toggle, recorded
/// insert/delete/format, accept/reject/all honesty,
/// protected guard, .docx round-trip.
#[cfg(test)]
mod track_tests;

/// Batch 23 link tests: hyperlink insert/edit/remove,
/// place-in-document targets, bookmarks, table of
/// contents insert/update/remove, refusal honesty,
/// .docx round-trips.
#[cfg(test)]
mod link_tests;

/// Batch 24 caption/cross-reference tests: caption
/// insert/numbering/options, cross-reference targets
/// and insert, ambiguity and inside-target refusals,
/// field update, protected honesty, `.docx`
/// round-trips.
#[cfg(test)]
mod xref_tests;

/// Batch 25 table-of-figures/index tests: insert and
/// update with options, index entry marking (single,
/// Mark All, cross-reference, bookmark range),
/// wrapped-range conversion, locked/unreachable
/// generated-list refusals, protected honesty, `.docx`
/// round-trips.
#[cfg(test)]
mod figures_index_tests;

/// Batch 26 bibliography/citation tests: source
/// add/edit/remove, citation insert, style change,
/// bibliography insert/update, locked/unreachable
/// refusals, protected honesty, `.docx` round-trips.
#[cfg(test)]
mod bibliography_tests;

/// Batch 27 table-of-authorities tests: citation
/// marking, table insert/update, wrapped-range
/// conversion, locked/unreachable generated-list
/// refusals, protected honesty, `.docx` round-trips.
#[cfg(test)]
mod authorities_tests;

/// Batch 28 equations tests: insert (linear, LaTeX,
/// built-in), selection replacement, at-caret
/// replace/display/number/convert, refusal and
/// protected honesty, header/table counting, `.docx`
/// round-trip.
#[cfg(test)]
mod equation_tests;

/// Batch 29 mail merge tests: recipient loading,
/// merge field / address block / greeting line /
/// rule insert, preview and record navigation,
/// refusal and protected honesty, finish to a file,
/// header fields, `.docx` round-trip.
#[cfg(test)]
mod mail_merge_tests;

/// Batch 30 print tests: print state, range /
/// parity / copies, imposition, paper scaling,
/// Print Markup, refusal and protected honesty,
/// and the not-a-save atomic write.
#[cfg(test)]
mod print_tests;

/// Batch 31 fields tests: insert and update, walking,
/// code view, lock honesty, unlink, generated-list
/// and protected refusals, `.docx` round-trip.
#[cfg(test)]
mod fields_tests;

/// Batch 32 forms tests: insert each kind, properties,
/// tick / choose / set date, remove, Design Mode
/// frames, lock and protected refusals, `.docx`
/// round-trip.
#[cfg(test)]
mod forms_tests;

/// Batch 33 navigation/accessibility tests: heading
/// outline jumps and current heading, the engine
/// checker's findings, finding jumps, one-click
/// fixes, stale-row and protected refusals.
#[cfg(test)]
mod navigation_tests;

/// Batch 34 document properties tests: core +
/// custom read, apply (no-op, undo, protected,
/// validation), custom add/update/delete with
/// typed, linked, duplicate, and case honesty,
/// `.docx` round-trip.
#[cfg(test)]
mod properties_tests;

/// Batch 35 statistics tests: whole-document and
/// selection counts, the include-text-boxes
/// preference (text boxes and notes, cache
/// invalidation, no dirty/undo), object-selection
/// scope, CJK counting.
#[cfg(test)]
mod statistics_tests;

/// Batch 36 compare/versions tests: session
/// snapshots (save/list/restore, cap eviction,
/// stale-row and protected refusals, undo) and
/// comparison (tracked changes, settings honesty,
/// untitled-vs-original identity, file refusal).
#[cfg(test)]
mod compare_versions_tests;

/// Batch 37 thesaurus tests: lookup at the caret
/// (quotes, casing, unknown and no-word honesty,
/// selection scope), synonym replacement (exact
/// range, casing, one undo step), stale and
/// not-offered refusals, protected honesty.
#[cfg(test)]
mod thesaurus_tests;

/// Batch 38 themes tests: the engine's built-in
/// list and the document's current name/fonts/
/// accent read without mutating (custom names
/// stand unmatched), apply (one undo step, style
/// fonts and heading accent follow, direct run
/// formatting stands), current-theme no-op, and
/// not-offered / protected refusals.
#[cfg(test)]
mod themes_tests;

/// Batch 39 templates / organizer tests: the
/// attached reference and auto-update flag read
/// without reading the file they name, attach /
/// detach / link as honest no-ops when already
/// standing, update and copy from a real template
/// file (added / replaced / skipped, bases along,
/// one undo step), organizer listing, and rename
/// / delete of custom styles with stale-row,
/// built-in, duplicate, and protected refusals.
#[cfg(test)]
mod templates_tests;

/// Batch 40 building blocks tests: the session
/// and document stores read without mutating
/// (galleries apart, a protected document still
/// listing), save with its selection / name /
/// replace honesty (a document save undoable
/// and kept in the file, a session save
/// neither), and insert / delete with whole-row
/// re-verification, the session shadow refused,
/// duplicates counted, and stale-row /
/// protected refusals.
#[cfg(test)]
mod building_blocks_tests;

/// Batch 41 AutoCorrect tests: the options,
/// entries, and exceptions read without
/// mutating (a protected document still
/// listing), toggles that edit no document,
/// entry add / replace / delete honesty
/// (built-in delete and re-add, a shadowed
/// built-in taken with the user's entry,
/// stale rows, the entry limit), exception
/// add / delete honesty, bad-input refusals
/// that change nothing, protected-document
/// behaviour pinned as the engine classifies
/// it, and typing that actually corrects —
/// and stops when switched off.
#[cfg(test)]
mod autocorrect_tests;

/// Batch 42 preferences tests: the whole
/// engine record round-trips exactly through
/// a temporary file, a simulated restart
/// restores a custom AutoCorrect entry,
/// corrupt / oversized / unreadable files
/// fall back to defaults named and untouched,
/// a failed save is honest and leaves no torn
/// file, hostile saved lists are cleaned,
/// and load/restore book no dirty flag,
/// revision, or undo step.
/// Batch 43 macros tests: the session
/// store read without mutating, preset
/// define and whole-row run / delete
/// honesty, the dangerous-step audit,
/// capacity and protected refusals, undo
/// per step, partway failure, and
/// recording gated by intent.
#[cfg(test)]
mod macros_tests;

/// Batch 44 options tests: the proofing /
/// editing toggles read without mutating
/// (a protected document still listing),
/// each flipping alone with the record
/// beside it standing and no document
/// edit, and each taking effect live —
/// squiggles for the proofing toggles,
/// typing for the editing ones.
/// The custom dictionary is process-
/// global in the engine and wiring a
/// dictionary file clears and reloads
/// the whole list, so every test that
/// wires one — spellcheck (batch 18)
/// and options (batch 49) alike —
/// serializes on this lock; unique
/// nonsense words keep the rest from
/// un-flagging each other's squiggles
/// whatever order the parallel test
/// threads run in.
#[cfg(test)]
static DICTIONARY_WIRE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn dictionary_wire_guard() -> std::sync::MutexGuard<'static, ()> {
    DICTIONARY_WIRE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod options_tests;

#[cfg(test)]
mod preferences_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_view_pages_and_scene() {
        let mut v = DocumentView::sample();
        assert!(v.page_count() >= 1);
        let (w, h) = v.page_size(0);
        assert!(w > 0.0 && h > w);
        let scene = v.scene(0).expect("scene");
        assert!(scene.stats.native_glyph_share() > 0.9);
        assert!(v.scene(9999).is_none());
    }

    #[test]
    fn slot_raster_crops_and_swizzles() {
        let v = DocumentView::sample();
        let (w, h, px) = v
            .slot_raster(
                0,
                Rect {
                    x: 72.0,
                    y: 72.0,
                    w: 100.0,
                    h: 50.0,
                },
                2.0,
            )
            .expect("raster");
        assert_eq!((w, h), (200, 100));
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(
            v.slot_raster(
                0,
                Rect {
                    x: 10000.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0
                },
                1.0
            )
            .is_none()
        );
    }
    #[test]
    fn hit_click_sets_caret_and_drag_selects() {
        let mut v = DocumentView::sample();
        let (pw, _) = v.page_size(0);
        assert!(v.hit(0, pw / 2.0, 150.0, false));
        assert!(!v.has_selection());
        let (page, caret) = v.caret_rect().expect("caret");
        assert_eq!(page, 0);
        assert!(caret.h > 0.0);
        assert!(v.hit(0, pw / 2.0 + 120.0, 220.0, true));
        assert!(v.has_selection());
        assert!(!v.selection_rects().is_empty());
        assert!(!v.hit(9999, 0.0, 0.0, false));
    }

    #[test]
    fn nav_moves_caret_without_revision_bump() {
        let mut v = DocumentView::sample();
        let rev = v.revision();
        v.nav("caret.docStart", false).unwrap();
        let start = v.caret_rect().unwrap().1;
        v.nav("caret.right", false).unwrap();
        v.nav("caret.down", false).unwrap();
        v.nav("caret.end", false).unwrap();
        let end = v.caret_rect().unwrap().1;
        assert!(end.x > start.x || end.y > start.y);
        v.nav("caret.pageDown", true).unwrap();
        assert!(v.has_selection());
        v.nav("caret.home", false).unwrap();
        assert_eq!(v.revision(), rev);
        assert!(!v.dirty());
    }
    #[test]
    fn typing_loop_dirty_revision_and_clipboard() {
        let mut v = DocumentView::sample();
        v.nav("caret.docStart", false).unwrap();
        let rev = v.revision();
        v.insert_text("Hello GPUI ").unwrap();
        assert!(v.dirty());
        assert!(v.revision() > rev);
        assert!(v.paragraph_text().starts_with("Hello GPUI "));
        v.backspace().unwrap();
        assert!(v.paragraph_text().starts_with("Hello GPUI"));
        v.new_paragraph().unwrap();
        v.insert_text("second line").unwrap();
        assert!(v.paragraph_text().starts_with("second line"));
        v.delete_forward().unwrap(); // at paragraph end: joins next paragraph (engine behavior)
        assert!(v.paragraph_text().starts_with("second line"));
        // Plain clipboard round-trip.
        v.nav("caret.home", false).unwrap();
        v.nav("caret.end", true).unwrap();
        let copied = v.copy_plain().unwrap();
        assert!(!copied.is_empty());
        assert!(v.selected_text().starts_with(&copied) || copied.starts_with(&v.selected_text()));
        let cut = v.cut_plain().unwrap();
        assert_eq!(cut, copied);
        v.paste_plain(&cut).unwrap();
        assert!(v.paragraph_text().starts_with(&cut));
        assert!(v.paste_plain("").is_err());
    }

    #[test]
    fn paragraph_range_rect_and_selection_bytes() {
        let mut v = DocumentView::sample();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("abcdef").unwrap();
        assert_eq!(v.paragraph_selection_bytes().1, 6);
        v.set_paragraph_selection_bytes(1, 4);
        assert_eq!(v.selected_text(), "bcd");
        let (page, r) = v.paragraph_range_rect(1, 4).expect("rect");
        assert_eq!(page, 0);
        assert!(r.w > 0.0 && r.h > 0.0);
        assert!(v.paragraph_range_rect(2, 2).is_some());
        // Empty range: geometry at the requested offset (caret is at
        // 6 after insert + selection restore is not assumed).
        let (_, r1) = v.paragraph_range_rect(1, 1).expect("empty rect 1");
        let (_, r4) = v.paragraph_range_rect(4, 4).expect("empty rect 4");
        assert!(r4.x > r1.x, "offset 4 right of offset 1: {r1:?} {r4:?}");
        assert!(r1.h > 0.0);
    }

    #[test]
    fn hit_probe_is_read_only() {
        let mut v = DocumentView::sample();
        let (pw, _) = v.page_size(0);
        assert!(v.hit(0, pw / 2.0, 150.0, false));
        assert!(v.hit(0, pw / 2.0 + 120.0, 220.0, true));
        let sel_before = v.paragraph_selection_bytes();
        let text_before = v.selected_text();
        let hint_before = v.page_hint();
        let caret_before = v.caret_rect();
        // Probe elsewhere, including another page when present.
        let (key, para, off) = v.hit_probe(0, pw / 2.0, 400.0).expect("probe");
        assert!(off <= para.len());
        // The probe identifies its paragraph so the shell can reject
        // offsets outside the caret paragraph.
        assert_ne!(key, v.paragraph_key());
        if v.page_count() > 1 {
            let _ = v.hit_probe(1, pw / 2.0, 150.0);
        }
        assert_eq!(v.paragraph_selection_bytes(), sel_before);
        assert_eq!(v.selected_text(), text_before);
        assert_eq!(v.page_hint(), hint_before);
        assert_eq!(v.caret_rect(), caret_before);
        assert!(v.hit_probe(9999, 0.0, 0.0).is_none());
    }

    #[test]
    fn disabled_undo_redo_are_total_noops() {
        // Dot PR #20 P2: clicking disabled Undo/Redo must not run
        // the engine command, bump revision, or dirty the document.
        let mut v = DocumentView::sample();
        assert!(!v.can_undo() && !v.can_redo() && !v.dirty());
        let rev = v.revision();
        v.undo().unwrap();
        v.redo().unwrap();
        assert_eq!(v.revision(), rev);
        assert!(!v.dirty());

        // Enabled path still works, and redo disables again after use.
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("x").unwrap();
        assert!(v.can_undo() && !v.can_redo());
        let rev = v.revision();
        v.redo().unwrap();
        assert_eq!(v.revision(), rev, "disabled redo stays a no-op");
        v.undo().unwrap();
        assert!(v.can_redo());
        v.redo().unwrap();
        assert!(!v.can_redo());
    }

    #[test]
    fn format_toggle_pending_and_undo_redo() {
        let mut v = DocumentView::sample();
        v.nav("caret.docStart", false).unwrap();
        assert!(!v.can_undo() && !v.can_redo());
        // Pending format at collapsed caret, then typed text inherits.
        v.toggle_bold().unwrap();
        assert!(v.format_state().bold);
        v.insert_text("B").unwrap();
        assert!(v.format_state().bold);
        v.toggle_italic().unwrap();
        v.toggle_underline().unwrap();
        let st = v.format_state();
        assert!(st.italic && st.underline);
        // Undo/redo round-trip.
        assert!(v.can_undo());
        v.undo().unwrap();
        assert!(v.can_redo());
        v.redo().unwrap();
        assert!(v.format_state().underline);
        // Selection toggle on a fresh plain paragraph.
        v.nav("caret.docEnd", false).unwrap();
        v.new_paragraph().unwrap();
        v.insert_text("plain").unwrap();
        v.nav("caret.home", false).unwrap();
        v.nav("caret.end", true).unwrap();
        v.toggle_bold().unwrap();
        assert!(v.format_state().bold);
    }

    #[test]
    fn format_cross_line_toggle_undo_redo() {
        use wordcraft_engine::doc::Document;
        let doc = Document::from_text("alpha line\nbeta line\ngamma line");
        let mut v = DocumentView::from_session(Session::new(doc), "cross-line".into());
        v.select_all().unwrap();
        let selected = v.selected_text();
        assert!(selected.contains("alpha line") && selected.contains("gamma line"));
        assert_eq!(v.format_state(), FormatState::default());

        // B/I/U across every line; selection survives each toggle.
        v.toggle_bold().unwrap();
        v.toggle_italic().unwrap();
        v.toggle_underline().unwrap();
        assert_eq!(
            v.format_state(),
            FormatState {
                bold: true,
                italic: true,
                underline: true
            }
        );
        assert_eq!(v.selected_text(), selected);

        // Toggle bold back off across the same cross-line selection,
        // then undo/redo that exact step.
        v.toggle_bold().unwrap();
        assert!(!v.format_state().bold);
        assert!(v.can_undo() && !v.can_redo());
        v.undo().unwrap();
        assert!(v.format_state().bold, "undo restores cross-line bold");
        assert!(v.can_redo());
        v.redo().unwrap();
        assert!(!v.format_state().bold, "redo removes cross-line bold");
        // Italic/underline were separate steps and stay applied.
        let st = v.format_state();
        assert!(st.italic && st.underline);
        assert_eq!(v.selected_text(), selected);
    }

    #[test]
    fn format_pending_collapsed_caret_all_toggles() {
        use wordcraft_engine::doc::Document;
        let doc = Document::from_text("plain");
        let mut v = DocumentView::from_session(Session::new(doc), "pending".into());
        v.nav("caret.docStart", false).unwrap();
        assert!(!v.has_selection(), "collapsed caret");
        assert_eq!(v.format_state(), FormatState::default());

        // Pending B/I/U at a collapsed caret: no text changes yet,
        // toolbar state reflects pending format.
        v.toggle_bold().unwrap();
        v.toggle_italic().unwrap();
        v.toggle_underline().unwrap();
        assert_eq!(
            v.format_state(),
            FormatState {
                bold: true,
                italic: true,
                underline: true
            }
        );
        assert_eq!(v.paragraph_text(), "plain");

        // Typed text inherits pending format.
        v.insert_text("X").unwrap();
        assert_eq!(v.paragraph_text(), "Xplain");
        assert_eq!(
            v.format_state(),
            FormatState {
                bold: true,
                italic: true,
                underline: true
            }
        );

        // Toggling pending off at the collapsed caret applies to the
        // next typed character only.
        v.toggle_bold().unwrap();
        v.toggle_italic().unwrap();
        v.toggle_underline().unwrap();
        assert_eq!(v.format_state(), FormatState::default());
        v.insert_text("Y").unwrap();
        assert_eq!(v.paragraph_text(), "XYplain");
        assert_eq!(v.format_state(), FormatState::default());
    }

    #[test]
    fn unsupported_detector_cached_per_revision() {
        let mut v = DocumentView::sample();
        // Incremental scan: drive it to completion, then the
        // completed result is stable across calls.
        let mut a = v.unsupported_elements();
        while !a.complete {
            a = v.unsupported_elements();
        }
        assert_eq!(a, v.unsupported_elements());
        for (_, n) in &a.counts {
            assert!(*n > 0);
        }
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("x").unwrap();
        let _ = v.unsupported_elements(); // recomputes after revision bump, no panic
    }

    #[test]
    fn unsupported_detector_true_for_real_image_fixture() {
        use wordcraft_engine::doc::para::{Float, InlineObject};
        use wordcraft_engine::doc::{Document, Path, StoryRef};
        // A real inline image object in the document (the element
        // GPUI cannot paint natively -> hybrid raster slot), not a
        // mocked detector input.
        let mut doc = Document::from_text("before the image\nafter the image");
        let para = doc
            .para_mut(StoryRef::Body, &Path::top(0))
            .expect("first paragraph");
        let at = para.text.len();
        para.insert_object(
            at,
            InlineObject::Image {
                media: "fixture.png".into(),
                w: 72.0,
                h: 72.0,
                alt: "fixture image".into(),
                float: Float::default(),
                crop: [0.0; 4],
                fx: Default::default(),
                ole: None,
            },
            &Default::default(),
        )
        .expect("insert image object");
        let mut v = DocumentView::from_session(Session::new(doc), "image-fixture".into());
        let found = v.unsupported_elements();
        assert!(found.complete, "one-page fixture scans in one call");
        assert!(
            found
                .counts
                .iter()
                .any(|(label, n)| label == "images" && *n >= 1),
            "detector must report the real image, got {found:?}"
        );
    }

    #[test]
    fn unsupported_detector_false_for_clean_text() {
        use wordcraft_engine::doc::Document;
        let doc = Document::from_text("plain clean text\nsecond clean line\nthird clean line");
        let mut v = DocumentView::from_session(Session::new(doc), "clean".into());
        let scan = v.unsupported_elements();
        assert!(scan.complete);
        assert_eq!(
            scan.counts,
            Vec::<(String, usize)>::new(),
            "fully native text document must report no unsupported elements"
        );
        // Still clean after an ordinary edit + revision bump.
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("still clean ").unwrap();
        assert!(v.unsupported_elements().counts.is_empty());
    }

    #[test]
    fn document_ids_unique_and_paragraph_key_stable() {
        let a = DocumentView::sample();
        let b = DocumentView::sample();
        assert_ne!(a.id(), b.id());
        assert_eq!(a.paragraph_key(), a.paragraph_key());
    }
    #[test]
    fn atomic_save_round_trip_and_first_save_backup() {
        let dir = std::env::temp_dir().join(format!("wc-save-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("round.docx");
        let mut v = DocumentView::sample();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("SavedOnce ").unwrap();
        assert!(v.dirty() && v.edits_since_save() > 0);
        v.save_to(&target).unwrap();
        assert!(!v.dirty() && v.edits_since_save() == 0);
        assert_eq!(v.path(), Some(target.as_path()));
        let bytes = std::fs::read(&target).unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04", "ZIP magic");
        // No tmp litter, no .bak on first create.
        assert!(!dir.join("round.docx.bak").exists());
        assert!(
            std::fs::read_dir(&dir).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("wc-tmp"))
        );
        // Reopen: round-trip text survives.
        let mut reopened = DocumentView::open_path(&target).unwrap();
        reopened.nav("caret.docStart", false).unwrap();
        assert!(reopened.paragraph_text().contains("SavedOnce"));
        // First overwrite in a session backs up previous bytes.
        reopened.insert_text("Again ").unwrap();
        reopened.save().unwrap();
        let bak = std::fs::read(dir.join("round.docx.bak")).unwrap();
        assert_eq!(bak, bytes, ".bak holds pre-overwrite file");
        // Second save does not refresh .bak.
        reopened.insert_text("Third ").unwrap();
        reopened.save().unwrap();
        assert_eq!(std::fs::read(dir.join("round.docx.bak")).unwrap(), bytes);
        let mut again = DocumentView::open_path(&target).unwrap();
        again.nav("caret.docStart", false).unwrap();
        assert!(again.paragraph_text().contains("Third"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_rejects_non_docx_and_bad_magic() {
        let mut v = DocumentView::sample();
        assert!(v.save().is_err(), "sample has no path");
        assert!(v.save_to(Path::new("/tmp/x.txt")).is_err());
        assert!(atomic_write_docx(Path::new("/tmp/x.docx"), b"nope", false).is_err());
    }
    #[test]
    fn autosave_policy_matrix() {
        assert!(!autosave_due(false, 99_000, 99_000, 99));
        assert!(!autosave_due(true, 1_999, 99_000, 99), "not idle yet");
        assert!(!autosave_due(true, 2_000, 29_999, 49));
        assert!(autosave_due(true, 2_000, 30_000, 0));
        assert!(autosave_due(true, 2_000, 0, 50));
    }

    #[test]
    fn recovery_round_trip_never_overwrites_original() {
        let dir = std::env::temp_dir().join(format!("wc-recovery-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("doc.docx");
        let mut v = DocumentView::sample();
        v.save_to(&target).unwrap();
        let original_bytes = std::fs::read(&target).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("RecoveredText ").unwrap();
        let recovery = v.autosave_recovery().unwrap();
        assert!(recovery.exists() && recovery != target);
        assert!(v.dirty(), "autosave does not clear dirty");
        assert_eq!(
            std::fs::read(&target).unwrap(),
            original_bytes,
            "original untouched"
        );
        // Simulate crash: drop v, reopen original + recovery offer.
        let recovered = DocumentView::open_recovery(&recovery, Some(&target)).unwrap();
        assert!(recovered.dirty());
        assert_eq!(recovered.path(), Some(target.as_path()));
        let mut check = recovered;
        check.nav("caret.docStart", false).unwrap();
        assert!(check.paragraph_text().contains("RecoveredText"));
        check.clear_recovery();
        assert!(!recovery.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn acceptance_biu_formatting_survives_save_reopen() {
        use wordcraft_engine::doc::Document;
        let dir = std::env::temp_dir().join(format!("wc-biu-accept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("formatted.docx");
        let doc = Document::from_text("alpha line\nbeta line");
        let mut v = DocumentView::from_session(Session::new(doc), "biu".into());
        v.select_all().unwrap();
        v.toggle_bold().unwrap();
        v.toggle_italic().unwrap();
        v.toggle_underline().unwrap();
        v.save_to(&target).unwrap();

        let mut reopened = DocumentView::open_path(&target).unwrap();
        reopened.select_all().unwrap();
        assert_eq!(
            reopened.format_state(),
            FormatState {
                bold: true,
                italic: true,
                underline: true
            },
            "#12 acceptance: B/I/U survive save/reopen"
        );
        assert!(reopened.selected_text().contains("alpha line"));
        assert!(reopened.selected_text().contains("beta line"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn acceptance_unsupported_banner_consistent_save_reopen_no_data_loss() {
        use wordcraft_engine::doc::para::{Float, InlineObject};
        use wordcraft_engine::doc::{Document, Path, StoryRef};
        let dir =
            std::env::temp_dir().join(format!("wc-unsupported-accept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("with-image.docx");
        let mut doc = Document::from_text("before the image\nafter the image");
        // Real media bytes in the store: a dangling media key is
        // dropped on export (verified), which would be data loss.
        let media = doc.add_media(
            vec![
                0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D',
                b'R', 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0a,
                b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0, 1, 0, 0, 5, 0, 1, 0x0d, 0x0a, 0x2d,
                0xb4, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
            ],
            "png",
        );
        let para = doc.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
        let at = para.text.len();
        para.insert_object(
            at,
            InlineObject::Image {
                media,
                w: 72.0,
                h: 72.0,
                alt: "fixture image".into(),
                float: Float::default(),
                crop: [0.0; 4],
                fx: Default::default(),
                ole: None,
            },
            &Default::default(),
        )
        .unwrap();
        let mut v = DocumentView::from_session(Session::new(doc), "unsupported".into());
        let before = v.unsupported_elements();
        assert!(before.counts.iter().any(|(l, n)| l == "images" && *n >= 1));
        v.save_to(&target).unwrap();

        let mut reopened = DocumentView::open_path(&target).unwrap();
        assert_eq!(
            reopened.unsupported_elements(),
            before,
            "#13 acceptance: banner detector consistent after save/reopen"
        );
        reopened.select_all().unwrap();
        let text = reopened.selected_text();
        assert!(text.contains("before the image"), "no data loss: {text:?}");
        assert!(text.contains("after the image"), "no data loss: {text:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn acceptance_atomic_save_failure_leaves_original_untouched() {
        let dir = std::env::temp_dir().join(format!("wc-atomic-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("original.docx");
        let mut v = DocumentView::sample();
        v.save_to(&target).unwrap();
        let original = std::fs::read(&target).unwrap();

        // Force the backup step to fail: .bak path is a directory,
        // so fs::copy errors before the rename can happen.
        std::fs::create_dir(dir.join("original.docx.bak")).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("MustNotLand ").unwrap();
        // Fresh session flag: pretend first save in this session.
        v.backed_up.clear();
        assert!(v.save().is_err(), "backup failure must fail the save");
        assert_eq!(
            std::fs::read(&target).unwrap(),
            original,
            "original file untouched on atomic-save failure"
        );
        assert!(v.dirty(), "failed save keeps dirty state");
        assert!(
            std::fs::read_dir(&dir).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("wc-tmp")),
            "no tmp litter after failure"
        );
        // Bad-magic export also never touches the target.
        assert!(atomic_write_docx(&target, b"not a zip", false).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), original);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_as_backup_per_target_and_recovery_cleanup() {
        // Dot PR #21 P2: backup is per target. Save A (backed
        // up), then Save As onto existing B must still create
        // B.bak, and A's recovery copy is cleaned up.
        let dir = std::env::temp_dir().join(format!("wc-saveas-bak-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.docx");
        let b = dir.join("b.docx");
        let mut seed = DocumentView::sample();
        seed.save_to(&b).unwrap();
        let b_original = std::fs::read(&b).unwrap();

        let mut v = DocumentView::sample();
        v.save_to(&a).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("EditA ").unwrap();
        v.save().unwrap(); // A backed up (first overwrite)
        assert!(dir.join("a.docx.bak").exists());
        v.insert_text("More ").unwrap();
        let recovery_a = v.autosave_recovery().unwrap();
        assert!(recovery_a.exists());

        v.save_to(&b).unwrap();
        assert_eq!(
            std::fs::read(dir.join("b.docx.bak")).unwrap(),
            b_original,
            "Save As onto existing B creates B.bak despite A already backed up"
        );
        assert!(!recovery_a.exists(), "A recovery cleaned up on Save As");
        assert_eq!(v.path(), Some(b.as_path()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn autosave_counter_resets_and_same_revision_skips() {
        // Dot PR #21 P2: 50-edit trigger counts edits since the
        // last successful autosave, and an unchanged revision is
        // never rewritten.
        let dir = std::env::temp_dir().join(format!("wc-autosave-ctr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("doc.docx");
        let mut v = DocumentView::sample();
        v.save_to(&target).unwrap();
        v.nav("caret.docStart", false).unwrap();
        for _ in 0..50 {
            v.insert_text("x").unwrap();
        }
        assert_eq!(v.edits_since_autosave(), 50);
        assert!(autosave_due(true, 2_000, 0, v.edits_since_autosave()));
        let recovery = v.autosave_recovery().unwrap();
        assert_eq!(v.edits_since_autosave(), 0, "counter resets on autosave");
        assert!(
            !autosave_due(true, 2_000, 0, v.edits_since_autosave()),
            "no per-second rewrite after 50-edit autosave"
        );
        // Same revision: file untouched (sentinel survives).
        std::fs::write(&recovery, b"sentinel").unwrap();
        v.autosave_recovery().unwrap();
        assert_eq!(std::fs::read(&recovery).unwrap(), b"sentinel");
        // New edit re-arms.
        v.insert_text("y").unwrap();
        assert_eq!(v.edits_since_autosave(), 1);
        v.autosave_recovery().unwrap();
        assert_ne!(std::fs::read(&recovery).unwrap(), b"sentinel");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_as_onto_recovery_copy_rejected_before_write() {
        // Dot PR #21 round 2 P1: Save As onto A.wc-recovery.docx
        // used to write, then cleanup deleted the just-saved
        // file while dirty=false. Reject before any write; the
        // recovery file stays byte-identical and reopenable.
        let dir = std::env::temp_dir().join(format!("wc-saveas-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.docx");
        let mut v = DocumentView::sample();
        v.save_to(&a).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("RecoverMe ").unwrap();
        let recovery = v.autosave_recovery().unwrap();
        let recovery_bytes = std::fs::read(&recovery).unwrap();

        assert!(v.save_to(&recovery).is_err(), "recovery target rejected");
        assert_eq!(std::fs::read(&recovery).unwrap(), recovery_bytes);
        assert!(v.dirty(), "rejected save keeps dirty state");
        assert_eq!(v.path(), Some(a.as_path()), "path unchanged");
        // The recovery copy still opens with its content.
        let reopened = DocumentView::open_recovery(&recovery, Some(&a)).unwrap();
        assert!(reopened.dirty());
        // Any recovery-named target is rejected, not just ours.
        let other = dir.join("other.wc-session2-recovery.docx");
        assert!(v.save_to(&other).is_err());
        assert!(!other.exists(), "nothing written to rejected target");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_as_preserves_protected_pending_recovery_offer() {
        // Dot PR #21 round 2 P1: opening A with a pending
        // recovery offer, editing, then Save As B deleted the
        // undecided offer for A. Protected copies survive save
        // cleanup; only this session's copies are cleaned.
        let dir = std::env::temp_dir().join(format!("wc-saveas-offer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.docx");
        let b = dir.join("b.docx");
        let mut v = DocumentView::sample();
        v.save_to(&a).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("Offered ").unwrap();
        let offer = v.autosave_recovery().unwrap();
        let offer_bytes = std::fs::read(&offer).unwrap();
        // Shell marks the displayed offer protected, user edits
        // the opened A and saves as B without deciding.
        v.protect_recovery(std::slice::from_ref(&offer));
        v.insert_text("Newer ").unwrap();
        v.save_to(&b).unwrap();
        assert!(b.exists(), "Save As B written");
        assert_eq!(
            std::fs::read(&offer).unwrap(),
            offer_bytes,
            "pending offer for A survives Save As B"
        );
        // Plain save back on A also preserves the offer.
        v.save_to(&a).unwrap();
        assert_eq!(std::fs::read(&offer).unwrap(), offer_bytes);
        // Once decided (protection cleared), cleanup resumes.
        v.protect_recovery(&[]);
        v.clear_recovery();
        assert!(!offer.exists(), "decided recovery cleaned up");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_as_preserves_targets_preexisting_recovery() {
        // Dot PR #21 round 3 P1: B already has an undecided
        // crash recovery; Save As A -> B (and the following
        // plain Save) must not delete it. Only recovery copies
        // this session wrote are cleaned up.
        let dir = std::env::temp_dir().join(format!("wc-saveas-target-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.docx");
        let b = dir.join("b.docx");
        // B exists with its own crashed-edit recovery copy.
        let mut other = DocumentView::sample();
        other.save_to(&b).unwrap();
        let b_recovery = other.recovery_path();
        std::fs::write(&b_recovery, b"B crashed edits").unwrap();

        let mut v = DocumentView::sample();
        v.save_to(&a).unwrap();
        v.nav("caret.docStart", false).unwrap();
        v.insert_text("FromA ").unwrap();
        let a_recovery = v.autosave_recovery().unwrap();
        assert!(a_recovery.exists(), "this session's autosave exists");

        v.save_to(&b).unwrap();
        assert_eq!(
            std::fs::read(&b_recovery).unwrap(),
            b"B crashed edits",
            "target's undecided recovery survives Save As"
        );
        assert!(
            !a_recovery.exists(),
            "this session's own autosave is cleaned up"
        );
        v.insert_text("More ").unwrap();
        v.save().unwrap();
        assert_eq!(
            std::fs::read(&b_recovery).unwrap(),
            b"B crashed edits",
            "target's undecided recovery survives plain Save too"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

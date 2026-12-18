//! Batch 38 tests: themes panel engine (engine
//! `design.themes` / `design.theme`) through the
//! bridge API the shell uses. Read honesty (the
//! engine's list in its order, the document's own
//! current name/fonts/accent, custom names standing
//! unmatched, reading never mutating) and apply
//! honesty (exact offered names only, the current
//! theme an honest no-op, one undo step, style
//! fonts and heading accent following while direct
//! run formatting stands, protected refusals) are
//! all pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b38".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

/// Scene oracle, localized (batch 51, Dot
/// PR #67 P3): glyphs of `glyph_rgb` standing
/// *inside* a fill of `fill_rgb` on page 0 —
/// baseline within the fill's rect, glyph x
/// within its span, at heading size. A bare
/// "some black glyph / some white fill paints"
/// would pass on body text and page paper
/// alone; this pairing cannot.
fn glyphs_on_fill(v: &mut DocumentView, fill_rgb: u32, glyph_rgb: u32) -> bool {
    use crate::page_scene::OpKind;
    let scene = v.scene(0).expect("first page scene");
    let fills: Vec<_> = scene
        .ops
        .iter()
        .filter_map(|op| match &op.kind {
            OpKind::Fill(fill)
                if ((u32::from(fill.color.r) << 16)
                    | (u32::from(fill.color.g) << 8)
                    | u32::from(fill.color.b))
                    == fill_rgb =>
            {
                Some(fill.rect)
            }
            _ => None,
        })
        .collect();
    scene.glyph_runs().any(|run| {
        ((u32::from(run.color.r) << 16) | (u32::from(run.color.g) << 8) | u32::from(run.color.b))
            == glyph_rgb
            && run.size > 14.0
            && run.glyphs.iter().any(|(_, x, baseline)| {
                fills.iter().any(|rect| {
                    *x >= rect.x
                        && *x <= rect.x + rect.w
                        && *baseline >= rect.y
                        && *baseline <= rect.y + rect.h
                })
            })
    })
}

#[test]
fn read_offers_the_engines_themes_without_mutating() {
    let mut v = view("A heading\n\nBody text");
    v.set_paragraph_selection_bytes(2, 2);
    let revision = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    let state = v.themes().unwrap();
    // The engine's built-in list, in its order —
    // never a list reimplemented in the bridge.
    assert_eq!(
        state.themes,
        [
            "Craft",
            "Studio",
            "Gallery",
            "Atelier",
            "Darkroom",
            "Sketchbook"
        ]
    );
    assert_eq!(state.current, "Craft");
    assert_eq!(state.heading_font, "Inter");
    assert_eq!(state.body_font, "Inter");
    assert_eq!(state.accent, Some(0x156082));
    // Reading is pure: no revision, dirty, undo, or
    // selection move.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.paragraph_selection_bytes(), selection);
}

#[test]
fn a_custom_current_name_stands_unmatched() {
    let mut v = view("Body text");
    // An imported/custom theme name, and a variant
    // name, stand exactly as stored: neither is
    // dressed up as a built-in theme it is not.
    for name in ["Office", "Craft (Subtle)", ""] {
        v.session.doc.settings.theme_name = name.into();
        let state = v.themes().unwrap();
        assert_eq!(state.current, name);
        assert!(
            !state.themes.iter().any(|theme| theme == &state.current),
            "no button claims {name:?}: {state:?}"
        );
    }
    // No accent slot recorded: none is invented.
    v.session.doc.settings.theme_colors.clear();
    assert_eq!(v.themes().unwrap().accent, None);
}

#[test]
fn apply_sets_fonts_and_accent_in_one_undo_step() {
    let mut v = view("A heading\n\nBody text");
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert!(v.apply_theme("Studio").unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.current, "Studio");
    assert_eq!(state.heading_font, "Georgia");
    assert_eq!(state.body_font, "Georgia");
    assert_eq!(state.accent, Some(0x8C2F39));
    // The styles follow: heading and body style
    // fonts, and the heading style's accent colour.
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert_eq!(heading.chr.font.as_deref(), Some("Georgia"));
    assert_eq!(
        heading.chr.color,
        Some(wordcraft_engine::doc::props::TextColor::Rgb(
            wordcraft_engine::doc::props::Rgb(0x8C, 0x2F, 0x39)
        ))
    );
    // Normal carries no font of its own: it
    // inherits the document default, which the
    // theme moves to the body font.
    let normal = v.session.doc.styles.get("Normal").unwrap();
    assert_eq!(normal.chr.font, None);
    assert_eq!(
        v.session.doc.styles.default_chr.font.as_deref(),
        Some("Georgia")
    );
    assert!(v.dirty());
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "applying a theme does not move the selection"
    );
    // One undo step restores the theme as it stood.
    v.undo().unwrap();
    let state = v.themes().unwrap();
    assert_eq!(state.current, "Craft");
    assert_eq!(state.heading_font, "Inter");
    assert_eq!(state.accent, Some(0x156082));
    assert!(!v.can_undo(), "one undo step for the apply");
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().current, "Studio");
}

#[test]
fn apply_rewrites_custom_style_fonts_but_not_direct_formatting() {
    let mut v = view("Body text here");
    // A custom style carrying its own font: the
    // engine's theme apply rewrites style fonts,
    // custom styles included — the panel note says
    // so, and this pins that it is true.
    let mut custom = wordcraft_engine::doc::Style {
        id: "MyStyle".into(),
        name: "My Style".into(),
        kind: wordcraft_engine::doc::StyleKind::Paragraph,
        ..Default::default()
    };
    custom.chr.font = Some("Courier New".into());
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .styles
        .push(custom);
    // Direct run formatting on the selection.
    v.set_paragraph_selection_bytes(0, 4);
    v.set_font_family("Courier New").unwrap();
    assert_eq!(v.font_state().family.as_deref(), Some("Courier New"));

    assert!(v.apply_theme("Studio").unwrap());
    let custom = v.session.doc.styles.get("MyStyle").unwrap();
    assert_eq!(
        custom.chr.font.as_deref(),
        Some("Georgia"),
        "custom style fonts follow the theme"
    );
    v.set_paragraph_selection_bytes(0, 4);
    assert_eq!(
        v.font_state().family.as_deref(),
        Some("Courier New"),
        "direct run formatting stands"
    );
}

#[test]
fn applying_the_current_theme_is_an_honest_no_op() {
    let mut v = view("Body text");
    // A style font tweaked since the theme was
    // picked: clicking the current theme must not
    // silently overwrite it, nor dirty the document
    // or add an undo step for no change.
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .get_mut("Normal")
        .unwrap()
        .chr
        .font = Some("Courier New".into());
    let revision = v.content_revision();
    assert!(!v.apply_theme("Craft").unwrap());
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(
        v.session
            .doc
            .styles
            .get("Normal")
            .unwrap()
            .chr
            .font
            .as_deref(),
        Some("Courier New"),
        "the tweak stands"
    );
}

#[test]
fn a_theme_the_panel_does_not_offer_is_refused() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    // Free text, a case variant (the engine alone
    // would accept it — the panel shows exact
    // names, so only exact names apply), an empty
    // name, and a name with padding.
    for name in ["Office", "studio", "STUDIO", "", " Studio"] {
        let err = v.apply_theme(name).unwrap_err();
        assert!(err.contains("nothing changed"), "{name:?}: {err}");
    }
    assert_eq!(v.themes().unwrap().current, "Craft");
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn protected_document_refuses_and_changes_nothing() {
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    // Reading still reads: protection guards
    // editing, not reading.
    assert_eq!(v.themes().unwrap().current, "Craft");
    let revision = v.content_revision();
    let err = v.apply_theme("Studio").unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.themes().unwrap().current, "Craft");
    assert_eq!(v.content_revision(), revision);
    assert!(!v.can_undo());
    v.session.doc.settings.protection = None;
    assert!(v.apply_theme("Studio").unwrap());
    assert_eq!(v.themes().unwrap().current, "Studio");
}

#[test]
fn choices_carry_the_engine_pairs_and_accents() {
    // Batch 50: the Colours/Fonts rows offer
    // the engine table's own pairs and first
    // accents, name for name with its list.
    let mut v = view("Body text");
    let state = v.themes().unwrap();
    let names: Vec<&str> = state.choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, state.themes);
    let studio = &state.choices[1];
    assert_eq!(studio.heading_font, "Georgia");
    assert_eq!(studio.body_font, "Georgia");
    assert_eq!(studio.accent, 0x8C2F39);
    let darkroom = &state.choices[4];
    assert_eq!(darkroom.heading_font, "Futura");
    assert_eq!(darkroom.body_font, "Avenir Next");
    let ids: Vec<&str> = state.style_sets.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "default",
            "basic",
            "lines",
            "shaded",
            "casual",
            "centered",
            "minimalist",
            "title"
        ]
    );
}

#[test]
fn colours_move_accent_alone_and_stand_as_no_op() {
    let mut v = view("A heading\n\nBody text");
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert!(v.apply_theme_colors("Studio").unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.accent, Some(0x8C2F39));
    // Name and fonts stand: Studio colours
    // under the Craft name, stated as both.
    assert_eq!(state.current, "Craft");
    assert_eq!(state.heading_font, "Inter");
    assert_eq!(state.body_font, "Inter");
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().chr.color,
        Some(wordcraft_engine::doc::props::TextColor::Rgb(
            wordcraft_engine::doc::props::Rgb(0x8C, 0x2F, 0x39)
        ))
    );
    assert_eq!(v.paragraph_selection_bytes(), selection);
    // One undo step; redo reapplies.
    v.undo().unwrap();
    assert_eq!(v.themes().unwrap().accent, Some(0x156082));
    assert!(!v.can_undo(), "one undo step for the colours");
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().accent, Some(0x8C2F39));

    // The standing colours whole: an honest
    // no-op — no revision, dirty, or undo move
    // beyond what already stands.
    let revision = v.content_revision();
    assert!(!v.apply_theme_colors("Studio").unwrap());
    assert_eq!(v.content_revision(), revision);
}

#[test]
fn fonts_move_pair_alone_and_stand_as_no_op() {
    let mut v = view("A heading\n\nBody text");
    assert!(v.apply_theme_fonts("Futura", "Avenir Next").unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.heading_font, "Futura");
    assert_eq!(state.body_font, "Avenir Next");
    assert_eq!(state.current, "Craft", "the theme name stands");
    assert_eq!(state.accent, Some(0x156082), "the accent stands");
    assert_eq!(
        v.session
            .doc
            .styles
            .get("Heading1")
            .unwrap()
            .chr
            .font
            .as_deref(),
        Some("Futura")
    );
    assert_eq!(
        v.session.doc.styles.default_chr.font.as_deref(),
        Some("Avenir Next")
    );
    v.undo().unwrap();
    assert_eq!(v.themes().unwrap().heading_font, "Inter");
    assert!(!v.can_undo(), "one undo step for the fonts");
    v.redo().unwrap();

    let revision = v.content_revision();
    assert!(!v.apply_theme_fonts("Futura", "Avenir Next").unwrap());
    assert_eq!(v.content_revision(), revision);
}

#[test]
fn style_sets_mark_headings_and_stand_as_no_op() {
    let mut v = view("A heading\n\nBody text");
    // A custom style stands through every set:
    // the overlay replaces built-in definitions
    // only.
    let mut custom = wordcraft_engine::doc::Style {
        id: "MyStyle".into(),
        name: "My Style".into(),
        kind: wordcraft_engine::doc::StyleKind::Paragraph,
        ..Default::default()
    };
    custom.chr.font = Some("Courier New".into());
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .styles
        .push(custom);

    assert!(v.apply_style_set("centered").unwrap());
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().para.align,
        Some(wordcraft_engine::doc::Align::Center)
    );
    let state = v.themes().unwrap();
    assert_eq!(state.current, "Craft");
    assert_eq!(state.heading_font, "Inter");
    assert_eq!(state.accent, Some(0x156082));

    // The set already carried whole: no-op.
    let revision = v.content_revision();
    assert!(!v.apply_style_set("centered").unwrap());
    assert_eq!(v.content_revision(), revision);

    assert!(v.apply_style_set("casual").unwrap());
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert_eq!(heading.chr.italic, Some(true));
    assert_ne!(
        heading.para.align,
        Some(wordcraft_engine::doc::Align::Center),
        "the previous set's mark is replaced, not stacked"
    );
    assert!(v.apply_style_set("title").unwrap());
    assert_eq!(
        v.session.doc.styles.get("Title").unwrap().chr.size,
        Some(36.0)
    );
    assert!(v.apply_style_set("shaded").unwrap());
    assert!(
        v.session
            .doc
            .styles
            .get("Heading1")
            .unwrap()
            .para
            .shading
            .is_some()
    );
    assert!(v.apply_style_set("default").unwrap());
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert_eq!(heading.chr.italic, None);
    assert_eq!(heading.para.shading, None);
    // The custom style stands; its font
    // follows the standing theme fonts, as
    // the set re-applies them.
    assert_eq!(
        v.session
            .doc
            .styles
            .get("MyStyle")
            .unwrap()
            .chr
            .font
            .as_deref(),
        Some("Inter")
    );
    // Each set was one undo step: five acts
    // (centered, casual, title, shaded,
    // default) undo to the start.
    for _ in 0..5 {
        v.undo().unwrap();
    }
    assert!(!v.can_undo());
}

#[test]
fn design_choices_the_panel_does_not_offer_are_refused() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    for name in ["Office", "studio", "", " Studio"] {
        let err = v.apply_theme_colors(name).unwrap_err();
        assert!(err.contains("nothing changed"), "{name:?}: {err}");
    }
    // A pair never offered together, a swapped
    // pair, and free text all refuse.
    for (heading, body) in [
        ("Georgia", "Inter"),
        ("Avenir Next", "Futura"),
        ("Comic Sans", "Comic Sans"),
        ("", ""),
    ] {
        let err = v.apply_theme_fonts(heading, body).unwrap_err();
        assert!(err.contains("nothing changed"), "{heading:?}: {err}");
    }
    for id in ["Default", "fancy", "", " centered"] {
        let err = v.apply_style_set(id).unwrap_err();
        assert!(err.contains("nothing changed"), "{id:?}: {err}");
    }
    // Spacing likewise (batch 51): the engine
    // reads an unknown value as Default, so a
    // case variant must refuse here, never
    // land as another preset.
    for id in ["Double", "roomy", "", " double"] {
        let err = v.apply_paragraph_spacing(id).unwrap_err();
        assert!(err.contains("nothing changed"), "{id:?}: {err}");
    }
    // A page colour outside the offered
    // palette refuses, however plausible.
    for rgb in [0x12_3ABC, 0x00_0000, 0xFF_0000] {
        let err = v.apply_page_color(Some(rgb)).unwrap_err();
        assert!(err.contains("nothing changed"), "{rgb:06X}: {err}");
    }
    // A watermark text outside the gallery
    // refuses (batch 52), case variant and
    // free text alike.
    for text in ["Draft", "SECRET", "", " DRAFT"] {
        let err = v.apply_watermark(Some(text)).unwrap_err();
        assert!(err.contains("nothing changed"), "{text:?}: {err}");
    }
    // A watermark colour outside the
    // offered palette refuses (batch 54),
    // and layout or colour with no
    // watermark standing refuses rather
    // than recording a blank one.
    for rgb in [0x12_3ABC, 0xFF_0000, 0x00_0000] {
        let err = v.apply_watermark_color(rgb).unwrap_err();
        assert!(err.contains("nothing changed"), "{rgb:06X}: {err}");
    }
    for err in [
        v.apply_watermark_layout(true).unwrap_err(),
        v.apply_watermark_layout(false).unwrap_err(),
        v.apply_watermark_color(0xC0_0000).unwrap_err(),
    ] {
        assert!(err.contains("nothing changed"), "{err}");
        assert!(err.contains("no watermark stands"), "{err}");
    }
    assert_eq!(v.themes().unwrap().watermark, None);
    // A page border style or width outside
    // the offered lists refuses (batch 55):
    // a case variant and a compound line
    // the engine knows alike — the engine
    // alone would read an unknown style as
    // Single and clamp any width.
    for style in ["Dashed", "thinThickSmallGap", "", " dashed", "none"] {
        let err = v.apply_page_border_style(style).unwrap_err();
        assert!(err.contains("nothing changed"), "{style:?}: {err}");
    }
    for eighths in [0, 1, 7, 49, 100] {
        let err = v.apply_page_border_width(eighths).unwrap_err();
        assert!(err.contains("nothing changed"), "{eighths}: {err}");
    }
    // A page border colour outside the
    // offered palette refuses (batch 57),
    // however plausible — the engine
    // alone would record any RRGGBB.
    for rgb in [0x12_3ABC, 0xFF_FFFF, 0x100_0000] {
        let err = v.apply_page_border_color(Some(rgb)).unwrap_err();
        assert!(err.contains("nothing changed"), "{rgb:06X}: {err}");
        let err = v.apply_page_border_color_section(Some(rgb)).unwrap_err();
        assert!(err.contains("nothing changed"), "{rgb:06X}: {err}");
    }
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::None);
    assert_eq!(v.themes().unwrap().border_standing, None);
    // A font-size step outside the offered
    // steps refuses (batch 53), zero and
    // larger steps alike — the engine would
    // take them, the panel never showed
    // them.
    for delta in [0, 3, -3, 100] {
        let err = v.apply_font_scale(delta).unwrap_err();
        assert!(err.contains("nothing changed"), "{delta}: {err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.themes().unwrap().current, "Craft");
}

#[test]
fn protected_document_refuses_design_acts() {
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    for err in [
        v.apply_theme_colors("Studio").unwrap_err(),
        v.apply_theme_fonts("Georgia", "Georgia").unwrap_err(),
        v.apply_style_set("centered").unwrap_err(),
        v.apply_paragraph_spacing("double").unwrap_err(),
        v.apply_page_color(Some(0xFF_F2CC)).unwrap_err(),
        v.apply_page_color(None).unwrap_err(),
        v.apply_page_borders(true).unwrap_err(),
        v.apply_page_borders(false).unwrap_err(),
        v.apply_page_border_style("dashed").unwrap_err(),
        v.apply_page_border_width(24).unwrap_err(),
        v.apply_page_border_color(Some(0xC0_0000)).unwrap_err(),
        v.apply_page_border_color(None).unwrap_err(),
        v.apply_page_border_side("top").unwrap_err(),
        v.apply_page_borders_section(true).unwrap_err(),
        v.apply_page_borders_section(false).unwrap_err(),
        v.apply_page_border_side_section("top").unwrap_err(),
        v.apply_page_border_style_section("dashed").unwrap_err(),
        v.apply_page_border_width_section(24).unwrap_err(),
        v.apply_page_border_color_section(Some(0xC0_0000))
            .unwrap_err(),
        v.apply_page_border_color_section(None).unwrap_err(),
        v.apply_watermark(Some("DRAFT")).unwrap_err(),
        v.apply_watermark(None).unwrap_err(),
        v.apply_font_scale(2).unwrap_err(),
        v.apply_font_scale(-1).unwrap_err(),
    ] {
        assert!(err.contains("protected"), "{err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert!(!v.can_undo());
    assert_eq!(v.themes().unwrap().accent, Some(0x156082));
    v.session.doc.settings.protection = None;
    assert!(v.apply_theme_colors("Studio").unwrap());
}

#[test]
fn shaded_heading_stays_readable_across_design_acts() {
    // Batch 50 (Dot PR #67 P2): Shaded shades
    // Heading 1 in the accent; the text stands
    // white on that fill in the rendered scene,
    // across colours and theme re-applies, and
    // Undo restores the previous appearance.
    let mut v = view("A heading\n\nBody text");
    v.set_paragraph_selection_bytes(0, 0);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    let heading = |v: &DocumentView| {
        let st = v.session.doc.styles.get("Heading1").unwrap();
        (st.para.shading, st.chr.color)
    };
    let white = Some(wordcraft_engine::doc::props::TextColor::Rgb(
        wordcraft_engine::doc::props::Rgb::WHITE,
    ));
    let craft = wordcraft_engine::doc::props::Rgb(0x15, 0x60, 0x82);
    let studio = wordcraft_engine::doc::props::Rgb(0x8C, 0x2F, 0x39);

    assert!(v.apply_style_set("shaded").unwrap());
    assert_eq!(heading(&v), (Some(craft), white));
    // The rendered scene, localized (batch 51,
    // Dot PR #67 P3): white heading glyphs
    // stand inside the accent fill — and no
    // black heading glyphs stand on it, though
    // black body glyphs paint elsewhere.
    assert!(
        glyphs_on_fill(&mut v, 0x156082, 0xFF_FFFF),
        "white heading glyphs on the accent fill"
    );
    assert!(
        !glyphs_on_fill(&mut v, 0x156082, 0x00_0000),
        "no black heading glyphs on the accent fill"
    );

    // Re-applying Shaded whole is a no-op.
    let revision = v.content_revision();
    assert!(!v.apply_style_set("shaded").unwrap());
    assert_eq!(v.content_revision(), revision);
    assert_eq!(heading(&v), (Some(craft), white));

    // Colours while shaded: shading follows the
    // new accent, text stays white; Undo
    // restores the Craft shading whole.
    assert!(v.apply_theme_colors("Studio").unwrap());
    assert_eq!(heading(&v), (Some(studio), white));
    v.undo().unwrap();
    assert_eq!(heading(&v), (Some(craft), white));
    v.redo().unwrap();
    assert_eq!(heading(&v), (Some(studio), white));

    // A whole theme while shaded likewise.
    assert!(v.apply_theme("Gallery").unwrap());
    let gallery = wordcraft_engine::doc::props::Rgb(0x22, 0x22, 0x22);
    assert_eq!(heading(&v), (Some(gallery), white));

    // A set that clears the shading clears the
    // correction: text takes the accent on no
    // fill, readable as an ordinary heading.
    assert!(v.apply_style_set("default").unwrap());
    assert_eq!(
        heading(&v),
        (
            None,
            Some(wordcraft_engine::doc::props::TextColor::Rgb(gallery))
        )
    );
}

#[test]
fn default_set_clears_lines_and_centered_marks() {
    // Batch 50 (Dot PR #67 P3): Default after
    // Lines/Centered leaves neither the bottom
    // border nor the alignment standing.
    let mut v = view("A heading\n\nBody text");
    assert!(v.apply_style_set("lines").unwrap());
    assert!(
        v.session
            .doc
            .styles
            .get("Heading1")
            .unwrap()
            .para
            .borders
            .as_ref()
            .is_some_and(|b| b.bottom.is_some())
    );
    assert!(v.apply_style_set("default").unwrap());
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert!(
        !heading
            .para
            .borders
            .as_ref()
            .is_some_and(|b| b.bottom.is_some()),
        "Lines border cleared"
    );
    assert!(v.apply_style_set("centered").unwrap());
    assert!(v.apply_style_set("default").unwrap());
    assert_ne!(
        v.session.doc.styles.get("Heading1").unwrap().para.align,
        Some(wordcraft_engine::doc::Align::Center),
        "Centered alignment cleared"
    );
}

#[test]
fn shaded_no_op_preserves_history_and_white_accent_reads() {
    // Batch 50 (Dot PR #67 P2s): a final no-op
    // restores undo/redo/dirty whole — no
    // visually empty undo step, redo survives —
    // and a white imported accent takes black
    // shaded text, never white on white.
    let mut v = view("A heading\n\nBody text");
    v.set_paragraph_selection_bytes(0, 0);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    assert!(v.apply_style_set("shaded").unwrap());
    assert!(v.apply_theme_colors("Studio").unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "Studio colours redo stands");
    let dirty = v.dirty();
    // Re-applying Shaded and the standing
    // accent while shaded are both no-ops.
    assert!(!v.apply_style_set("shaded").unwrap());
    assert!(v.can_redo(), "no-op shaded keeps redo");
    assert_eq!(v.dirty(), dirty, "no-op shaded keeps dirty");
    assert!(!v.apply_theme_colors("Craft").unwrap());
    assert!(v.can_redo(), "standing accent keeps redo");
    assert_eq!(v.dirty(), dirty);
    // Redo still reapplies the Studio shading;
    // the next Undo is that act, not an empty
    // step the no-ops left behind.
    v.redo().unwrap();
    let studio = wordcraft_engine::doc::props::Rgb(0x8C, 0x2F, 0x39);
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().para.shading,
        Some(studio)
    );
    v.undo().unwrap();
    let craft = wordcraft_engine::doc::props::Rgb(0x15, 0x60, 0x82);
    assert_eq!(
        v.session.doc.styles.get("Heading1").unwrap().para.shading,
        Some(craft),
        "undo lands on the colours act, no empty step"
    );

    // A white imported accent: shaded text is
    // black in the style and in the scene.
    let mut v = view("A heading\n\nBody text");
    v.set_paragraph_selection_bytes(0, 0);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    if let Some(slot) = v.session.doc.settings.theme_colors.get_mut(4) {
        *slot = wordcraft_engine::doc::props::Rgb::WHITE;
    }
    assert!(v.apply_style_set("shaded").unwrap());
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert_eq!(
        heading.para.shading,
        Some(wordcraft_engine::doc::props::Rgb::WHITE)
    );
    assert_eq!(
        heading.chr.color,
        Some(wordcraft_engine::doc::props::TextColor::Rgb(
            wordcraft_engine::doc::props::Rgb(0, 0, 0)
        )),
        "black text on white shading"
    );
    // Localized (batch 51, Dot PR #67 P3):
    // black heading glyphs inside the white
    // shading fill — body glyphs are black too
    // but stand outside it, and no white
    // heading glyph stands on the white fill.
    assert!(
        glyphs_on_fill(&mut v, 0xFF_FFFF, 0x00_0000),
        "black heading glyphs on the white shading"
    );
    assert!(
        !glyphs_on_fill(&mut v, 0xFF_FFFF, 0xFF_FFFF),
        "no white-on-white heading glyphs"
    );
    // Colours to a dark accent while shaded:
    // shading follows, foreground flips white;
    // Undo restores white shading, black text.
    assert!(v.apply_theme_colors("Craft").unwrap());
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert_eq!(heading.para.shading, Some(craft));
    assert_eq!(
        heading.chr.color,
        Some(wordcraft_engine::doc::props::TextColor::Rgb(
            wordcraft_engine::doc::props::Rgb::WHITE
        ))
    );
    v.undo().unwrap();
    let heading = v.session.doc.styles.get("Heading1").unwrap();
    assert_eq!(
        heading.para.shading,
        Some(wordcraft_engine::doc::props::Rgb::WHITE)
    );
    assert_eq!(
        heading.chr.color,
        Some(wordcraft_engine::doc::props::TextColor::Rgb(
            wordcraft_engine::doc::props::Rgb(0, 0, 0)
        ))
    );
}

#[test]
fn paragraph_spacing_presets_stand_whole_and_move_layout() {
    // Batch 51 (engine `design.paragraphSpacing`):
    // the preset stands whole on the defaults and
    // every built-in paragraph style, a custom
    // style stands unmoved, the laid-out glyphs
    // actually spread, and the standing preset is
    // an honest no-op that keeps redo.
    let mut v = view("Alpha\nBeta");
    let state = v.themes().unwrap();
    assert_eq!(
        state
            .spacing
            .iter()
            .map(|s| (s.id.as_str(), s.label.as_str()))
            .collect::<Vec<_>>(),
        [
            ("default", "Default"),
            ("none", "No Paragraph Space"),
            ("compact", "Compact"),
            ("tight", "Tight"),
            ("open", "Open"),
            ("relaxed", "Relaxed"),
            ("double", "Double"),
        ]
    );
    // A custom paragraph style with its own
    // spacing: the command never moves it.
    let custom = wordcraft_engine::doc::Style {
        id: "MyStyle".into(),
        name: "My Style".into(),
        kind: wordcraft_engine::doc::StyleKind::Paragraph,
        para: wordcraft_engine::doc::props::ParaProps {
            space_after: Some(24.0),
            ..Default::default()
        },
        ..Default::default()
    };
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .styles
        .push(custom);

    // Baseline gap between the two paragraphs'
    // first lines, from the scene glyphs.
    let gap = |v: &mut DocumentView| {
        let scene = v.scene(0).expect("first page scene");
        let mut baselines: Vec<f32> = scene
            .glyph_runs()
            .flat_map(|run| run.glyphs.iter().map(|(_, _, y)| *y))
            .collect();
        baselines.sort_by(f32::total_cmp);
        baselines.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        assert!(baselines.len() >= 2, "two lines laid out: {baselines:?}");
        baselines[1] - baselines[0]
    };

    assert!(v.apply_paragraph_spacing("none").unwrap());
    assert_eq!(
        v.themes().unwrap().spacing_standing.as_deref(),
        Some("none")
    );
    let tight_gap = gap(&mut v);
    assert!(v.apply_paragraph_spacing("double").unwrap());
    assert_eq!(
        v.themes().unwrap().spacing_standing.as_deref(),
        Some("double")
    );
    let double_gap = gap(&mut v);
    assert!(
        double_gap > tight_gap + 8.0,
        "double spacing spreads the layout: {tight_gap} -> {double_gap}"
    );
    // The styles carry the preset; the custom
    // style and the theme stand.
    let normal = v.session.doc.styles.get("Normal").unwrap();
    assert_eq!(
        normal.para.line_spacing,
        Some(wordcraft_engine::doc::props::LineSpacing::Multiple(2.0))
    );
    assert_eq!(
        v.session
            .doc
            .styles
            .get("MyStyle")
            .unwrap()
            .para
            .space_after,
        Some(24.0),
        "custom style spacing unmoved"
    );
    let state = v.themes().unwrap();
    assert_eq!(state.current, "Craft");
    assert_eq!(state.accent, Some(0x156082));

    // Standing whole is a no-op keeping redo:
    // undo to No Paragraph Space, re-apply it,
    // redo still reapplies Double.
    v.undo().unwrap();
    assert_eq!(
        v.themes().unwrap().spacing_standing.as_deref(),
        Some("none")
    );
    let revision = v.content_revision();
    assert!(!v.apply_paragraph_spacing("none").unwrap());
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "no-op spacing keeps redo");
    v.redo().unwrap();
    assert_eq!(
        v.themes().unwrap().spacing_standing.as_deref(),
        Some("double")
    );

    // One built-in style tweaked away: no
    // preset stands whole, none is claimed.
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .get_mut("Normal")
        .unwrap()
        .para
        .space_after = Some(3.0);
    assert_eq!(v.themes().unwrap().spacing_standing, None);
}

#[test]
fn page_color_paints_over_the_screen_tint_and_clears_a_picture() {
    // Batch 51 (engine `design.pageColor`): the
    // document colour is the paper the shell
    // paints, over the screen tint; No Color
    // hands the paper back to the tint; an
    // imported colour outside the palette
    // stands unmatched; a page picture is
    // stated and cleared by the act, never
    // silently.
    let mut v = view("Body text");
    let state = v.themes().unwrap();
    assert_eq!(state.page_color, None);
    assert!(!state.page_picture);
    assert_eq!(
        state
            .page_colors
            .iter()
            .map(|c| (c.name.as_str(), c.rgb))
            .collect::<Vec<_>>(),
        [
            ("White", 0xFF_FFFF),
            ("Pale yellow", 0xFF_F2CC),
            ("Pale green", 0xE2_EFDA),
            ("Pale blue", 0xDE_EAF6),
            ("Pale pink", 0xFC_E4EC),
            ("Light gray", 0xF2_F2F2),
        ]
    );
    assert_eq!(v.paper_rgb(), 0xFF_FFFF);
    v.set_paper_choice(PaperChoice::Cream).unwrap();
    assert_eq!(v.paper_rgb(), 0xFA_F0DC, "screen tint with no page colour");

    assert!(v.apply_page_color(Some(0xFF_F2CC)).unwrap());
    assert_eq!(v.themes().unwrap().page_color, Some(0xFF_F2CC));
    assert_eq!(
        v.paper_rgb(),
        0xFF_F2CC,
        "document page colour paints over the tint"
    );
    // Standing colour whole: no-op.
    let revision = v.content_revision();
    assert!(!v.apply_page_color(Some(0xFF_F2CC)).unwrap());
    assert_eq!(v.content_revision(), revision);

    assert!(v.apply_page_color(None).unwrap());
    assert_eq!(v.themes().unwrap().page_color, None);
    assert_eq!(v.paper_rgb(), 0xFA_F0DC, "No Color returns the tint");
    v.undo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xFF_F2CC));
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, None);
    // No Color standing whole (no picture
    // beside it) is a no-op too.
    assert!(!v.apply_page_color(None).unwrap());

    // An imported colour outside the palette
    // stands exactly, matches no button, and
    // still paints.
    v.session.doc.settings.page_color = Some(wordcraft_engine::doc::props::Rgb(0x12, 0x3A, 0xBC));
    let state = v.themes().unwrap();
    assert_eq!(state.page_color, Some(0x12_3ABC));
    assert!(
        !state
            .page_colors
            .iter()
            .any(|c| Some(c.rgb) == state.page_color),
        "imported colour matches no button"
    );
    assert_eq!(v.paper_rgb(), 0x12_3ABC);

    // A standing page picture is stated, and
    // applying a colour clears it in the same
    // undo step.
    v.session.doc.settings.page_picture = Some(wordcraft_engine::doc::PagePicture {
        media: "bg.png".into(),
        fill_type: "frame".into(),
        title: String::new(),
    });
    assert!(v.themes().unwrap().page_picture);
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.page_color, Some(0xDE_EAF6));
    assert!(!state.page_picture, "picture cleared by the act");
    v.undo().unwrap();
    let state = v.themes().unwrap();
    assert_eq!(state.page_color, Some(0x12_3ABC));
    assert!(state.page_picture, "undo restores colour and picture whole");
}

#[test]
fn page_borders_box_draws_on_every_section_and_mixed_stands_honest() {
    // Batch 51 (engine `design.pageBorders`,
    // whole document): the standard box draws
    // as scene lines at 24 pt from the page
    // edge on every section, a partial or
    // imported border stands mixed (never
    // dressed as the box), and either act
    // replaces it whole in one undo step.
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.session.doc.sections().len(), 2);
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::None);
    // No borders standing whole: no-op.
    let revision = v.content_revision();
    assert!(!v.apply_page_borders(false).unwrap());
    assert_eq!(v.content_revision(), revision);

    assert!(v.apply_page_borders(true).unwrap());
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Box);
    assert!(
        v.session
            .doc
            .sections()
            .iter()
            .all(|(_, s)| s.page_borders.is_some()),
        "box on every section, not the caret's alone"
    );
    // The scene draws the box on every
    // section's page (Dot PR #68 P3: the
    // second section's page too, all four
    // sides localized at the 24 pt inset —
    // a box standing in the section record
    // but painting only on page 0 would pass
    // a first-page oracle alone).
    assert!(v.page_count() >= 2, "the break made a second page");
    let border_sides = |v: &mut DocumentView, page: usize| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        // Tolerance 2 pt: a wider border's line
        // centre sits half its width off the
        // 24 pt inset (the mixed 3 pt box), and
        // its ends overshoot by the same.
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                (line.x0 - x).abs() < 2.0
                    && (line.x1 - x).abs() < 2.0
                    && (line.y0.min(line.y1) - 24.0).abs() < 2.0
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < 2.0
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                (line.y0 - y).abs() < 2.0
                    && (line.y1 - y).abs() < 2.0
                    && (line.x0.min(line.x1) - 24.0).abs() < 2.0
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < 2.0
            })
        };
        (
            vertical(24.0),
            vertical(page_w - 24.0),
            horizontal(24.0),
            horizontal(page_h - 24.0),
        )
    };
    assert_eq!(
        border_sides(&mut v, 0),
        (true, true, true, true),
        "box lines draw on the first section's page"
    );
    assert_eq!(
        border_sides(&mut v, 1),
        (true, true, true, true),
        "box lines draw on the second section's page"
    );
    // Standing box whole: no-op keeping redo.
    v.undo().unwrap();
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::None);
    assert!(!v.apply_page_borders(false).unwrap());
    assert!(v.can_redo(), "no-op borders keep redo");
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Box);

    // One section's border widened by hand:
    // mixed, not the standard box.
    let end = v.session.doc.sections()[0].0;
    if let Some(borders) = &mut v.session.doc.section_mut(end).page_borders {
        for side in [
            &mut borders.top,
            &mut borders.left,
            &mut borders.bottom,
            &mut borders.right,
        ]
        .into_iter()
        .flatten()
        {
            side.width = 3.0;
        }
    }
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Mixed);
    // None replaces the mixed border whole;
    // undo restores it as it stood.
    assert!(v.apply_page_borders(false).unwrap());
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::None);
    // None clears the lines on both sections'
    // pages, not the first alone (P3).
    assert_eq!(
        border_sides(&mut v, 0),
        (false, false, false, false),
        "no page border line on page 0 after None"
    );
    assert_eq!(
        border_sides(&mut v, 1),
        (false, false, false, false),
        "no page border line on the second section's page after None"
    );
    // Undo restores the mixed border whole:
    // the lines paint again on both pages,
    // the second section's at the standard
    // width it kept.
    v.undo().unwrap();
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Mixed);
    assert_eq!(
        border_sides(&mut v, 0),
        (true, true, true, true),
        "undo restores the border lines on page 0"
    );
    assert_eq!(
        border_sides(&mut v, 1),
        (true, true, true, true),
        "undo restores the border lines on the second section's page"
    );
    let scene = v.scene(1).expect("second page scene");
    assert!(
        scene
            .lines()
            .any(|line| (line.x0 - 24.0).abs() < 2.0 && (line.width - 1.0).abs() < 0.01),
        "the second section kept its 1 pt border through None and Undo"
    );
    // Redo removes them again, both pages.
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::None);
    assert_eq!(border_sides(&mut v, 1), (false, false, false, false));
}

#[test]
fn design_page_choices_survive_save_and_reopen() {
    // Batch 51 consumer check: spacing, page
    // colour, and page borders are document
    // state, not panel state — they save to
    // .docx and stand whole on reopen.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch51-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("design-page.docx");
    let mut v = view("Alpha\nBeta");
    assert!(v.apply_paragraph_spacing("relaxed").unwrap());
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    assert!(v.apply_page_borders(true).unwrap());
    assert!(v.apply_watermark(Some("DRAFT")).unwrap());
    v.save_to(&path).unwrap();

    let mut reopened = DocumentView::open_path(&path).unwrap();
    let state = reopened.themes().unwrap();
    assert_eq!(state.spacing_standing.as_deref(), Some("relaxed"));
    assert_eq!(state.page_color, Some(0xDE_EAF6));
    assert_eq!(state.page_borders, PageBordersStanding::Box);
    assert_eq!(
        state.watermark.as_ref().map(|wm| wm.text.as_str()),
        Some("DRAFT"),
        "the watermark stands whole on reopen"
    );
    assert_eq!(reopened.paper_rgb(), 0xDE_EAF6);
    let scene = reopened.scene(0).expect("reopened scene");
    assert!(
        matches!(
            scene.ops.first().map(|op| &op.kind),
            Some(crate::page_scene::OpKind::RasterSlot(slot))
                if slot.kind == crate::page_scene::SlotKind::Watermark
        ),
        "the reopened watermark paints under the body"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn watermark_paints_under_the_body_and_stands_honest() {
    // Batch 52 (engine `design.watermark`):
    // the gallery texts stand checked where
    // they stand, a custom text stands
    // unmatched with its whole record, and
    // the consumer is the page — a watermark
    // slot under every other scene op whose
    // raster is the engine's ink alone,
    // transparent elsewhere, never the body
    // text doubled or an opaque rectangle.
    use crate::page_scene::{OpKind, SlotKind};
    let mut v = view("Body text\nMore body");
    let state = v.themes().unwrap();
    assert_eq!(state.watermark, None);
    assert_eq!(
        state.watermarks,
        [
            "DRAFT",
            "CONFIDENTIAL",
            "DO NOT COPY",
            "SAMPLE",
            "ASAP",
            "URGENT"
        ]
    );
    let watermark_slot = |v: &mut DocumentView, page: usize| {
        let scene = v.scene(page).expect("page scene");
        match scene.ops.first().map(|op| &op.kind) {
            Some(OpKind::RasterSlot(slot)) if slot.kind == SlotKind::Watermark => {
                Some(slot.clone())
            }
            _ => None,
        }
    };
    assert!(watermark_slot(&mut v, 0).is_none(), "no watermark, no slot");
    // Remove with none standing: honest no-op.
    let revision = v.content_revision();
    assert!(!v.apply_watermark(None).unwrap());
    assert_eq!(v.content_revision(), revision);

    assert!(v.apply_watermark(Some("DRAFT")).unwrap());
    let state = v.themes().unwrap();
    let standing = state.watermark.expect("watermark stands");
    assert_eq!(standing.text, "DRAFT");
    assert!(
        standing.diagonal,
        "first watermark takes the diagonal default"
    );
    assert_eq!(standing.color, 0xC0_C0C0);
    assert!(standing.semitransparent);
    // The slot stands under everything, its
    // rect on the page around the centre.
    let slot = watermark_slot(&mut v, 0).expect("watermark slot at z-index 0");
    let rect = slot.rect.expect("watermark rect");
    let (page_w, page_h) = v.page_size(0);
    assert!(rect.x >= 0.0 && rect.y >= 0.0);
    assert!(rect.x + rect.w <= page_w + 0.01 && rect.y + rect.h <= page_h + 0.01);
    assert!(
        rect.x < page_w / 2.0
            && rect.x + rect.w > page_w / 2.0
            && rect.y < page_h / 2.0
            && rect.y + rect.h > page_h / 2.0,
        "the diagonal frame covers the page centre: {rect:?}"
    );
    // The slot raster is ink alone: some
    // pixels carry the semitransparent grey,
    // none is opaque, most are transparent,
    // and no body-black rides along.
    let (w, h, px) = v.slot_raster(0, &slot, 1.0).expect("watermark raster");
    assert_eq!(px.len(), (w * h * 4) as usize);
    let pixels: Vec<&[u8]> = px.as_chunks::<4>().0.iter().map(|p| &p[..]).collect();
    let ink: Vec<&&[u8]> = pixels.iter().filter(|p| p[3] > 0).collect();
    assert!(!ink.is_empty(), "watermark ink paints");
    assert!(
        ink.len() * 2 < pixels.len(),
        "most of the slot is transparent: {} of {}",
        ink.len(),
        pixels.len()
    );
    let max_alpha = ink.iter().map(|p| p[3]).max().unwrap();
    assert!(
        max_alpha <= 90,
        "semitransparent ink never opaque: alpha {max_alpha}"
    );
    assert!(
        ink.iter()
            .all(|p| p[0] == p[1] && p[1] == p[2] && p[0] <= p[3]),
        "premultiplied grey ink, no body text doubled"
    );
    // Composited over white paper the
    // strongest ink stands at the engine's
    // 0.35 of #C0C0C0: about 233, never the
    // paper and never solid grey.
    let strongest = ink.iter().max_by_key(|p| p[3]).unwrap();
    let over_white = f32::from(strongest[0]) + (255.0 - f32::from(strongest[3]));
    assert!(
        (225.0..=240.0).contains(&over_white),
        "ink over paper: {over_white}"
    );
    // Fully painted hybrid: the unsupported
    // banner never counts the watermark.
    let scan = v.unsupported_elements();
    assert!(scan.complete && scan.counts.is_empty(), "{scan:?}");

    // Standing text whole: no-op keeping redo.
    v.undo().unwrap();
    assert_eq!(v.themes().unwrap().watermark, None);
    assert!(
        watermark_slot(&mut v, 0).is_none(),
        "undo removes the paint"
    );
    assert!(!v.apply_watermark(None).unwrap());
    assert!(v.can_redo(), "no-op Remove keeps redo");
    v.redo().unwrap();
    assert_eq!(
        v.themes().unwrap().watermark.map(|wm| wm.text),
        Some("DRAFT".into())
    );
    let revision = v.content_revision();
    assert!(!v.apply_watermark(Some("DRAFT")).unwrap());
    assert_eq!(v.content_revision(), revision);

    // An imported custom watermark stands
    // whole and unmatched — horizontal, red,
    // opaque — and paints as it stands.
    v.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "Custom".into(),
        font: "Georgia".into(),
        color: wordcraft_engine::doc::props::Rgb(0xFF, 0x00, 0x00),
        diagonal: false,
        semitransparent: false,
        size: None,
    });
    let state = v.themes().unwrap();
    let standing = state.watermark.clone().expect("custom stands");
    assert_eq!(standing.text, "Custom");
    assert!(!standing.diagonal && !standing.semitransparent);
    assert_eq!(standing.color, 0xFF_0000);
    assert_eq!(standing.font, "Georgia");
    assert!(
        !state.watermarks.contains(&standing.text),
        "custom text matches no button"
    );
    let slot = watermark_slot(&mut v, 0).expect("custom slot");
    let rect = slot.rect.expect("custom rect");
    assert!(
        rect.w > rect.h * 2.0,
        "horizontal frame stands wide, not diagonal: {rect:?}"
    );
    let (_, _, px) = v.slot_raster(0, &slot, 1.0).expect("custom raster");
    assert!(
        px.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 150 && p[2] > p[1] + 50),
        "opaque red ink paints (BGRA red channel)"
    );

    // A gallery text over it sets the text
    // alone: horizontal, red, Georgia, and
    // opaque all stand.
    assert!(v.apply_watermark(Some("CONFIDENTIAL")).unwrap());
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "CONFIDENTIAL");
    assert!(!standing.diagonal && !standing.semitransparent);
    assert_eq!(standing.color, 0xFF_0000);
    assert_eq!(standing.font, "Georgia");
    // Remove, then Undo restores it whole.
    assert!(v.apply_watermark(None).unwrap());
    assert_eq!(v.themes().unwrap().watermark, None);
    assert!(watermark_slot(&mut v, 0).is_none());
    v.undo().unwrap();
    assert_eq!(
        v.themes().unwrap().watermark.map(|wm| wm.text),
        Some("CONFIDENTIAL".into())
    );
    assert!(watermark_slot(&mut v, 0).is_some(), "undo repaints");

    // A blank text stands as stored and
    // paints nothing, as the engine raster
    // paints nothing for it. A fresh view:
    // hand-mutating the standing document
    // would not bump the paint generation,
    // so its cached scene would answer.
    let mut blank = view("Body text");
    blank.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "  ".into(),
        ..Default::default()
    });
    assert_eq!(
        blank.themes().unwrap().watermark.map(|wm| wm.text),
        Some("  ".into())
    );
    assert!(
        watermark_slot(&mut blank, 0).is_none(),
        "blank paints nothing"
    );

    // A near-tone imported watermark paints
    // too (Dot PR #69 P2): opaque #FBFBFB on
    // white paper differs from what stands
    // under it by 4 per channel, and the
    // extraction must recover that ink, not
    // erase the mark the engine raster
    // paints while the row shows it checked.
    let mut near = view("Body text");
    near.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "CONFIDENTIAL".into(),
        font: "Georgia".into(),
        color: wordcraft_engine::doc::props::Rgb(0xFB, 0xFB, 0xFB),
        diagonal: false,
        semitransparent: false,
        size: None,
    });
    let slot = watermark_slot(&mut near, 0).expect("near-tone slot");
    let (_, _, px) = near.slot_raster(0, &slot, 1.0).expect("near-tone raster");
    let pixels: Vec<&[u8; 4]> = px.as_chunks::<4>().0.iter().collect();
    let ink: Vec<&&[u8; 4]> = pixels.iter().filter(|p| p[3] > 0).collect();
    assert!(
        ink.len() > 100,
        "near-tone ink recovered, not erased: {} pixels",
        ink.len()
    );
    assert!(
        ink.iter().any(|p| p[3] > 100),
        "opaque near-tone ink at strength"
    );
    // The strongest ink composited over
    // white paper stands where the engine
    // raster itself paints that pixel, in
    // all three channels (Dot PR #69 P3):
    // a one-channel, off-white-only check
    // would pass ink recovered at the wrong
    // strength or in the wrong colour. The
    // engine pixel is the same slot area
    // rendered whole — body, paper, and
    // watermark — at the strongest ink's
    // own position, where no body glyph
    // stands over it (the alpha recovered
    // at strength). Tolerance 2 per
    // channel: the recovered alpha is
    // solved from a 4-per-channel
    // difference stored in whole bytes, so
    // its rounding, and the premultiplied
    // rounding beside it, composite back
    // within a shade of the engine's own
    // 0.8 of #FBFBFB over white — never
    // back at paper white in any channel.
    let (index, strongest) = pixels
        .iter()
        .enumerate()
        .max_by_key(|(_, p)| p[3])
        .expect("strongest near-tone ink");
    let rect = slot.rect.expect("near-tone rect");
    let options = RenderOptions {
        display: near.display_options(),
        paper: near.session.prefs.paper_color.color(),
        ..RenderOptions::default()
    };
    let engine = render_area(
        &near.session.doc,
        &near.layout.pages[0],
        wordcraft_geom::Rect {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
        },
        1.0,
        &options,
    );
    assert_eq!(
        engine.pixels.len(),
        px.len(),
        "engine render and slot raster cover the same area"
    );
    let engine_px = &engine.pixels.as_chunks::<4>().0[index];
    for channel in 0..3 {
        // Slot ink is premultiplied BGRA;
        // the engine render is premultiplied
        // RGBA over opaque paper, so its
        // channels are the composite itself.
        let composite = f32::from(strongest[2 - channel]) + (255.0 - f32::from(strongest[3]));
        let painted = f32::from(engine_px[channel]);
        assert!(
            painted < 254.0,
            "engine paints near-tone ink off paper white, channel {channel}: {painted}"
        );
        assert!(
            (composite - painted).abs() <= 2.0,
            "near-tone composite matches the engine render, channel \
             {channel}: {composite} vs {painted}"
        );
    }
}

#[test]
fn watermark_layout_and_colour_paint_under_the_body() {
    // Batch 54 (engine `design.watermark`
    // diagonal/colour forms): the standing
    // watermark lays out diagonal or
    // horizontal and takes an offered
    // colour, each act moving that field
    // alone — text, font, and transparency
    // stand — and the consumer is the
    // page: the slot ink's own bounding
    // box turns with the layout and its
    // channels stand in the colour's
    // order, never a row claiming a paint
    // the page does not show.
    use crate::page_scene::{OpKind, SlotKind};
    let mut v = view("Body text\nMore body");
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    let state = v.themes().unwrap();
    assert_eq!(
        state
            .watermark_colors
            .iter()
            .map(|c| (c.name.as_str(), c.rgb))
            .collect::<Vec<_>>(),
        [
            ("Silver", 0xC0_C0C0),
            ("Gray", 0x80_8080),
            ("Blue", 0x2E_75B6),
            ("Red", 0xC0_0000)
        ]
    );
    // The ink as it paints: bounding box
    // of the slot raster's inked pixels
    // and its strongest pixel (premultiplied
    // BGRA), bound to this watermark's own
    // slot under the body.
    let ink = |v: &mut DocumentView| {
        let scene = v.scene(0).expect("page scene");
        let slot = match scene.ops.first().map(|op| &op.kind) {
            Some(OpKind::RasterSlot(slot)) if slot.kind == SlotKind::Watermark => slot.clone(),
            _ => panic!("watermark slot at z-index 0"),
        };
        let (w, h, px) = v.slot_raster(0, &slot, 1.0).expect("watermark raster");
        let pixels: Vec<&[u8; 4]> = px.as_chunks::<4>().0.iter().collect();
        let inked: Vec<(usize, usize, &[u8; 4])> = pixels
            .iter()
            .enumerate()
            .filter(|(_, p)| p[3] > 0)
            .map(|(index, p)| (index % w as usize, index / w as usize, *p))
            .collect();
        assert!(!inked.is_empty(), "watermark ink paints");
        let box_w = inked.iter().map(|(x, ..)| x).max().unwrap()
            - inked.iter().map(|(x, ..)| x).min().unwrap()
            + 1;
        let box_h = inked.iter().map(|(_, y, _)| y).max().unwrap()
            - inked.iter().map(|(_, y, _)| y).min().unwrap()
            + 1;
        let strongest = **inked
            .iter()
            .map(|(_, _, p)| p)
            .max_by_key(|p| p[3])
            .unwrap();
        assert_eq!(px.len(), (w * h * 4) as usize);
        (box_w, box_h, strongest)
    };

    assert!(v.apply_watermark(Some("DRAFT")).unwrap());
    let (diag_w, diag_h, silver) = ink(&mut v);
    assert!(
        silver[0] == silver[1] && silver[1] == silver[2],
        "default silver ink channels stand equal: {silver:?}"
    );

    // Horizontal: the same text's ink lies
    // wide and level; the record beside
    // the layout stands whole.
    assert!(v.apply_watermark_layout(false).unwrap());
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "DRAFT");
    assert!(!standing.diagonal);
    assert_eq!(standing.color, 0xC0_C0C0);
    assert!(standing.semitransparent);
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "layout does not move the selection"
    );
    let (level_w, level_h, _) = ink(&mut v);
    assert!(
        level_w > level_h * 2,
        "horizontal ink stands wide: {level_w}x{level_h}"
    );
    assert!(
        diag_h > level_h * 2,
        "diagonal ink stood tall beside it: {diag_w}x{diag_h} vs {level_w}x{level_h}"
    );

    // Standing layout whole: a no-op
    // keeping redo, over the redo the
    // layout undo left standing.
    v.undo().unwrap();
    assert!(
        v.themes().unwrap().watermark.expect("stands").diagonal,
        "undo restores the diagonal layout"
    );
    let revision = v.content_revision();
    assert!(!v.apply_watermark_layout(true).unwrap());
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "no-op layout keeps redo");
    v.redo().unwrap();
    assert!(!v.themes().unwrap().watermark.expect("stands").diagonal);

    // Blue: the ink channels stand in
    // blue's own order (BGRA blue over
    // green over red), semitransparent
    // strength standing.
    assert!(v.apply_watermark_color(0x2E_75B6).unwrap());
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.color, 0x2E_75B6);
    assert!(!standing.diagonal, "colour act leaves the layout");
    assert_eq!(standing.text, "DRAFT");
    let (_, _, blue) = ink(&mut v);
    assert!(
        blue[0] > blue[1] && blue[1] > blue[2] && blue[3] <= 90,
        "semitransparent blue ink in channel order: {blue:?}"
    );
    // Standing colour whole: no-op.
    let revision = v.content_revision();
    assert!(!v.apply_watermark_color(0x2E_75B6).unwrap());
    assert_eq!(v.content_revision(), revision);

    // A protected document refuses both
    // acts through the engine guard, the
    // standing record unmoved.
    v.session.doc.settings.protection = Some("readOnly".into());
    for err in [
        v.apply_watermark_layout(true).unwrap_err(),
        v.apply_watermark_color(0xC0_0000).unwrap_err(),
    ] {
        assert!(err.contains("protected"), "{err}");
    }
    v.session.doc.settings.protection = None;
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert!(!standing.diagonal && standing.color == 0x2E_75B6);

    // The layout and colour are document
    // state, not panel state: they save
    // to .docx and stand on reopen,
    // painting as they stood.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch54-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("watermark-layout.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let standing = reopened.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "DRAFT");
    assert!(!standing.diagonal, "horizontal stands on reopen");
    assert_eq!(standing.color, 0x2E_75B6, "blue stands on reopen");
    let (box_w, box_h, blue) = ink(&mut reopened);
    assert!(
        box_w > box_h * 2 && blue[0] > blue[1] && blue[1] > blue[2],
        "reopened ink paints level and blue: {box_w}x{box_h} {blue:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // An imported custom watermark keeps
    // its text, font, and opacity beside
    // either act; a colour outside the
    // palette standing on it matches no
    // offered colour until one is picked.
    let mut custom = view("Body text");
    custom.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "Custom".into(),
        font: "Georgia".into(),
        color: wordcraft_engine::doc::props::Rgb(0x12, 0x3A, 0xBC),
        diagonal: false,
        semitransparent: false,
        size: None,
    });
    let state = custom.themes().unwrap();
    assert!(
        !state.watermark_colors.iter().any(|c| c.rgb == 0x12_3ABC),
        "imported colour matches no button"
    );
    assert!(custom.apply_watermark_layout(true).unwrap());
    assert!(custom.apply_watermark_color(0xC0_0000).unwrap());
    let standing = custom.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "Custom");
    assert_eq!(standing.font, "Georgia");
    assert!(!standing.semitransparent);
    assert!(standing.diagonal && standing.color == 0xC0_0000);
    let (_, _, red) = ink(&mut custom);
    assert!(
        red[2] > red[1] + 50 && red[3] > 150,
        "opaque red ink paints (BGRA red channel): {red:?}"
    );

    // A blank watermark paints nothing,
    // so neither act runs on it — and
    // neither records anything beside it.
    let mut blank = view("Body text");
    blank.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "  ".into(),
        ..Default::default()
    });
    for err in [
        blank.apply_watermark_layout(false).unwrap_err(),
        blank.apply_watermark_color(0xC0_0000).unwrap_err(),
    ] {
        assert!(err.contains("blank"), "{err}");
        assert!(err.contains("nothing changed"), "{err}");
    }
    assert_eq!(
        blank.themes().unwrap().watermark.map(|wm| wm.text),
        Some("  ".into()),
        "blank record stands as stored"
    );
    assert!(!blank.can_undo(), "blank refusals add no undo step");
}

#[test]
fn page_border_style_and_width_paint_on_every_section() {
    // Batch 55 (engine `design.pageBorders`
    // style/width forms, whole document):
    // the standing box takes an offered
    // style or width, each act moving that
    // field alone where the other stands
    // offered — and the consumer is the
    // page: the scene lines at the 24 pt
    // inset stand in the style's stroke at
    // the width, on every section's page,
    // never a row claiming a line the page
    // does not draw.
    use crate::page_scene::LineStroke;
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    let state = v.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::None);
    assert_eq!(state.border_standing, None);
    assert_eq!(
        state
            .border_styles
            .iter()
            .map(|c| (c.id.as_str(), c.label.as_str()))
            .collect::<Vec<_>>(),
        [
            ("single", "Single"),
            ("double", "Double"),
            ("dotted", "Dotted"),
            ("dashed", "Dashed"),
            ("thick", "Thick"),
            ("triple", "Triple"),
            ("dotDash", "Dot-dash"),
            ("wave", "Wave"),
        ]
    );
    assert_eq!(
        state
            .border_widths
            .iter()
            .map(|c| (c.eighths, c.label.as_str()))
            .collect::<Vec<_>>(),
        [
            (2, "0.25 pt"),
            (4, "0.5 pt"),
            (6, "0.75 pt"),
            (8, "1 pt"),
            (12, "1.5 pt"),
            (18, "2.25 pt"),
            (24, "3 pt"),
            (36, "4.5 pt"),
            (48, "6 pt"),
        ]
    );
    // The four sides as they paint on a
    // page: lines at the 24 pt inset, in
    // this stroke at this width — bound to
    // each side's own span, so a box
    // painting one side, or in the old
    // style, cannot pass.
    let sides = |v: &mut DocumentView, page: usize, stroke: LineStroke, width: f32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - 24.0).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - 24.0).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < tol
            })
        };
        (
            vertical(24.0),
            vertical(page_w - 24.0),
            horizontal(24.0),
            horizontal(page_h - 24.0),
        )
    };
    let standing = |v: &mut DocumentView| v.themes().unwrap().border_standing.expect("box stands");

    // A style with no border standing
    // applies the box whole at 1 pt.
    assert!(v.apply_page_border_style("dashed").unwrap());
    let box_ = standing(&mut v);
    assert_eq!(box_.style, "dashed");
    assert_eq!(box_.width, 1.0);
    assert_eq!(box_.color, None);
    assert_eq!(box_.space, 24.0);
    assert!(box_.visible);
    assert_eq!(
        v.themes().unwrap().page_borders,
        PageBordersStanding::Uniform
    );
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "border style does not move the selection"
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::BorderDashed, 1.0),
        (true, true, true, true),
        "dashed box draws on the first section's page"
    );
    assert_eq!(
        sides(&mut v, 1, LineStroke::BorderDashed, 1.0),
        (true, true, true, true),
        "dashed box draws on the second section's page"
    );

    // A width moves alone: the dashed
    // style stands beside 3 pt, and the
    // lines thicken in the same stroke.
    assert!(v.apply_page_border_width(24).unwrap());
    let box_ = standing(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("dashed", 3.0));
    assert_eq!(
        sides(&mut v, 1, LineStroke::BorderDashed, 3.0),
        (true, true, true, true),
        "3 pt dashed lines draw on the second page"
    );

    // A style moves alone: 3 pt stands
    // beside the double line.
    assert!(v.apply_page_border_style("double").unwrap());
    let box_ = standing(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("double", 3.0));
    assert_eq!(
        sides(&mut v, 0, LineStroke::Double, 3.0),
        (true, true, true, true),
        "double lines draw at 3 pt"
    );

    // Standing whole is a no-op keeping
    // redo, over the redo the undo left.
    v.undo().unwrap();
    assert_eq!(standing(&mut v).style, "dashed");
    assert!(!v.apply_page_border_style("dashed").unwrap());
    assert!(!v.apply_page_border_width(24).unwrap());
    assert!(v.can_redo(), "standing style and width keep redo");
    v.redo().unwrap();
    assert_eq!(standing(&mut v).style, "double");
    // Undo walks the acts back one field
    // at a time; redo replays them.
    v.undo().unwrap();
    v.undo().unwrap();
    let box_ = standing(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("dashed", 1.0));
    assert_eq!(
        sides(&mut v, 0, LineStroke::BorderDashed, 1.0),
        (true, true, true, true),
        "undo repaints the 1 pt dashed box"
    );
    v.redo().unwrap();
    assert_eq!(standing(&mut v).width, 3.0);

    // Save/reopen: the styled box is
    // document state, standing whole and
    // painting on reopen.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch55-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-style.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let box_ = standing(&mut reopened);
    assert_eq!((box_.style.as_str(), box_.width), ("dashed", 3.0));
    assert_eq!(box_.space, 24.0);
    assert_eq!(
        sides(&mut reopened, 0, LineStroke::BorderDashed, 3.0),
        (true, true, true, true),
        "the reopened box paints dashed at 3 pt"
    );

    // Thick paints at 1.5 pt however thin
    // it stands recorded (Dot PR #72 P2):
    // laying it over the standing 3 pt
    // keeps 3 pt and paints solid at 3 pt;
    // a width under the floor then refuses
    // with nothing changed, rather than
    // recording a width no page shows.
    assert!(v.apply_page_border_style("thick").unwrap());
    let box_ = standing(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.effective_width),
        ("thick", 3.0, 3.0)
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 3.0),
        (true, true, true, true),
        "thick lines paint solid at the standing width"
    );
    let revision = v.content_revision();
    for eighths in [2, 4, 6, 8] {
        let err = v.apply_page_border_width(eighths).unwrap_err();
        assert!(err.contains("at least 1.5 pt"), "{eighths}: {err}");
        assert!(err.contains("nothing changed"), "{eighths}: {err}");
    }
    assert_eq!(
        v.content_revision(),
        revision,
        "refused widths change nothing"
    );
    assert_eq!(standing(&mut v).width, 3.0);
    // At the floor it stands; below it a
    // style act lays Thick at the floor.
    assert!(v.apply_page_border_width(12).unwrap());
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 1.5),
        (true, true, true, true),
        "thick lines paint at the 1.5 pt floor"
    );
    assert!(v.apply_page_border_style("dashed").unwrap());
    assert!(v.apply_page_border_width(4).unwrap());
    assert_eq!(standing(&mut v).width, 0.5);
    assert!(v.apply_page_border_style("thick").unwrap());
    let box_ = standing(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.effective_width),
        ("thick", 1.5, 1.5),
        "Thick over a thinner width lays at the painted floor"
    );
    assert_eq!(
        sides(&mut v, 1, LineStroke::Solid, 1.5),
        (true, true, true, true),
        "the floored thick box paints 1.5 pt on the second page"
    );
    v.undo().unwrap();
    let box_ = standing(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("dashed", 0.5));
    v.redo().unwrap();
    assert_eq!(standing(&mut v).style, "thick");

    // An imported Thick line recorded
    // under the floor stands with its
    // painted width beside the stored
    // one, and the scene paints the floor.
    let mut thin_thick = view("Body text");
    let end = thin_thick.session.doc.sections()[0].0;
    thin_thick.session.doc.section_mut(end).page_borders = Some(
        wordcraft_engine::doc::props::Borders::box_(wordcraft_engine::doc::props::Border {
            style: wordcraft_engine::doc::props::BorderStyle::Thick,
            width: 0.5,
            color: None,
            space: 24.0,
        }),
    );
    let box_ = standing(&mut thin_thick);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.effective_width),
        ("thick", 0.5, 1.5)
    );
    // Through save/reopen, as an imported
    // document arrives: hand-mutating the
    // standing document would not bump the
    // paint generation, so its cached scene
    // would answer for the old page.
    let thin_path = dir.join("page-border-thin-thick.docx");
    thin_thick.save_to(&thin_path).unwrap();
    let mut thin_reopened = DocumentView::open_path(&thin_path).unwrap();
    let box_ = standing(&mut thin_reopened);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.effective_width),
        ("thick", 0.5, 1.5)
    );
    assert_eq!(
        sides(&mut thin_reopened, 0, LineStroke::Solid, 1.5),
        (true, true, true, true),
        "imported thin Thick paints at the floor, not as recorded"
    );
    assert!(thin_thick.apply_page_border_width(6).is_err());
    // The checked Thick chip re-clicked
    // preserves the imported thin record
    // whole (Dot PR #78 P2); picking the
    // floor width itself lays it at 1.5 pt.
    assert!(!thin_thick.apply_page_border_style("thick").unwrap());
    let box_ = standing(&mut thin_thick);
    assert_eq!((box_.width, box_.effective_width), (0.5, 1.5));
    assert!(thin_thick.apply_page_border_width(12).unwrap());
    let box_ = standing(&mut thin_thick);
    assert_eq!((box_.width, box_.effective_width), (1.5, 1.5));

    // An imported uniform box outside the
    // offered lists stands whole and
    // unmatched — a compound line at
    // 1.3 pt in red, 10 pt from the edge.
    // A style act keeps the recorded
    // colour, lays the box at 24 pt, and
    // takes 1 pt where the standing width
    // is unoffered, as the row states; a
    // width act then keeps the style and
    // colour beside it.
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut imported = view("Body text");
    let end = imported.session.doc.sections()[0].0;
    imported.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 1.3,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 10.0,
    }));
    let state = imported.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::Uniform);
    let box_ = state.border_standing.expect("uniform box stands");
    assert_eq!(box_.style, "thinThickSmallGap");
    assert_eq!(box_.width, 1.3);
    assert_eq!(box_.color, Some(0xC0_0000));
    assert_eq!(box_.space, 10.0);
    assert!(
        !state.border_styles.iter().any(|c| c.id == box_.style),
        "compound style matches no button"
    );
    assert!(imported.apply_page_border_style("dotted").unwrap());
    let box_ = standing(&mut imported);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dotted", 1.0, Some(0xC0_0000), 24.0)
    );
    let scene = imported.scene(0).expect("page scene");
    assert!(
        scene.lines().any(|line| {
            line.stroke == LineStroke::BorderDotted
                && (line.x0 - 24.0).abs() < 2.0
                && line.color.r == 0xC0
                && line.color.g == 0
                && line.color.b == 0
        }),
        "the kept red paints in the dotted line"
    );
    assert!(imported.apply_page_border_width(12).unwrap());
    let box_ = standing(&mut imported);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dotted", 1.5, Some(0xC0_0000))
    );
    // Undo restores the imported box whole.
    imported.undo().unwrap();
    imported.undo().unwrap();
    let box_ = standing(&mut imported);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.space),
        ("thinThickSmallGap", 1.3, 10.0)
    );

    // A recorded line that paints nothing
    // stands uniform and invisible; a
    // style act replaces it whole.
    let mut nil = view("Body text");
    let end = nil.session.doc.sections()[0].0;
    nil.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::None,
        width: 1.0,
        color: None,
        space: 24.0,
    }));
    let state = nil.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::Uniform);
    assert!(!state.border_standing.expect("stands").visible);
    assert!(nil.apply_page_border_style("single").unwrap());
    assert_eq!(nil.themes().unwrap().page_borders, PageBordersStanding::Box);

    // Inner borders beside the box are
    // mixed, never uniform — an act would
    // drop them, so the row must not
    // claim the box stands whole. A width
    // act replaces the mixed record whole
    // in Single, as the row states.
    let mut mixed = view("Body text");
    let end = mixed.session.doc.sections()[0].0;
    let line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 24.0,
    };
    mixed.session.doc.section_mut(end).page_borders = Some(Borders {
        between: Some(line),
        ..Borders::box_(line)
    });
    let state = mixed.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::Mixed);
    assert_eq!(state.border_standing, None);
    assert!(mixed.apply_page_border_width(36).unwrap());
    let box_ = standing(&mut mixed);
    assert_eq!((box_.style.as_str(), box_.width), ("single", 4.5));
}

#[test]
fn thick_sub_floor_widths_stand_disabled_until_the_style_moves() {
    // Batch 56 (Dot PR #72 P3): where a
    // uniform Thick box stands, the widths
    // under its 1.5 pt painted floor stand
    // disabled in the row instead of
    // offered and then refused — the page
    // would still paint 1.5 pt, so picking
    // one could only record a width no
    // page shows. Every other standing
    // leaves them enabled, because there
    // the act paints the thinner width it
    // records: no border or a mixed one
    // takes the box whole in Single, any
    // other uniform style keeps its style.
    // The bridge act still refuses a
    // sub-floor width under Thick, so the
    // disabled button is never the only
    // guard.
    let enabled = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .border_widths
            .iter()
            .map(|c| (c.eighths, c.enabled))
            .collect::<Vec<_>>()
    };
    let all = [
        (2, true),
        (4, true),
        (6, true),
        (8, true),
        (12, true),
        (18, true),
        (24, true),
        (36, true),
        (48, true),
    ];
    let floored = [
        (2, false),
        (4, false),
        (6, false),
        (8, false),
        (12, true),
        (18, true),
        (24, true),
        (36, true),
        (48, true),
    ];
    let standing = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .border_standing
            .expect("uniform box stands")
    };

    // No border, then another style at a
    // thinner width: every width enabled,
    // and the thinner width paints as
    // recorded beside the style.
    let mut v = view("Body text");
    assert_eq!(enabled(&mut v), all, "no border disables nothing");
    assert!(v.apply_page_border_style("dashed").unwrap());
    assert!(v.apply_page_border_width(4).unwrap());
    assert_eq!(enabled(&mut v), all, "dashed at 0.5 pt disables nothing");

    // Laying Thick over it floors at
    // 1.5 pt and disables the four widths
    // under the floor — exactly the ones
    // the act refuses, with nothing
    // changed and redo kept.
    assert!(v.apply_page_border_style("thick").unwrap());
    let box_ = standing(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("thick", 1.5));
    assert_eq!(enabled(&mut v), floored, "Thick disables sub-floor widths");
    let revision = v.content_revision();
    for eighths in [2, 4, 6, 8] {
        let err = v.apply_page_border_width(eighths).unwrap_err();
        assert!(err.contains("at least 1.5 pt"), "{eighths}: {err}");
    }
    assert_eq!(v.content_revision(), revision, "refusals change nothing");
    // At and above the floor the widths
    // stand enabled and take effect.
    assert!(v.apply_page_border_width(24).unwrap());
    assert_eq!(standing(&mut v).width, 3.0);
    assert_eq!(enabled(&mut v), floored, "Thick at 3 pt still floors");

    // Moving the style off Thick
    // re-enables the thinner widths, and
    // one then paints as recorded.
    assert!(v.apply_page_border_style("dashed").unwrap());
    assert_eq!(enabled(&mut v), all, "leaving Thick re-enables");
    assert!(v.apply_page_border_width(4).unwrap());
    let box_ = standing(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("dashed", 0.5));
    // Undo walks the enablement with the
    // standing: back over the width act
    // dashed stands at 3 pt enabled, back
    // over the style act Thick stands
    // floored, redo returns.
    v.undo().unwrap();
    assert_eq!(enabled(&mut v), all);
    v.undo().unwrap();
    assert_eq!(standing(&mut v).style, "thick");
    assert_eq!(enabled(&mut v), floored, "undo to Thick re-disables");
    v.redo().unwrap();
    assert_eq!(enabled(&mut v), all, "redo off Thick re-enables");

    // An imported Thick recorded under
    // the floor stands disabled the same
    // way, though it paints 1.5 pt.
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders};
    let mut thin = view("Body text");
    let end = thin.session.doc.sections()[0].0;
    thin.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Thick,
        width: 0.5,
        color: None,
        space: 24.0,
    }));
    assert_eq!(standing(&mut thin).effective_width, 1.5);
    assert_eq!(enabled(&mut thin), floored, "imported thin Thick floors");

    // A recorded Thick that paints
    // nothing (zero width) disables them
    // too — the width act keeps the Thick
    // style, so a sub-floor pick still
    // could not paint as recorded — while
    // a width at the floor revives it.
    let mut invisible = view("Body text");
    let end = invisible.session.doc.sections()[0].0;
    invisible.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Thick,
        width: 0.0,
        color: None,
        space: 24.0,
    }));
    assert!(!standing(&mut invisible).visible);
    assert_eq!(enabled(&mut invisible), floored, "invisible Thick floors");
    assert!(invisible.apply_page_border_width(4).is_err());
    assert!(invisible.apply_page_border_width(12).unwrap());
    let box_ = standing(&mut invisible);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.visible),
        ("thick", 1.5, true)
    );

    // A mixed record carrying Thick —
    // inner borders beside the box —
    // disables nothing: a width act
    // replaces it whole in Single, so the
    // thinner width paints as recorded.
    let mut mixed = view("Body text");
    let end = mixed.session.doc.sections()[0].0;
    let line = Border {
        style: BorderStyle::Thick,
        width: 3.0,
        color: None,
        space: 24.0,
    };
    mixed.session.doc.section_mut(end).page_borders = Some(Borders {
        between: Some(line),
        ..Borders::box_(line)
    });
    assert_eq!(mixed.themes().unwrap().border_standing, None);
    assert_eq!(enabled(&mut mixed), all, "mixed Thick disables nothing");
    assert!(mixed.apply_page_border_width(4).unwrap());
    let box_ = standing(&mut mixed);
    assert_eq!((box_.style.as_str(), box_.width), ("single", 0.5));
}

#[test]
fn page_border_colour_paints_on_every_section() {
    // Batch 57 (engine `design.pageBorders`
    // colour form, whole document): the
    // standing box takes an offered colour
    // or automatic, the colour alone moving
    // where the style and width stand
    // offered — and the consumer is the
    // page: the scene lines at the 24 pt
    // inset stand in the colour, on every
    // section's page, never a row claiming
    // a colour the page does not draw.
    // Automatic records no colour, distinct
    // from a recorded black painting the
    // same line.
    use crate::page_scene::LineStroke;
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    let state = v.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::None);
    assert_eq!(state.border_standing, None);
    assert_eq!(
        state
            .border_colors
            .iter()
            .map(|c| (c.name.as_str(), c.rgb))
            .collect::<Vec<_>>(),
        [
            ("Black", 0x00_0000),
            ("Gray", 0x80_8080),
            ("Blue", 0x2E_75B6),
            ("Red", 0xC0_0000),
            ("Green", 0x1A_7F37),
            ("Purple", 0x70_30A0),
        ]
    );
    // The four sides as they paint on a
    // page: lines at the 24 pt inset, in
    // this stroke at this width in this
    // colour — bound to each side's own
    // span, so a box painting one side,
    // or in the old colour, cannot pass.
    let sides = |v: &mut DocumentView, page: usize, stroke: LineStroke, width: f32, rgb: u32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let painted = |line: &crate::page_scene::LineSeg| {
            line.stroke == stroke
                && (line.width - width).abs() < 0.01
                && ((u32::from(line.color.r) << 16)
                    | (u32::from(line.color.g) << 8)
                    | u32::from(line.color.b))
                    == rgb
        };
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - 24.0).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - 24.0).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < tol
            })
        };
        (
            vertical(24.0),
            vertical(page_w - 24.0),
            horizontal(24.0),
            horizontal(page_h - 24.0),
        )
    };
    let standing = |v: &mut DocumentView| v.themes().unwrap().border_standing.expect("box stands");

    // A colour with no border standing
    // applies the box whole, Single at
    // 1 pt in the colour.
    assert!(v.apply_page_border_color(Some(0x2E_75B6)).unwrap());
    let box_ = standing(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("single", 1.0, Some(0x2E_75B6), 24.0)
    );
    assert!(box_.visible);
    assert_eq!(
        v.themes().unwrap().page_borders,
        PageBordersStanding::Uniform
    );
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "border colour does not move the selection"
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 1.0, 0x2E_75B6),
        (true, true, true, true),
        "blue box draws on the first section's page"
    );
    assert_eq!(
        sides(&mut v, 1, LineStroke::Solid, 1.0, 0x2E_75B6),
        (true, true, true, true),
        "blue box draws on the second section's page"
    );

    // Style and width acts keep the
    // recorded colour beside them; a
    // colour act then moves alone, the
    // dashed 3 pt standing beside red.
    assert!(v.apply_page_border_style("dashed").unwrap());
    assert!(v.apply_page_border_width(24).unwrap());
    assert_eq!(standing(&mut v).color, Some(0x2E_75B6));
    assert!(v.apply_page_border_color(Some(0xC0_0000)).unwrap());
    let box_ = standing(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, Some(0xC0_0000))
    );
    assert_eq!(
        sides(&mut v, 1, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "red dashed lines draw at 3 pt on the second page"
    );

    // Standing whole is a no-op keeping
    // redo, over the redo the undo left.
    v.undo().unwrap();
    assert_eq!(standing(&mut v).color, Some(0x2E_75B6));
    assert!(!v.apply_page_border_color(Some(0x2E_75B6)).unwrap());
    assert!(v.can_redo(), "standing colour keeps redo");
    v.redo().unwrap();
    assert_eq!(standing(&mut v).color, Some(0xC0_0000));

    // Save/reopen: the coloured box is
    // document state, standing whole and
    // painting on reopen.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch57-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-colour.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let box_ = standing(&mut reopened);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 3.0, Some(0xC0_0000), 24.0)
    );
    assert_eq!(
        sides(&mut reopened, 0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "the reopened box paints red dashed at 3 pt"
    );

    // Automatic clears the recorded
    // colour; the dashed 3 pt stands
    // beside it and paints black. A
    // recorded black paints the same line
    // but stands as its own record —
    // picking it over automatic is a real
    // act, and automatic over it again.
    assert!(v.apply_page_border_color(None).unwrap());
    let box_ = standing(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, None)
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::BorderDashed, 3.0, 0x00_0000),
        (true, true, true, true),
        "automatic paints black"
    );
    assert!(
        !v.apply_page_border_color(None).unwrap(),
        "automatic stands"
    );
    assert!(v.apply_page_border_color(Some(0x00_0000)).unwrap());
    assert_eq!(standing(&mut v).color, Some(0x00_0000));
    assert!(!v.apply_page_border_color(Some(0x00_0000)).unwrap());
    assert!(v.apply_page_border_color(None).unwrap());
    assert_eq!(standing(&mut v).color, None);
    v.undo().unwrap();
    assert_eq!(standing(&mut v).color, Some(0x00_0000));
    v.redo().unwrap();
    assert_eq!(standing(&mut v).color, None);

    // Automatic and recorded black stay
    // distinct records through save and
    // reopen (Dot PR #74 P3): both paint
    // black, so only the reopened record
    // can tell a writer/reader that
    // collapses them from one that keeps
    // automatic automatic.
    let automatic_path = dir.join("page-border-automatic.docx");
    v.save_to(&automatic_path).unwrap();
    let mut automatic = DocumentView::open_path(&automatic_path).unwrap();
    let box_ = standing(&mut automatic);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, None),
        "automatic reopens with no colour recorded"
    );
    assert_eq!(
        sides(&mut automatic, 0, LineStroke::BorderDashed, 3.0, 0x00_0000),
        (true, true, true, true),
        "reopened automatic paints black"
    );
    assert!(v.apply_page_border_color(Some(0x00_0000)).unwrap());
    let black_path = dir.join("page-border-black.docx");
    v.save_to(&black_path).unwrap();
    let mut black = DocumentView::open_path(&black_path).unwrap();
    let box_ = standing(&mut black);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, Some(0x00_0000)),
        "recorded black reopens recorded, not automatic"
    );
    assert_eq!(
        sides(&mut black, 0, LineStroke::BorderDashed, 3.0, 0x00_0000),
        (true, true, true, true),
        "reopened black paints black"
    );
    assert!(v.apply_page_border_color(None).unwrap());
    assert_eq!(standing(&mut v).color, None);

    // A colour the panel does not offer
    // refuses with nothing changed,
    // however plausible — the engine
    // alone would record any RRGGBB.
    let revision = v.content_revision();
    for rgb in [0x12_3ABC, 0xFF_FFFF, 0x100_0000] {
        let err = v.apply_page_border_color(Some(rgb)).unwrap_err();
        assert!(err.contains("not a page border colour"), "{rgb:#x}: {err}");
        assert!(err.contains("nothing changed"), "{rgb:#x}: {err}");
    }
    assert_eq!(
        v.content_revision(),
        revision,
        "refused colours change nothing"
    );
    assert_eq!(standing(&mut v).color, None);

    // An imported uniform box outside the
    // offered lists stands whole and
    // unmatched — a compound line at
    // 1.3 pt in an unoffered colour, 10 pt
    // from the edge. A colour act falls
    // back to Single at 1 pt, lays the
    // box at 24 pt, and paints the picked
    // colour, as the row states; undo
    // restores the imported box whole.
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut imported = view("Body text");
    let end = imported.session.doc.sections()[0].0;
    imported.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 1.3,
        color: Some(Rgb(0x12, 0x3A, 0xBC)),
        space: 10.0,
    }));
    let state = imported.themes().unwrap();
    let box_ = state.border_standing.expect("uniform box stands");
    assert_eq!(box_.color, Some(0x12_3ABC));
    assert!(
        !state
            .border_colors
            .iter()
            .any(|c| Some(c.rgb) == box_.color),
        "unoffered colour matches no button"
    );
    assert!(imported.apply_page_border_color(Some(0x1A_7F37)).unwrap());
    let box_ = standing(&mut imported);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("single", 1.0, Some(0x1A_7F37), 24.0)
    );
    assert_eq!(
        sides(&mut imported, 0, LineStroke::Solid, 1.0, 0x1A_7F37),
        (true, true, true, true),
        "the picked green paints"
    );
    imported.undo().unwrap();
    let box_ = standing(&mut imported);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("thinThickSmallGap", 1.3, Some(0x12_3ABC), 10.0),
        "undo restores the imported box whole"
    );

    // An offered style beside an unoffered
    // width: the colour act keeps the
    // style, falls back to 1 pt alone.
    let mut dashed = view("Body text");
    let end = dashed.session.doc.sections()[0].0;
    dashed.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 1.3,
        color: Some(Rgb(0x2E, 0x75, 0xB6)),
        space: 10.0,
    }));
    assert!(dashed.apply_page_border_color(Some(0xC0_0000)).unwrap());
    let box_ = standing(&mut dashed);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 1.0, Some(0xC0_0000), 24.0)
    );

    // Inner borders beside the box are
    // mixed, never uniform — a colour act
    // replaces the mixed record whole in
    // Single at 1 pt, as the row states.
    let mut mixed = view("Body text");
    let end = mixed.session.doc.sections()[0].0;
    let line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 24.0,
    };
    mixed.session.doc.section_mut(end).page_borders = Some(Borders {
        between: Some(line),
        ..Borders::box_(line)
    });
    assert_eq!(mixed.themes().unwrap().border_standing, None);
    assert!(mixed.apply_page_border_color(Some(0x70_30A0)).unwrap());
    let box_ = standing(&mut mixed);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("single", 1.0, Some(0x70_30A0))
    );

    // A recorded line that paints nothing
    // stands uniform and invisible, its
    // recorded colour checking no button;
    // a colour act replaces it whole with
    // a visible box.
    let mut nil = view("Body text");
    let end = nil.session.doc.sections()[0].0;
    nil.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::None,
        width: 1.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    }));
    let state = nil.themes().unwrap();
    assert!(!state.border_standing.expect("stands").visible);
    assert!(nil.apply_page_border_color(Some(0x2E_75B6)).unwrap());
    let box_ = standing(&mut nil);
    assert_eq!(
        (box_.style.as_str(), box_.color, box_.visible),
        ("single", Some(0x2E_75B6), true)
    );

    // A Thick box recorded under its
    // painted floor: a colour act keeps
    // Thick, lays it at the 1.5 pt floor,
    // and paints the colour at the floor.
    let mut thin_thick = view("Body text");
    let end = thin_thick.session.doc.sections()[0].0;
    thin_thick.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Thick,
        width: 0.5,
        color: None,
        space: 24.0,
    }));
    assert!(thin_thick.apply_page_border_color(Some(0xC0_0000)).unwrap());
    let box_ = standing(&mut thin_thick);
    assert_eq!(
        (
            box_.style.as_str(),
            box_.width,
            box_.effective_width,
            box_.color
        ),
        ("thick", 1.5, 1.5, Some(0xC0_0000))
    );
    assert_eq!(
        sides(&mut thin_thick, 0, LineStroke::Solid, 1.5, 0xC0_0000),
        (true, true, true, true),
        "red thick lines paint at the floor"
    );

    // A protected document refuses a
    // colour and automatic alike, with
    // the standing box unmoved.
    let mut protected = view("Body text");
    assert!(protected.apply_page_border_color(Some(0x2E_75B6)).unwrap());
    protected.session.doc.settings.protection = Some("readOnly".into());
    let revision = protected.content_revision();
    for err in [
        protected
            .apply_page_border_color(Some(0xC0_0000))
            .unwrap_err(),
        protected.apply_page_border_color(None).unwrap_err(),
    ] {
        assert!(err.contains("protected"), "{err}");
    }
    assert_eq!(protected.content_revision(), revision);
    assert_eq!(standing(&mut protected).color, Some(0x2E_75B6));
}

#[test]
fn page_border_sides_paint_on_every_section() {
    // Batch 58 (engine `design.pageBorders`
    // sides form, whole document): each
    // side toggles on every section, the
    // other sides keeping their line —
    // and the consumer is the page: the
    // scene lines at the 24 pt inset
    // stand on exactly the sides that
    // stand, on every section's page,
    // never a checked side the page does
    // not draw or a drawn side no button
    // claims.
    use crate::page_scene::LineStroke;
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The four sides as they paint on a
    // page, in panel order (top, left,
    // bottom, right): lines at the 24 pt
    // inset, in this stroke at this
    // width, bound to each side's own
    // span — a side painting in the old
    // line, or a removed side still
    // painting, cannot pass.
    let paints = |v: &mut DocumentView, page: usize, stroke: LineStroke, width: f32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - 24.0).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - 24.0).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < tol
            })
        };
        (
            horizontal(24.0),
            vertical(24.0),
            horizontal(page_h - 24.0),
            vertical(page_w - 24.0),
        )
    };
    let sides = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .border_sides
            .iter()
            .map(|c| (c.id.clone(), c.standing, c.enabled))
            .collect::<Vec<_>>()
    };
    let standing_sides = |v: &mut DocumentView| {
        sides(v)
            .iter()
            .map(|(_, standing, _)| *standing)
            .collect::<Vec<_>>()
    };

    // No border: the four sides offered
    // in the engine's order, none
    // standing, every toggle enabled.
    let state = v.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::None);
    assert_eq!(
        state
            .border_sides
            .iter()
            .map(|c| (c.id.as_str(), c.label.as_str(), c.standing, c.enabled))
            .collect::<Vec<_>>(),
        [
            ("top", "Top", false, true),
            ("left", "Left", false, true),
            ("bottom", "Bottom", false, true),
            ("right", "Right", false, true),
        ]
    );
    // A side the panel does not offer
    // refuses with nothing changed.
    let revision = v.content_revision();
    for side in ["middle", "Top", "between", ""] {
        let err = v.apply_page_border_side(side).unwrap_err();
        assert!(err.contains("nothing changed"), "{side:?}: {err}");
    }
    assert_eq!(v.content_revision(), revision);

    // A first side takes the standard
    // line, alone, on every section.
    assert!(v.apply_page_border_side("top").unwrap());
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Sides);
    assert_eq!(standing_sides(&mut v), [true, false, false, false]);
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "a side toggle does not move the selection"
    );
    for page in [0, 1] {
        assert_eq!(
            paints(&mut v, page, LineStroke::Solid, 1.0),
            (true, false, false, false),
            "only the top side paints on page {page}"
        );
    }
    // The remaining sides go on in the
    // standing line; the fourth completes
    // the standard box whole.
    for side in ["left", "bottom", "right"] {
        assert!(v.apply_page_border_side(side).unwrap());
    }
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Box);
    assert_eq!(standing_sides(&mut v), [true, true, true, true]);
    assert_eq!(
        paints(&mut v, 1, LineStroke::Solid, 1.0),
        (true, true, true, true),
        "the completed box paints on the second section's page"
    );

    // A styled, coloured box: a side
    // comes off alone, the other three
    // keeping dashed 3 pt red, and goes
    // back on in that line, restoring
    // the box exactly.
    assert!(v.apply_page_border_style("dashed").unwrap());
    assert!(v.apply_page_border_width(24).unwrap());
    assert!(v.apply_page_border_color(Some(0xC0_0000)).unwrap());
    assert!(v.apply_page_border_side("bottom").unwrap());
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Sides);
    assert_eq!(standing_sides(&mut v), [true, true, false, true]);
    assert_eq!(v.themes().unwrap().border_standing, None);
    for page in [0, 1] {
        assert_eq!(
            paints(&mut v, page, LineStroke::BorderDashed, 3.0),
            (true, true, false, true),
            "three dashed sides paint on page {page}, the bottom gone"
        );
        let scene = v.scene(page).expect("page scene");
        assert!(
            scene.lines().any(|line| {
                line.stroke == LineStroke::BorderDashed
                    && line.color.r == 0xC0
                    && line.color.g == 0
                    && line.color.b == 0
            }),
            "the kept sides paint red on page {page}"
        );
    }
    // Save/reopen: the per-side record is
    // document state, standing and
    // painting on reopen.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch58-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-sides.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(
        reopened.themes().unwrap().page_borders,
        PageBordersStanding::Sides
    );
    assert_eq!(standing_sides(&mut reopened), [true, true, false, true]);
    assert_eq!(
        paints(&mut reopened, 0, LineStroke::BorderDashed, 3.0),
        (true, true, false, true),
        "the reopened sides paint dashed at 3 pt, bottom absent"
    );
    assert!(v.apply_page_border_side("bottom").unwrap());
    let box_ = v
        .themes()
        .unwrap()
        .border_standing
        .expect("box stands whole again");
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 3.0, Some(0xC0_0000), 24.0),
        "off and on restores the box exactly"
    );
    // Undo walks the toggles back; redo
    // replays them.
    v.undo().unwrap();
    assert_eq!(standing_sides(&mut v), [true, true, false, true]);
    v.undo().unwrap();
    assert_eq!(standing_sides(&mut v), [true, true, true, true]);
    v.redo().unwrap();
    assert_eq!(standing_sides(&mut v), [true, true, false, true]);
    // A style act over per-side borders
    // replaces them whole, as the row
    // states — never a side silently
    // kept beside a box the panel sold.
    assert!(v.apply_page_border_style("dotted").unwrap());
    let box_ = v
        .themes()
        .unwrap()
        .border_standing
        .expect("box stands whole");
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dotted", 1.0, None)
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::BorderDotted, 1.0),
        (true, true, true, true),
        "the replacing box paints on all four sides"
    );
    // Toggling every side off leaves no
    // page borders at all.
    for side in ["top", "left", "bottom", "right"] {
        assert!(v.apply_page_border_side(side).unwrap());
    }
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::None);
    assert_eq!(standing_sides(&mut v), [false, false, false, false]);
    assert_eq!(
        paints(&mut v, 0, LineStroke::BorderDotted, 1.0),
        (false, false, false, false),
        "no side paints after the last toggle off"
    );

    // Dot PR #75: an imported uniform
    // 12 pt box at a 10 pt inset stands
    // checked as it paints, but every
    // side stands disabled and a toggle
    // refuses with nothing changed — the
    // engine sides form could only
    // rewrite the other sides to 6 pt at
    // 24 pt, and off/on could never
    // restore the imported box. A
    // whole-record act is the way in.
    let mut imported_box = view("Body text");
    let end = imported_box.session.doc.sections()[0].0;
    let imported_line = Border {
        style: BorderStyle::Single,
        width: 12.0,
        color: None,
        space: 10.0,
    };
    imported_box.session.doc.section_mut(end).page_borders = Some(Borders::box_(imported_line));
    assert_eq!(
        imported_box.themes().unwrap().page_borders,
        PageBordersStanding::Uniform
    );
    assert_eq!(standing_sides(&mut imported_box), [true, true, true, true]);
    assert!(
        sides(&mut imported_box)
            .iter()
            .all(|(_, _, enabled)| !enabled),
        "an imported box a toggle cannot preserve disables every side"
    );
    // Seed a redo entry first (Dot PR #75
    // P3): a refusal over an empty redo
    // stack cannot prove it keeps redo, so
    // a page colour goes on and comes back
    // off by undo, leaving its redo
    // standing beside the imported box.
    assert!(imported_box.apply_page_color(Some(0xFF_F2CC)).unwrap());
    imported_box.undo().unwrap();
    assert!(imported_box.can_redo(), "redo seeded before the refusals");
    let revision = imported_box.content_revision();
    for side in ["bottom", "top"] {
        let err = imported_box.apply_page_border_side(side).unwrap_err();
        assert!(err.contains("cannot preserve exactly"), "{side}: {err}");
        assert!(err.contains("nothing changed"), "{side}: {err}");
        assert!(
            imported_box.can_redo(),
            "the {side} refusal keeps the seeded redo"
        );
    }
    assert_eq!(imported_box.content_revision(), revision);
    assert_eq!(
        imported_box.session.doc.sections()[0].1.page_borders,
        Some(Borders::box_(imported_line)),
        "both refused clicks leave the imported box exactly as stored"
    );
    // The seeded redo still reapplies
    // whole after both refusals.
    imported_box.redo().unwrap();
    assert_eq!(imported_box.themes().unwrap().page_color, Some(0xFF_F2CC));
    assert_eq!(
        imported_box.session.doc.sections()[0].1.page_borders,
        Some(Borders::box_(imported_line)),
        "redo reapplies the colour beside the imported box unmoved"
    );
    assert!(imported_box.apply_page_borders(true).unwrap());
    assert!(
        sides(&mut imported_box)
            .iter()
            .all(|(_, _, enabled)| *enabled),
        "the whole-record Box act re-enables the sides"
    );

    // Each way a standing record can
    // fall outside the form the engine
    // sides form carries refuses alone:
    // removing any one guard — width
    // above the clamp, inset off 24 pt,
    // width under the floor, a recorded
    // side that paints nothing beside a
    // standing one, a NaN width — lets
    // its case rewrite a side the toggle
    // does not state.
    let canonical = Border {
        style: BorderStyle::Single,
        width: 1.0,
        color: None,
        space: 24.0,
    };
    for (name, top) in [
        (
            "over-wide",
            Border {
                width: 12.0,
                ..canonical
            },
        ),
        (
            "off-inset",
            Border {
                space: 10.0,
                ..canonical
            },
        ),
        (
            "sub-floor",
            Border {
                width: 0.1,
                ..canonical
            },
        ),
        (
            "nil beside standing",
            Border {
                style: BorderStyle::None,
                ..canonical
            },
        ),
        (
            "NaN width",
            Border {
                width: f32::NAN,
                ..canonical
            },
        ),
    ] {
        let mut v = view("Body text");
        let end = v.session.doc.sections()[0].0;
        let record = Borders {
            top: Some(top),
            left: Some(canonical),
            ..Borders::default()
        };
        v.session.doc.section_mut(end).page_borders = Some(record);
        assert!(
            sides(&mut v).iter().all(|(_, _, enabled)| !enabled),
            "{name}: every side stands disabled"
        );
        let revision = v.content_revision();
        let err = v.apply_page_border_side("bottom").unwrap_err();
        assert!(err.contains("nothing changed"), "{name}: {err}");
        assert_eq!(v.content_revision(), revision, "{name}");
        let after = v.session.doc.sections()[0]
            .1
            .page_borders
            .expect("record stands");
        assert_eq!(after.left, Some(canonical), "{name}: left unmoved");
        assert_eq!(after.bottom, None, "{name}: no side laid");
        assert_eq!(
            after
                .top
                .map(|line| (line.style, line.width.to_bits(), line.space.to_bits())),
            Some((top.style, top.width.to_bits(), top.space.to_bits())),
            "{name}: the incompatible side stands bit for bit"
        );
    }

    // An imported per-side record in the
    // form the command carries stands as
    // stored: differing lines checked
    // where they paint, and a toggle
    // keeps each standing line exactly —
    // style, width, colour, and inset —
    // adding the new side in the first
    // standing line.
    let mut imported = view("Body text");
    let end = imported.session.doc.sections()[0].0;
    let top_line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    };
    let left_line = Border {
        style: BorderStyle::Single,
        width: 1.0,
        color: Some(Rgb(0x2E, 0x75, 0xB6)),
        space: 24.0,
    };
    imported.session.doc.section_mut(end).page_borders = Some(Borders {
        top: Some(top_line),
        left: Some(left_line),
        bottom: None,
        right: None,
        between: None,
        inside_v: None,
    });
    assert_eq!(
        imported.themes().unwrap().page_borders,
        PageBordersStanding::Sides
    );
    assert_eq!(standing_sides(&mut imported), [true, true, false, false]);
    assert!(imported.apply_page_border_side("bottom").unwrap());
    assert_eq!(standing_sides(&mut imported), [true, true, true, false]);
    let record = imported.session.doc.sections()[0]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(record.top, Some(top_line), "the top side stands exact");
    assert_eq!(record.left, Some(left_line), "the left side stands exact");
    assert_eq!(
        record.bottom,
        Some(top_line),
        "the new side takes the standing line"
    );
    assert_eq!(record.right, None);
    assert_eq!(
        paints(&mut imported, 0, LineStroke::BorderDashed, 2.0),
        (true, false, true, false),
        "top and bottom paint dashed at 2 pt"
    );
    assert_eq!(
        paints(&mut imported, 0, LineStroke::Solid, 1.0),
        (false, true, false, false),
        "the left side alone paints solid at 1 pt"
    );
    // Off and on restores the record
    // exactly, and undo walks it back.
    assert!(imported.apply_page_border_side("bottom").unwrap());
    assert!(imported.apply_page_border_side("bottom").unwrap());
    let record = imported.session.doc.sections()[0]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(record.top, Some(top_line));
    assert_eq!(record.left, Some(left_line));
    assert_eq!(record.bottom, Some(top_line));
    imported.undo().unwrap();
    imported.undo().unwrap();
    imported.undo().unwrap();
    let record = imported.session.doc.sections()[0]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(record.top, Some(top_line));
    assert_eq!(record.left, Some(left_line));
    assert_eq!(record.bottom, None);

    // A recorded box that paints nothing,
    // and an empty record, stand with no
    // side checked and every toggle
    // enabled; a first side replaces
    // them with the standard line alone.
    for record in [
        Borders::box_(Border {
            style: BorderStyle::None,
            width: 1.0,
            color: None,
            space: 24.0,
        }),
        Borders::default(),
    ] {
        let mut invisible = view("Body text");
        let end = invisible.session.doc.sections()[0].0;
        invisible.session.doc.section_mut(end).page_borders = Some(record);
        assert_eq!(standing_sides(&mut invisible), [false, false, false, false]);
        assert!(
            sides(&mut invisible).iter().all(|(_, _, enabled)| *enabled),
            "invisible sides stand enabled"
        );
        assert!(invisible.apply_page_border_side("left").unwrap());
        assert_eq!(standing_sides(&mut invisible), [false, true, false, false]);
        assert_eq!(
            paints(&mut invisible, 0, LineStroke::Solid, 1.0),
            (false, true, false, false),
            "only the added side paints"
        );
    }

    // Mixed sections and inner borders
    // disable every side, and the act
    // refuses with nothing changed —
    // never a toggle replacing a record
    // the row does not state.
    let mut mixed = view("Front section.\nBody section.");
    mixed.nav("caret.paraDown", false).unwrap();
    mixed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    assert!(mixed.apply_page_borders(true).unwrap());
    let end = mixed.session.doc.sections()[0].0;
    if let Some(borders) = &mut mixed.session.doc.section_mut(end).page_borders {
        borders.bottom = None;
    }
    assert_eq!(
        mixed.themes().unwrap().page_borders,
        PageBordersStanding::Mixed
    );
    assert!(
        sides(&mut mixed)
            .iter()
            .all(|(_, standing, enabled)| !standing && !enabled),
        "mixed borders check and enable no side"
    );
    // Seed a redo entry first (Dot PR #75
    // P3, as the imported box above): the
    // mixed refusal must keep it standing,
    // and it must still reapply after.
    assert!(mixed.apply_page_color(Some(0xDE_EAF6)).unwrap());
    mixed.undo().unwrap();
    assert!(mixed.can_redo(), "redo seeded before the mixed refusal");
    let revision = mixed.content_revision();
    let err = mixed.apply_page_border_side("top").unwrap_err();
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(mixed.content_revision(), revision);
    assert!(mixed.can_redo(), "the mixed refusal keeps the seeded redo");
    mixed.redo().unwrap();
    assert_eq!(mixed.themes().unwrap().page_color, Some(0xDE_EAF6));
    assert_eq!(
        mixed.themes().unwrap().page_borders,
        PageBordersStanding::Mixed,
        "redo reapplies the colour beside the mixed borders unmoved"
    );
    let mut inner = view("Body text");
    let end = inner.session.doc.sections()[0].0;
    let line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 24.0,
    };
    inner.session.doc.section_mut(end).page_borders = Some(Borders {
        between: Some(line),
        ..Borders::box_(line)
    });
    assert_eq!(
        inner.themes().unwrap().page_borders,
        PageBordersStanding::Mixed
    );
    assert!(sides(&mut inner).iter().all(|(_, _, enabled)| !enabled));
    assert!(inner.apply_page_border_side("top").is_err());

    // A protected document refuses a side
    // toggle with the standing sides
    // unmoved.
    let mut protected = view("Body text");
    assert!(protected.apply_page_border_side("top").unwrap());
    protected.session.doc.settings.protection = Some("readOnly".into());
    let revision = protected.content_revision();
    let err = protected.apply_page_border_side("left").unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(protected.content_revision(), revision);
    assert_eq!(standing_sides(&mut protected), [true, false, false, false]);
}

#[test]
fn page_borders_section_moves_the_caret_section_alone() {
    // Batch 59 (engine `design.pageBorders`
    // with `applyTo: "section"`): Box or
    // None on the caret's section alone,
    // every other section's record standing
    // exactly beside it — the consumer is
    // the page, lines on that section's
    // pages and nowhere else.
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The four sides as they paint on a
    // page, localized at the 24 pt inset
    // (the batch 51 oracle): presence and
    // absence alike, bound to each side's
    // own span.
    let border_sides = |v: &mut DocumentView, page: usize| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                (line.x0 - x).abs() < 2.0
                    && (line.x1 - x).abs() < 2.0
                    && (line.y0.min(line.y1) - 24.0).abs() < 2.0
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < 2.0
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                (line.y0 - y).abs() < 2.0
                    && (line.y1 - y).abs() < 2.0
                    && (line.x0.min(line.x1) - 24.0).abs() < 2.0
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < 2.0
            })
        };
        (
            vertical(24.0),
            vertical(page_w - 24.0),
            horizontal(24.0),
            horizontal(page_h - 24.0),
        )
    };
    let state = v.themes().unwrap();
    assert_eq!(state.page_borders, PageBordersStanding::None);
    assert_eq!(state.section_borders, PageBordersStanding::None);
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (0, 2),
        "the row states the caret's section of the whole"
    );

    // Box on the first section alone: the
    // document stands mixed, the second
    // section's record untouched, lines
    // on the first section's page only.
    assert!(v.apply_page_borders_section(true).unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.section_borders, PageBordersStanding::Box);
    assert_eq!(state.page_borders, PageBordersStanding::Mixed);
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        None,
        "the other section's record stands exactly"
    );
    assert_eq!(
        border_sides(&mut v, 0),
        (true, true, true, true),
        "the box paints on the caret section's page"
    );
    assert_eq!(
        border_sides(&mut v, 1),
        (false, false, false, false),
        "no border line paints on the other section's page"
    );

    // Standing whole on the section is a
    // no-op keeping redo: undo the box,
    // None already stands there, and the
    // redo still reapplies the box.
    v.undo().unwrap();
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::None
    );
    assert!(!v.apply_page_borders_section(false).unwrap());
    assert!(v.can_redo(), "no-op section borders keep redo");
    v.redo().unwrap();
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::Box
    );

    // The caret in the second section:
    // the row names it, its own standing
    // is None beside the first section's
    // box, and Box there completes the
    // whole document.
    v.nav("caret.docEnd", false).unwrap();
    let state = v.themes().unwrap();
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (1, 2)
    );
    assert_eq!(state.section_borders, PageBordersStanding::None);
    assert!(v.apply_page_borders_section(true).unwrap());
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Box);
    assert_eq!(border_sides(&mut v, 1), (true, true, true, true));
    // None on the second section alone
    // takes its lines off; the first
    // section's box stands and paints.
    assert!(v.apply_page_borders_section(false).unwrap());
    assert_eq!(v.themes().unwrap().page_borders, PageBordersStanding::Mixed);
    assert_eq!(border_sides(&mut v, 0), (true, true, true, true));
    assert_eq!(border_sides(&mut v, 1), (false, false, false, false));

    // A uniform imported record on the
    // caret section stands Uniform there
    // — neither button claims it — and a
    // section Box replaces it whole, one
    // undo restoring it exactly, the
    // first section unmoved throughout.
    let dashed_red = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 3.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    });
    let end = v.session.doc.sections()[1].0;
    v.session.doc.section_mut(end).page_borders = Some(dashed_red);
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::Uniform
    );
    let first = v.session.doc.sections()[0].1.page_borders;
    assert!(v.apply_page_borders_section(true).unwrap());
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::Box
    );
    assert_eq!(v.session.doc.sections()[0].1.page_borders, first);
    v.undo().unwrap();
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        Some(dashed_red),
        "undo restores the section's imported record whole"
    );
    assert_eq!(v.session.doc.sections()[0].1.page_borders, first);

    // Save/reopen: the per-section
    // records are document state, standing
    // and painting section by section.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch59-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-section.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(
        reopened.themes().unwrap().page_borders,
        PageBordersStanding::Mixed
    );
    assert_eq!(border_sides(&mut reopened, 0), (true, true, true, true));
    assert_eq!(border_sides(&mut reopened, 1), (true, true, true, true));
    let scene = reopened.scene(1).expect("second page scene");
    assert!(
        scene
            .lines()
            .any(|line| (line.x0 - 24.0).abs() < 2.0 && (line.width - 3.0).abs() < 0.01),
        "the second section's dashed 3 pt border paints on reopen"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // Dot PR #76 P2: a standing section
    // act is a no-op even where another
    // section carries an unchanged
    // non-finite record — the engine's
    // equality would call the last
    // section's NaN width moved and a
    // dispatched no-op would consume the
    // seeded redo as a spurious edit.
    let mut hostile = view("Front section.\nBody section.");
    hostile.nav("caret.paraDown", false).unwrap();
    hostile
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    hostile.nav("caret.docStart", false).unwrap();
    let end = hostile.session.doc.sections()[1].0;
    let nan_record = Borders::box_(Border {
        style: BorderStyle::Single,
        width: f32::NAN,
        color: None,
        space: 24.0,
    });
    hostile.session.doc.section_mut(end).page_borders = Some(nan_record);
    assert!(hostile.apply_page_color(Some(0xFF_F2CC)).unwrap());
    hostile.undo().unwrap();
    assert!(hostile.can_redo(), "redo seeded beside the NaN record");
    let revision = hostile.content_revision();
    assert!(
        !hostile.apply_page_borders_section(false).unwrap(),
        "None already stands on the caret section: a no-op"
    );
    assert_eq!(hostile.content_revision(), revision);
    assert!(hostile.can_redo(), "the no-op keeps the seeded redo");
    let record = hostile.session.doc.sections()[1]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(
        record.top.map(|line| line.width.to_bits()),
        Some(f32::NAN.to_bits()),
        "the other section's NaN record stands bit for bit"
    );
    hostile.redo().unwrap();
    assert_eq!(hostile.themes().unwrap().page_color, Some(0xFF_F2CC));

    // Dot PR #76 P3: a caret in a header
    // the two sections share, on the
    // second section's page, names the
    // second section — never the first
    // section that owns the shared story
    // — and a section act there moves
    // the second section alone.
    let mut headed = view("Front section.\nBody section.");
    headed.nav("caret.paraDown", false).unwrap();
    headed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    headed.nav("caret.docStart", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    headed.insert_text("Shared head").unwrap();
    headed.close_header_footer().unwrap();
    headed.nav("caret.docEnd", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert_eq!(
        headed.header_footer_kind(),
        Some(HeaderFooterKind::Header),
        "the caret stands in the shared header"
    );
    let state = headed.themes().unwrap();
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (1, 2),
        "the row reads the caret page's section, 2 of 2"
    );
    assert!(headed.apply_page_borders_section(true).unwrap());
    assert_eq!(
        headed.session.doc.sections()[0].1.page_borders,
        None,
        "the first section stands unmoved"
    );
    assert!(
        headed.session.doc.sections()[1].1.page_borders.is_some(),
        "the box lands on the second section alone"
    );
    assert_eq!(
        headed.themes().unwrap().section_borders,
        PageBordersStanding::Box
    );

    // A protected document refuses a
    // section act with nothing changed —
    // over a seeded redo entry (Dot
    // PR #75 P3), which the refusal keeps
    // standing and which still reapplies.
    assert!(v.apply_page_color(Some(0xFF_F2CC)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the protected refusal");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    let err = v.apply_page_borders_section(false).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the protected refusal keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        Some(dashed_red),
        "the refused act leaves the section's record exactly"
    );
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xFF_F2CC));
}

#[test]
fn page_border_section_sides_paint_on_the_caret_section_alone() {
    // Batch 60 (engine `design.pageBorders`
    // sides form with `applyTo: "section"`):
    // each side toggles on the caret's
    // section alone, the other sides of
    // that section keeping their line and
    // every other section's record standing
    // exactly beside it — the consumer is
    // the page, lines on that section's
    // pages and nowhere else.
    use crate::page_scene::LineStroke;
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The four sides as they paint on a
    // page, in panel order (top, left,
    // bottom, right): lines at the 24 pt
    // inset, in this stroke at this
    // width, bound to each side's own
    // span (the batch 58 oracle) — a
    // side painting on the other
    // section's page, or a removed side
    // still painting, cannot pass.
    let paints = |v: &mut DocumentView, page: usize, stroke: LineStroke, width: f32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - 24.0).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - 24.0).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < tol
            })
        };
        (
            horizontal(24.0),
            vertical(24.0),
            horizontal(page_h - 24.0),
            vertical(page_w - 24.0),
        )
    };
    let sides = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .section_border_sides
            .iter()
            .map(|c| (c.id.clone(), c.standing, c.enabled))
            .collect::<Vec<_>>()
    };
    let standing_sides = |v: &mut DocumentView| {
        sides(v)
            .iter()
            .map(|(_, standing, _)| *standing)
            .collect::<Vec<_>>()
    };

    // No border on the caret section:
    // the four sides offered in the
    // engine's order, none standing,
    // every toggle enabled, the row
    // stating section 1 of 2.
    let state = v.themes().unwrap();
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (0, 2)
    );
    assert_eq!(
        state
            .section_border_sides
            .iter()
            .map(|c| (c.id.as_str(), c.label.as_str(), c.standing, c.enabled))
            .collect::<Vec<_>>(),
        [
            ("top", "Top", false, true),
            ("left", "Left", false, true),
            ("bottom", "Bottom", false, true),
            ("right", "Right", false, true),
        ]
    );
    // A side the panel does not offer
    // refuses with nothing changed.
    let revision = v.content_revision();
    for side in ["middle", "Top", "between", ""] {
        let err = v.apply_page_border_side_section(side).unwrap_err();
        assert!(err.contains("nothing changed"), "{side:?}: {err}");
    }
    assert_eq!(v.content_revision(), revision);

    // A first side takes the standard
    // line, alone, on the caret section
    // alone: the document stands mixed,
    // the whole-document sides stand
    // disabled beside the differing
    // sections, and this section's
    // sides stand enabled — another
    // section's record never disables
    // a toggle that does not move it.
    assert!(v.apply_page_border_side_section("top").unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.section_borders, PageBordersStanding::Sides);
    assert_eq!(state.page_borders, PageBordersStanding::Mixed);
    assert!(
        state.border_sides.iter().all(|c| !c.enabled),
        "whole-document sides stand disabled over differing sections"
    );
    assert_eq!(standing_sides(&mut v), [true, false, false, false]);
    assert!(
        sides(&mut v).iter().all(|(_, _, enabled)| *enabled),
        "this section's sides stand enabled beside the mixed document"
    );
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "a section side toggle does not move the selection"
    );
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        None,
        "the other section's record stands exactly"
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::Solid, 1.0),
        (true, false, false, false),
        "only the top side paints on the caret section's page"
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::Solid, 1.0),
        (false, false, false, false),
        "no border line paints on the other section's page"
    );
    // The remaining sides go on in the
    // standing line; the fourth
    // completes the standard box on
    // this section alone.
    for side in ["left", "bottom", "right"] {
        assert!(v.apply_page_border_side_section(side).unwrap());
    }
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::Box
    );
    assert_eq!(standing_sides(&mut v), [true, true, true, true]);
    assert_eq!(
        paints(&mut v, 0, LineStroke::Solid, 1.0),
        (true, true, true, true)
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::Solid, 1.0),
        (false, false, false, false)
    );
    // A side comes off alone and goes
    // back on in the standing line,
    // restoring this section's box
    // exactly; undo and redo walk the
    // toggle.
    assert!(v.apply_page_border_side_section("bottom").unwrap());
    assert_eq!(standing_sides(&mut v), [true, true, false, true]);
    assert_eq!(
        paints(&mut v, 0, LineStroke::Solid, 1.0),
        (true, true, false, true)
    );
    v.undo().unwrap();
    assert_eq!(standing_sides(&mut v), [true, true, true, true]);
    v.redo().unwrap();
    assert_eq!(standing_sides(&mut v), [true, true, false, true]);
    assert!(v.apply_page_border_side_section("bottom").unwrap());
    let standard = Borders::box_(Border {
        style: BorderStyle::Single,
        width: 1.0,
        color: None,
        space: 24.0,
    });
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(standard),
        "off and on restores this section's box exactly"
    );

    // The caret in the second section:
    // its own sides stand none beside
    // the first section's box, and a
    // top side there paints on its
    // page alone, the first section's
    // record unmoved.
    v.nav("caret.docEnd", false).unwrap();
    let state = v.themes().unwrap();
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (1, 2)
    );
    assert_eq!(standing_sides(&mut v), [false, false, false, false]);
    assert!(v.apply_page_border_side_section("top").unwrap());
    assert_eq!(standing_sides(&mut v), [true, false, false, false]);
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(standard),
        "the first section stands unmoved"
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::Solid, 1.0),
        (true, true, true, true),
        "the first section's box still paints whole"
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::Solid, 1.0),
        (true, false, false, false),
        "only the top side paints on the second section's page"
    );
    // Save/reopen: the per-section
    // per-side records are document
    // state, standing and painting
    // section by section.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch60-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-section-sides.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(
        reopened.themes().unwrap().page_borders,
        PageBordersStanding::Mixed
    );
    assert_eq!(
        standing_sides(&mut reopened),
        [true, true, true, true],
        "the reopened caret section is the first, box whole"
    );
    assert_eq!(
        paints(&mut reopened, 0, LineStroke::Solid, 1.0),
        (true, true, true, true)
    );
    assert_eq!(
        paints(&mut reopened, 1, LineStroke::Solid, 1.0),
        (true, false, false, false),
        "the reopened second section paints its top side alone"
    );
    let _ = std::fs::remove_dir_all(&dir);
    // Toggling that top side off leaves
    // no borders on the second section;
    // the first section's box stands.
    assert!(v.apply_page_border_side_section("top").unwrap());
    assert_eq!(v.session.doc.sections()[1].1.page_borders, None);
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::None
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::Solid, 1.0),
        (false, false, false, false)
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::Solid, 1.0),
        (true, true, true, true)
    );

    // A uniform imported record on the
    // caret section: its sides stand
    // checked and enabled, a side comes
    // off alone in its dashed red line,
    // and back on restoring the record
    // exactly — the first section
    // unmoved throughout.
    let dashed_red = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 3.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    });
    let end = v.session.doc.sections()[1].0;
    v.session.doc.section_mut(end).page_borders = Some(dashed_red);
    assert_eq!(standing_sides(&mut v), [true, true, true, true]);
    assert!(sides(&mut v).iter().all(|(_, _, enabled)| *enabled));
    assert!(v.apply_page_border_side_section("bottom").unwrap());
    assert_eq!(standing_sides(&mut v), [true, true, false, true]);
    assert_eq!(
        paints(&mut v, 1, LineStroke::BorderDashed, 3.0),
        (true, true, false, true),
        "three dashed sides paint on the caret section's page"
    );
    let scene = v.scene(1).expect("second page scene");
    assert!(
        scene.lines().any(|line| {
            line.stroke == LineStroke::BorderDashed
                && line.color.r == 0xC0
                && line.color.g == 0
                && line.color.b == 0
        }),
        "the kept sides paint red on the caret section's page"
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::Solid, 1.0),
        (true, true, true, true),
        "the first section's box paints beside it unmoved"
    );
    assert!(v.apply_page_border_side_section("bottom").unwrap());
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        Some(dashed_red),
        "off and on restores the imported record exactly"
    );
    // Toggling every side off leaves no
    // borders on this section; undo
    // restores the last side alone and
    // redo takes it off again.
    for side in ["top", "left", "bottom", "right"] {
        assert!(v.apply_page_border_side_section(side).unwrap());
    }
    assert_eq!(v.session.doc.sections()[1].1.page_borders, None);
    assert_eq!(
        paints(&mut v, 1, LineStroke::BorderDashed, 3.0),
        (false, false, false, false)
    );
    v.undo().unwrap();
    assert_eq!(standing_sides(&mut v), [false, false, false, true]);
    v.redo().unwrap();
    assert_eq!(standing_sides(&mut v), [false, false, false, false]);
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(standard),
        "the first section stands through every toggle"
    );

    // Inner borders on the caret section
    // itself disable every side — the
    // standing sides checked as they
    // paint — and a toggle refuses with
    // nothing changed over a seeded
    // redo entry (Dot PR #75 P3), which
    // the refusal keeps standing and
    // which still reapplies whole.
    let inner = Borders {
        between: Some(Border {
            style: BorderStyle::Dashed,
            width: 2.0,
            color: None,
            space: 24.0,
        }),
        ..standard
    };
    v.session.doc.section_mut(end).page_borders = Some(inner);
    assert_eq!(
        v.themes().unwrap().section_borders,
        PageBordersStanding::Mixed
    );
    assert_eq!(
        standing_sides(&mut v),
        [true, true, true, true],
        "the standing sides check as they paint beside inner borders"
    );
    assert!(
        sides(&mut v).iter().all(|(_, _, enabled)| !enabled),
        "inner borders on this section disable every side"
    );
    assert!(v.apply_page_color(Some(0xFF_F2CC)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the inner refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_side_section("top").unwrap_err();
    assert!(err.contains("inner page borders"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the inner refusal keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        Some(inner),
        "the refused toggle leaves the inner record exactly"
    );
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xFF_F2CC));

    // An imported record on the caret
    // section a toggle cannot preserve
    // exactly — a 12 pt box at a 10 pt
    // inset — stands checked as it
    // paints with every side disabled,
    // and refuses likewise over a
    // seeded redo; the section Box act
    // is the way in and re-enables the
    // sides.
    let imported = Borders::box_(Border {
        style: BorderStyle::Single,
        width: 12.0,
        color: None,
        space: 10.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(imported);
    assert_eq!(standing_sides(&mut v), [true, true, true, true]);
    assert!(
        sides(&mut v).iter().all(|(_, _, enabled)| !enabled),
        "an imported record a toggle cannot preserve disables every side"
    );
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the imported refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_side_section("bottom").unwrap_err();
    assert!(err.contains("cannot preserve exactly"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the imported refusal keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        Some(imported),
        "the refused toggle leaves the imported box exactly as stored"
    );
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xDE_EAF6));
    assert!(v.apply_page_borders_section(true).unwrap());
    assert!(
        sides(&mut v).iter().all(|(_, _, enabled)| *enabled),
        "the section Box act re-enables this section's sides"
    );
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(standard),
        "the first section stands through the refusals"
    );

    // A protected document refuses a
    // section side toggle with nothing
    // changed — over a seeded redo
    // entry, which the refusal keeps
    // standing and which still
    // reapplies.
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the protected refusal");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    let err = v.apply_page_border_side_section("bottom").unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the protected refusal keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[1].1.page_borders,
        Some(standard),
        "the refused toggle leaves this section's record exactly"
    );
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xE2_EFDA));

    // Another section's hostile record
    // never refuses a toggle that does
    // not move it: a NaN-width box on
    // the second section stands bit for
    // bit beside a first side laid on
    // the caret section alone.
    let mut hostile = view("Front section.\nBody section.");
    hostile.nav("caret.paraDown", false).unwrap();
    hostile
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    hostile.nav("caret.docStart", false).unwrap();
    let end = hostile.session.doc.sections()[1].0;
    hostile.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Single,
        width: f32::NAN,
        color: None,
        space: 24.0,
    }));
    assert!(
        sides(&mut hostile).iter().all(|(_, _, enabled)| *enabled),
        "the other section's NaN record disables nothing here"
    );
    assert!(hostile.apply_page_border_side_section("top").unwrap());
    assert_eq!(
        paints(&mut hostile, 0, LineStroke::Solid, 1.0),
        (true, false, false, false)
    );
    let record = hostile.session.doc.sections()[1]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(
        record.top.map(|line| line.width.to_bits()),
        Some(f32::NAN.to_bits()),
        "the other section's NaN record stands bit for bit"
    );

    // A caret in a header the two
    // sections share, on the second
    // section's page, toggles the
    // second section's side alone —
    // never the first section that owns
    // the shared story.
    let mut headed = view("Front section.\nBody section.");
    headed.nav("caret.paraDown", false).unwrap();
    headed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    headed.nav("caret.docStart", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    headed.insert_text("Shared head").unwrap();
    headed.close_header_footer().unwrap();
    headed.nav("caret.docEnd", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let state = headed.themes().unwrap();
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (1, 2),
        "the row reads the caret page's section, 2 of 2"
    );
    assert!(headed.apply_page_border_side_section("left").unwrap());
    assert_eq!(
        headed.session.doc.sections()[0].1.page_borders,
        None,
        "the first section stands unmoved"
    );
    assert_eq!(standing_sides(&mut headed), [false, true, false, false]);
    assert_eq!(
        paints(&mut headed, 1, LineStroke::Solid, 1.0),
        (false, true, false, false),
        "the left side paints on the second section's page alone"
    );
    assert_eq!(
        paints(&mut headed, 0, LineStroke::Solid, 1.0),
        (false, false, false, false)
    );
}

#[test]
fn page_border_section_style_and_width_paint_on_the_caret_section_alone() {
    // Batch 61 (engine `design.pageBorders`
    // style/width forms with
    // `applyTo: "section"`): the caret
    // section's box takes an offered style
    // or width, each act moving that field
    // alone where the other stands offered
    // on that section — and the consumer is
    // the page: the scene lines at the
    // 24 pt inset stand in the style's
    // stroke at the width on that section's
    // pages alone, the other section's
    // record standing exactly beside it.
    use crate::page_scene::LineStroke;
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The four sides as they paint on a
    // page: lines at the 24 pt inset, in
    // this stroke at this width — bound to
    // each side's own span (the batch 55
    // oracle), so a box painting on the
    // wrong section, or in the old style,
    // cannot pass.
    let paints = |v: &mut DocumentView, page: usize, stroke: LineStroke, width: f32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - 24.0).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                line.stroke == stroke
                    && (line.width - width).abs() < 0.01
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - 24.0).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < tol
            })
        };
        (
            vertical(24.0),
            vertical(page_w - 24.0),
            horizontal(24.0),
            horizontal(page_h - 24.0),
        )
    };
    let section_box = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .section_border_standing
            .expect("box stands")
    };
    let state = v.themes().unwrap();
    assert_eq!(state.section_border_standing, None);
    assert!(
        state.section_border_widths.iter().all(|c| c.enabled),
        "no Thick box on this section: every width stands enabled"
    );
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (0, 2)
    );

    // A style with no border on this
    // section applies its box whole at
    // 1 pt; the document stands mixed and
    // the second section paints nothing.
    assert!(v.apply_page_border_style_section("dashed").unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 1.0, None, 24.0)
    );
    assert!(box_.visible);
    let state = v.themes().unwrap();
    assert_eq!(state.section_borders, PageBordersStanding::Uniform);
    assert_eq!(state.page_borders, PageBordersStanding::Mixed);
    assert_eq!(
        state.border_standing, None,
        "no uniform box stands across every section to claim"
    );
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(v.session.doc.sections()[1].1.page_borders, None);
    assert_eq!(
        paints(&mut v, 0, LineStroke::BorderDashed, 1.0),
        (true, true, true, true),
        "the dashed box paints on the caret section's page"
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::BorderDashed, 1.0),
        (false, false, false, false),
        "no dashed line paints on the other section's page"
    );

    // A width moves alone on this section:
    // the dashed style stands beside 3 pt,
    // the other section still unmoved.
    assert!(v.apply_page_border_width_section(24).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("dashed", 3.0));
    assert_eq!(
        paints(&mut v, 0, LineStroke::BorderDashed, 3.0),
        (true, true, true, true)
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::BorderDashed, 3.0),
        (false, false, false, false)
    );
    assert_eq!(v.session.doc.sections()[1].1.page_borders, None);

    // The caret in the second section: its
    // own standing is none beside the first
    // section's dashed box, and a style
    // there lays its box whole at 1 pt
    // without moving the first section's
    // record exactly.
    let first = v.session.doc.sections()[0].1.page_borders;
    v.nav("caret.docEnd", false).unwrap();
    let state = v.themes().unwrap();
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (1, 2)
    );
    assert_eq!(state.section_border_standing, None);
    assert_eq!(state.section_borders, PageBordersStanding::None);
    assert!(v.apply_page_border_style_section("double").unwrap());
    let box_ = section_box(&mut v);
    assert_eq!((box_.style.as_str(), box_.width), ("double", 1.0));
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        first,
        "the first section's record stands exactly"
    );
    assert_eq!(
        paints(&mut v, 1, LineStroke::Double, 1.0),
        (true, true, true, true),
        "the double box paints on the second section's page"
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::BorderDashed, 3.0),
        (true, true, true, true),
        "the first section still paints its dashed 3 pt box"
    );

    // Standing whole on this section is a
    // no-op keeping redo, style and width
    // alike.
    assert!(v.apply_page_border_style_section("wave").unwrap());
    v.undo().unwrap();
    assert_eq!(section_box(&mut v).style, "double");
    assert!(!v.apply_page_border_style_section("double").unwrap());
    assert!(!v.apply_page_border_width_section(8).unwrap());
    assert!(v.can_redo(), "standing section style and width keep redo");
    v.redo().unwrap();
    assert_eq!(section_box(&mut v).style, "wave");

    // Save/reopen: the per-section style
    // and width are document state,
    // standing and painting section by
    // section.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch61-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-section-style.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(
        paints(&mut reopened, 0, LineStroke::BorderDashed, 3.0),
        (true, true, true, true),
        "the reopened first section paints dashed at 3 pt"
    );
    assert_eq!(
        paints(&mut reopened, 1, LineStroke::Wave, 1.0),
        (true, true, true, true),
        "the reopened second section paints wave at 1 pt"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // Thick on this section: laid over a
    // thinner width it stands at its
    // 1.5 pt painted floor, the widths
    // under the floor stand disabled in
    // the section row, and a sub-floor
    // width refuses with nothing changed
    // over a seeded redo — while the other
    // section's dashed box stands.
    v.nav("caret.docStart", false).unwrap();
    assert!(v.apply_page_border_width_section(4).unwrap());
    assert_eq!(
        (
            section_box(&mut v).style.as_str(),
            section_box(&mut v).width
        ),
        ("dashed", 0.5)
    );
    assert!(v.apply_page_border_style_section("thick").unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.effective_width),
        ("thick", 1.5, 1.5),
        "Thick over a thinner width lays at the painted floor"
    );
    let state = v.themes().unwrap();
    assert_eq!(
        state
            .section_border_widths
            .iter()
            .map(|c| (c.eighths, c.enabled))
            .collect::<Vec<_>>(),
        [
            (2, false),
            (4, false),
            (6, false),
            (8, false),
            (12, true),
            (18, true),
            (24, true),
            (36, true),
            (48, true),
        ],
        "widths under the section Thick floor stand disabled"
    );
    assert!(
        state.border_widths.iter().all(|c| c.enabled),
        "no uniform Thick box across every section: whole-document widths stand enabled"
    );
    assert!(v.apply_page_color(Some(0xFF_F2CC)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the floor refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_width_section(6).unwrap_err();
    assert!(err.contains("at least 1.5 pt"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the floor refusal keeps the seeded redo");
    assert_eq!(section_box(&mut v).width, 1.5);
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xFF_F2CC));

    // A style or width the panel does not
    // offer refuses with nothing changed.
    let revision = v.content_revision();
    assert!(
        v.apply_page_border_style_section("thinThickSmallGap")
            .is_err()
    );
    assert!(v.apply_page_border_style_section("Dashed").is_err());
    assert!(v.apply_page_border_width_section(10).is_err());
    assert_eq!(v.content_revision(), revision);

    // A per-side record on the caret
    // section stands no uniform box there,
    // and a style act replaces that
    // section's record whole at 1 pt — the
    // recorded colour drops with the
    // per-side record it stood in, as the
    // row states — the other section
    // unmoved.
    let second = v.session.doc.sections()[1].1.page_borders;
    assert!(v.apply_page_border_color(Some(0xC0_0000)).unwrap());
    v.nav("caret.docStart", false).unwrap();
    assert!(v.apply_page_border_side_section("bottom").unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.section_borders, PageBordersStanding::Sides);
    assert_eq!(state.section_border_standing, None);
    assert!(v.apply_page_border_style_section("dotted").unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dotted", 1.0, None),
        "the per-side record is replaced whole on this section"
    );
    assert_eq!(
        paints(&mut v, 0, LineStroke::BorderDotted, 1.0),
        (true, true, true, true)
    );
    assert_ne!(
        v.session.doc.sections()[1].1.page_borders,
        second,
        "the whole-document colour act moved the second section, as its row states"
    );

    // A compound imported uniform box on
    // the caret section stands in its own
    // words and matches no style button; a
    // width act falls back to Single alone,
    // keeping the recorded colour beside
    // the picked width, and a style act
    // over an unoffered width falls back
    // to 1 pt alone, keeping the colour.
    let end = v.session.doc.sections()[0].0;
    v.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 2.25,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    }));
    let box_ = section_box(&mut v);
    assert_eq!(box_.style, "thinThickSmallGap");
    assert!(v.apply_page_border_width_section(24).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("single", 3.0, Some(0xC0_0000))
    );
    v.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 12.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 10.0,
    }));
    assert!(v.apply_page_border_style_section("double").unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("double", 1.0, Some(0xC0_0000), 24.0),
        "an unoffered width falls back to 1 pt, the colour stands"
    );

    // Dot PR #78 P2: a checked chip
    // re-clicked preserves the imported
    // box whole, both directions — a
    // dashed 2 pt red box at a 10 pt
    // inset stands checked for Dashed,
    // and clicking Dashed must not
    // canonicalize its unoffered width or
    // inset; a compound 3 pt box stands
    // checked for 3 pt, and clicking 3 pt
    // must not replace its style. History
    // stands: each is a no-op keeping a
    // seeded redo, record exact.
    let end = v.session.doc.sections()[0].0;
    let imported = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 10.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(imported);
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the checked re-click");
    let revision = v.content_revision();
    assert!(
        !v.apply_page_border_style_section("dashed").unwrap(),
        "the checked style re-clicked is a no-op"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the checked re-click keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(imported),
        "the imported width and inset stand exactly"
    );
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xDE_EAF6));
    let compound = Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 3.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 10.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(compound);
    assert!(v.apply_page_color(Some(0xFC_E4EC)).unwrap());
    v.undo().unwrap();
    let revision = v.content_revision();
    assert!(
        !v.apply_page_border_width_section(24).unwrap(),
        "the checked width re-clicked is a no-op"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the checked width keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(compound),
        "the compound style and inset stand exactly"
    );
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xFC_E4EC));
    // The whole-document chips preserve a
    // checked imported box the same way.
    let end2 = v.session.doc.sections()[1].0;
    v.session.doc.section_mut(end).page_borders = Some(imported);
    v.session.doc.section_mut(end2).page_borders = Some(imported);
    assert!(!v.apply_page_border_style("dashed").unwrap());
    assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(imported));
    assert_eq!(v.session.doc.sections()[1].1.page_borders, Some(imported));
    v.session.doc.section_mut(end).page_borders = Some(compound);
    v.session.doc.section_mut(end2).page_borders = Some(compound);
    assert!(!v.apply_page_border_width(24).unwrap());
    assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(compound));
    assert_eq!(v.session.doc.sections()[1].1.page_borders, Some(compound));

    // Dot PR #76 P2: a standing section
    // style is a no-op even where another
    // section carries an unchanged
    // non-finite record — a dispatched
    // no-op would consume the seeded redo
    // as a spurious edit.
    let mut hostile = view("Front section.\nBody section.");
    hostile.nav("caret.paraDown", false).unwrap();
    hostile
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    hostile.nav("caret.docStart", false).unwrap();
    assert!(hostile.apply_page_border_style_section("dashed").unwrap());
    let end = hostile.session.doc.sections()[1].0;
    hostile.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Single,
        width: f32::NAN,
        color: None,
        space: 24.0,
    }));
    assert!(hostile.apply_page_color(Some(0xFF_F2CC)).unwrap());
    hostile.undo().unwrap();
    assert!(hostile.can_redo(), "redo seeded beside the NaN record");
    let revision = hostile.content_revision();
    assert!(
        !hostile.apply_page_border_style_section("dashed").unwrap(),
        "the standing style on this section is a no-op"
    );
    assert!(!hostile.apply_page_border_width_section(8).unwrap());
    assert_eq!(hostile.content_revision(), revision);
    assert!(hostile.can_redo(), "the no-ops keep the seeded redo");
    let record = hostile.session.doc.sections()[1]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(
        record.top.map(|line| line.width.to_bits()),
        Some(f32::NAN.to_bits()),
        "the other section's NaN record stands bit for bit"
    );
    hostile.redo().unwrap();
    assert_eq!(hostile.themes().unwrap().page_color, Some(0xFF_F2CC));
    // And a real section act beside the
    // NaN record moves the caret section
    // alone, the hostile record unmoved.
    assert!(hostile.apply_page_border_width_section(24).unwrap());
    let record = hostile.session.doc.sections()[1]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(
        record.top.map(|line| line.width.to_bits()),
        Some(f32::NAN.to_bits())
    );
    assert_eq!(
        paints(&mut hostile, 0, LineStroke::BorderDashed, 3.0),
        (true, true, true, true)
    );

    // A caret in a header the two sections
    // share, on the second section's page,
    // styles the second section alone.
    let mut headed = view("Front section.\nBody section.");
    headed.nav("caret.paraDown", false).unwrap();
    headed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    headed.nav("caret.docStart", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    headed.insert_text("Shared head").unwrap();
    headed.close_header_footer().unwrap();
    headed.nav("caret.docEnd", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert_eq!(
        (
            headed.themes().unwrap().caret_section_index,
            headed.themes().unwrap().caret_section_count
        ),
        (1, 2)
    );
    assert!(headed.apply_page_border_style_section("dashed").unwrap());
    assert!(headed.apply_page_border_width_section(24).unwrap());
    assert_eq!(headed.session.doc.sections()[0].1.page_borders, None);
    assert_eq!(
        paints(&mut headed, 1, LineStroke::BorderDashed, 3.0),
        (true, true, true, true)
    );
    assert_eq!(
        paints(&mut headed, 0, LineStroke::BorderDashed, 3.0),
        (false, false, false, false)
    );

    // A protected document refuses a
    // section style act with nothing
    // changed — over a seeded redo entry
    // (Dot PR #75 P3), which the refusal
    // keeps standing and reappliable.
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the protected refusal");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    let err = v.apply_page_border_style_section("wave").unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the protected refusal keeps the seeded redo");
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xE2_EFDA));
}

#[test]
fn page_border_section_colour_paints_on_the_caret_section_alone() {
    // Batch 62 (engine `design.pageBorders`
    // colour form with `applyTo: "section"`):
    // the caret section's box takes an
    // offered colour or automatic, the
    // colour alone moving where the style
    // and width stand offered on that
    // section — and the consumer is the
    // page: the scene lines at the 24 pt
    // inset stand in the colour on that
    // section's pages alone, the other
    // section's record standing exactly
    // beside it. Automatic records no
    // colour, distinct from a recorded
    // black painting the same line.
    use crate::page_scene::LineStroke;
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The four sides as they paint on a
    // page: lines at the 24 pt inset, in
    // this stroke at this width in this
    // colour — bound to each side's own
    // span (the batch 57 oracle), so a box
    // painting on the wrong section, or in
    // the old colour, cannot pass.
    let sides = |v: &mut DocumentView, page: usize, stroke: LineStroke, width: f32, rgb: u32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let painted = |line: &crate::page_scene::LineSeg| {
            line.stroke == stroke
                && (line.width - width).abs() < 0.01
                && ((u32::from(line.color.r) << 16)
                    | (u32::from(line.color.g) << 8)
                    | u32::from(line.color.b))
                    == rgb
        };
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - 24.0).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - 24.0)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - 24.0).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - 24.0)).abs() < tol
            })
        };
        (
            vertical(24.0),
            vertical(page_w - 24.0),
            horizontal(24.0),
            horizontal(page_h - 24.0),
        )
    };
    let section_box = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .section_border_standing
            .expect("box stands")
    };
    let state = v.themes().unwrap();
    assert_eq!(state.section_border_standing, None);
    assert_eq!(
        (state.caret_section_index, state.caret_section_count),
        (0, 2)
    );

    // A colour with no border on this
    // section applies its box whole,
    // Single at 1 pt in the colour; the
    // document stands mixed and the second
    // section paints nothing.
    assert!(v.apply_page_border_color_section(Some(0x2E_75B6)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("single", 1.0, Some(0x2E_75B6), 24.0)
    );
    assert!(box_.visible);
    let state = v.themes().unwrap();
    assert_eq!(state.section_borders, PageBordersStanding::Uniform);
    assert_eq!(state.page_borders, PageBordersStanding::Mixed);
    assert_eq!(
        state.border_standing, None,
        "no uniform box stands across every section to claim"
    );
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(v.session.doc.sections()[1].1.page_borders, None);
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 1.0, 0x2E_75B6),
        (true, true, true, true),
        "the blue box paints on the caret section's page"
    );
    assert_eq!(
        sides(&mut v, 1, LineStroke::Solid, 1.0, 0x2E_75B6),
        (false, false, false, false),
        "no blue line paints on the other section's page"
    );

    // Section style and width acts keep
    // the recorded colour beside them; a
    // colour act then moves alone on this
    // section, the dashed 3 pt standing
    // beside red, the other section still
    // unmoved.
    assert!(v.apply_page_border_style_section("dashed").unwrap());
    assert!(v.apply_page_border_width_section(24).unwrap());
    assert_eq!(section_box(&mut v).color, Some(0x2E_75B6));
    assert!(v.apply_page_border_color_section(Some(0xC0_0000)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, Some(0xC0_0000))
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true)
    );
    assert_eq!(v.session.doc.sections()[1].1.page_borders, None);

    // The caret in the second section: a
    // colour there lays its box whole in
    // green without moving the first
    // section's record exactly, and each
    // page paints its own section's
    // colour alone.
    let first = v.session.doc.sections()[0].1.page_borders;
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        (
            v.themes().unwrap().caret_section_index,
            v.themes().unwrap().caret_section_count
        ),
        (1, 2)
    );
    assert_eq!(v.themes().unwrap().section_border_standing, None);
    assert!(v.apply_page_border_color_section(Some(0x1A_7F37)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("single", 1.0, Some(0x1A_7F37))
    );
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        first,
        "the first section's record stands exactly"
    );
    assert_eq!(
        sides(&mut v, 1, LineStroke::Solid, 1.0, 0x1A_7F37),
        (true, true, true, true),
        "the green box paints on the second section's page"
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "the first section still paints its red dashed 3 pt box"
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 1.0, 0x1A_7F37),
        (false, false, false, false),
        "no green line paints on the first section's page"
    );

    // Standing whole on this section is a
    // no-op keeping redo.
    assert!(v.apply_page_border_color_section(Some(0x70_30A0)).unwrap());
    v.undo().unwrap();
    assert_eq!(section_box(&mut v).color, Some(0x1A_7F37));
    assert!(!v.apply_page_border_color_section(Some(0x1A_7F37)).unwrap());
    assert!(v.can_redo(), "standing section colour keeps redo");
    v.redo().unwrap();
    assert_eq!(section_box(&mut v).color, Some(0x70_30A0));
    assert!(v.apply_page_border_color_section(Some(0x1A_7F37)).unwrap());

    // Save/reopen: the per-section colours
    // are document state, standing and
    // painting section by section.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch62-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-section-colour.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(
        sides(&mut reopened, 0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "the reopened first section paints red dashed at 3 pt"
    );
    assert_eq!(
        sides(&mut reopened, 1, LineStroke::Solid, 1.0, 0x1A_7F37),
        (true, true, true, true),
        "the reopened second section paints green at 1 pt"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // Automatic on this section clears its
    // recorded colour alone; the other
    // section's red stands. A recorded
    // black there paints the same line but
    // stands as its own record — picking
    // either over the other is a real act.
    v.nav("caret.docStart", false).unwrap();
    assert!(v.apply_page_border_color_section(None).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, None)
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::BorderDashed, 3.0, 0x00_0000),
        (true, true, true, true),
        "automatic paints black on this section"
    );
    assert!(!v.apply_page_border_color_section(None).unwrap());
    assert!(v.apply_page_border_color_section(Some(0x00_0000)).unwrap());
    assert_eq!(section_box(&mut v).color, Some(0x00_0000));
    assert!(!v.apply_page_border_color_section(Some(0x00_0000)).unwrap());
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(
        section_box(&mut v).color,
        Some(0x1A_7F37),
        "the other section's colour stands beside automatic and black"
    );
    // Automatic and recorded black stay
    // distinct records per section through
    // save and reopen (Dot PR #79 P3):
    // both paint black, so only the
    // reopened records can tell a
    // writer/reader that collapses them
    // on one section from one that keeps
    // automatic automatic there beside a
    // recorded black on the other.
    v.nav("caret.docStart", false).unwrap();
    assert!(v.apply_page_border_color_section(None).unwrap());
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.apply_page_border_color_section(Some(0x00_0000)).unwrap());
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch62-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-section-automatic-black.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    reopened.nav("caret.docStart", false).unwrap();
    let box_ = section_box(&mut reopened);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("dashed", 3.0, None),
        "automatic reopens with no colour recorded on the first section"
    );
    assert_eq!(
        sides(&mut reopened, 0, LineStroke::BorderDashed, 3.0, 0x00_0000),
        (true, true, true, true),
        "reopened automatic paints black on the first section"
    );
    reopened.nav("caret.docEnd", false).unwrap();
    let box_ = section_box(&mut reopened);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("single", 1.0, Some(0x00_0000)),
        "recorded black reopens recorded on the second section, not automatic"
    );
    assert_eq!(
        sides(&mut reopened, 1, LineStroke::Solid, 1.0, 0x00_0000),
        (true, true, true, true),
        "reopened black paints black on the second section"
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(v.apply_page_border_color_section(Some(0x1A_7F37)).unwrap());
    v.nav("caret.docStart", false).unwrap();
    assert!(v.apply_page_border_color_section(Some(0xC0_0000)).unwrap());

    // A colour the panel does not offer
    // refuses with nothing changed,
    // however plausible — the engine alone
    // would record any RRGGBB.
    let revision = v.content_revision();
    for rgb in [0x12_3ABC, 0xFF_FFFF, 0x100_0000] {
        let err = v.apply_page_border_color_section(Some(rgb)).unwrap_err();
        assert!(err.contains("not a page border colour"), "{rgb:#x}: {err}");
        assert!(err.contains("nothing changed"), "{rgb:#x}: {err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert_eq!(section_box(&mut v).color, Some(0xC0_0000));

    // A per-side record on the caret
    // section stands no uniform box there,
    // and a colour act replaces that
    // section's record whole in Single at
    // 1 pt in the picked colour, as the
    // row states — the other section
    // unmoved.
    let second = v.session.doc.sections()[1].1.page_borders;
    assert!(v.apply_page_border_side_section("bottom").unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.section_borders, PageBordersStanding::Sides);
    assert_eq!(state.section_border_standing, None);
    assert!(v.apply_page_border_color_section(Some(0x2E_75B6)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("single", 1.0, Some(0x2E_75B6)),
        "the per-side record is replaced whole on this section"
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 1.0, 0x2E_75B6),
        (true, true, true, true)
    );
    assert_eq!(v.session.doc.sections()[1].1.page_borders, second);

    // Inner borders on the caret section
    // are replaced whole the same way; a
    // compound imported box there at an
    // unoffered width falls back to Single
    // at 1 pt in the picked colour; an
    // offered style beside an unoffered
    // width keeps the style, falls back to
    // 1 pt alone; a recorded line that
    // paints nothing checks no colour and
    // is replaced whole; a Thick box under
    // its painted floor keeps Thick, laid
    // at 1.5 pt in the picked colour.
    let end = v.session.doc.sections()[0].0;
    let line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 24.0,
    };
    v.session.doc.section_mut(end).page_borders = Some(Borders {
        between: Some(line),
        ..Borders::box_(line)
    });
    assert_eq!(v.themes().unwrap().section_border_standing, None);
    assert!(v.apply_page_border_color_section(Some(0x70_30A0)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color),
        ("single", 1.0, Some(0x70_30A0))
    );
    v.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 1.3,
        color: Some(Rgb(0x12, 0x3A, 0xBC)),
        space: 10.0,
    }));
    assert_eq!(section_box(&mut v).color, Some(0x12_3ABC));
    assert!(v.apply_page_border_color_section(Some(0x1A_7F37)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("single", 1.0, Some(0x1A_7F37), 24.0)
    );
    v.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 1.3,
        color: Some(Rgb(0x2E, 0x75, 0xB6)),
        space: 10.0,
    }));
    assert!(v.apply_page_border_color_section(Some(0xC0_0000)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 1.0, Some(0xC0_0000), 24.0)
    );
    v.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::None,
        width: 1.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    }));
    assert!(!section_box(&mut v).visible);
    assert!(v.apply_page_border_color_section(Some(0x2E_75B6)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.color, box_.visible),
        ("single", Some(0x2E_75B6), true)
    );
    v.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Thick,
        width: 0.5,
        color: None,
        space: 24.0,
    }));
    assert!(v.apply_page_border_color_section(Some(0xC0_0000)).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (
            box_.style.as_str(),
            box_.width,
            box_.effective_width,
            box_.color
        ),
        ("thick", 1.5, 1.5, Some(0xC0_0000))
    );
    assert_eq!(
        sides(&mut v, 0, LineStroke::Solid, 1.5, 0xC0_0000),
        (true, true, true, true),
        "red thick lines paint at the floor on this section"
    );
    assert_eq!(v.session.doc.sections()[1].1.page_borders, second);

    // A checked colour re-clicked
    // preserves the imported box whole
    // (batch 62, as the checked style and
    // width do since Dot PR #78 P2): a
    // dashed 2 pt red box at a 10 pt inset
    // on this section stands checked for
    // Red, and clicking Red must not
    // canonicalize its unoffered width or
    // inset; automatic checked preserves
    // its box the same way. Each is a
    // no-op keeping a seeded redo, record
    // exact. The whole-document colour
    // chips preserve theirs the same way.
    let imported = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 10.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(imported);
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the checked re-click");
    let revision = v.content_revision();
    assert!(
        !v.apply_page_border_color_section(Some(0xC0_0000)).unwrap(),
        "the checked colour re-clicked is a no-op"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the checked re-click keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(imported),
        "the imported width and inset stand exactly"
    );
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xDE_EAF6));
    let automatic = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 10.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(automatic);
    assert!(!v.apply_page_border_color_section(None).unwrap());
    assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(automatic));
    let end2 = v.session.doc.sections()[1].0;
    v.session.doc.section_mut(end).page_borders = Some(imported);
    v.session.doc.section_mut(end2).page_borders = Some(imported);
    assert!(!v.apply_page_border_color(Some(0xC0_0000)).unwrap());
    assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(imported));
    assert_eq!(v.session.doc.sections()[1].1.page_borders, Some(imported));
    v.session.doc.section_mut(end).page_borders = Some(automatic);
    v.session.doc.section_mut(end2).page_borders = Some(automatic);
    assert!(!v.apply_page_border_color(None).unwrap());
    assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(automatic));
    assert_eq!(v.session.doc.sections()[1].1.page_borders, Some(automatic));

    // A standing section colour is a
    // no-op even where another section
    // carries an unchanged non-finite
    // record — a dispatched no-op would
    // consume the seeded redo as a
    // spurious edit — and a real colour
    // act beside the NaN record moves the
    // caret section alone, the hostile
    // record unmoved bit for bit.
    let mut hostile = view("Front section.\nBody section.");
    hostile.nav("caret.paraDown", false).unwrap();
    hostile
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    hostile.nav("caret.docStart", false).unwrap();
    assert!(
        hostile
            .apply_page_border_color_section(Some(0xC0_0000))
            .unwrap()
    );
    let end = hostile.session.doc.sections()[1].0;
    hostile.session.doc.section_mut(end).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Single,
        width: f32::NAN,
        color: None,
        space: 24.0,
    }));
    assert!(hostile.apply_page_color(Some(0xFF_F2CC)).unwrap());
    hostile.undo().unwrap();
    assert!(hostile.can_redo(), "redo seeded beside the NaN record");
    let revision = hostile.content_revision();
    assert!(
        !hostile
            .apply_page_border_color_section(Some(0xC0_0000))
            .unwrap(),
        "the standing colour on this section is a no-op"
    );
    assert_eq!(hostile.content_revision(), revision);
    assert!(hostile.can_redo(), "the no-op keeps the seeded redo");
    assert!(
        hostile
            .apply_page_border_color_section(Some(0x2E_75B6))
            .unwrap()
    );
    let record = hostile.session.doc.sections()[1]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(
        record.top.map(|line| line.width.to_bits()),
        Some(f32::NAN.to_bits()),
        "the other section's NaN record stands bit for bit"
    );
    assert_eq!(
        sides(&mut hostile, 0, LineStroke::Solid, 1.0, 0x2E_75B6),
        (true, true, true, true)
    );

    // A caret in a header the two sections
    // share, on the second section's page,
    // colours the second section alone.
    let mut headed = view("Front section.\nBody section.");
    headed.nav("caret.paraDown", false).unwrap();
    headed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    headed.nav("caret.docStart", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    headed.insert_text("Shared head").unwrap();
    headed.close_header_footer().unwrap();
    headed.nav("caret.docEnd", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert_eq!(
        (
            headed.themes().unwrap().caret_section_index,
            headed.themes().unwrap().caret_section_count
        ),
        (1, 2)
    );
    assert!(
        headed
            .apply_page_border_color_section(Some(0xC0_0000))
            .unwrap()
    );
    assert_eq!(headed.session.doc.sections()[0].1.page_borders, None);
    assert_eq!(
        sides(&mut headed, 1, LineStroke::Solid, 1.0, 0xC0_0000),
        (true, true, true, true)
    );
    assert_eq!(
        sides(&mut headed, 0, LineStroke::Solid, 1.0, 0xC0_0000),
        (false, false, false, false)
    );

    // A protected document refuses a
    // section colour and automatic alike
    // with nothing changed — over a seeded
    // redo entry, which the refusal keeps
    // standing and reappliable.
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the protected refusal");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    for err in [
        v.apply_page_border_color_section(Some(0xC0_0000))
            .unwrap_err(),
        v.apply_page_border_color_section(None).unwrap_err(),
    ] {
        assert!(err.contains("protected"), "{err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the protected refusal keeps the seeded redo");
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xE2_EFDA));
}

#[test]
fn page_border_section_distance_paints_at_the_inset_on_the_caret_section_alone() {
    // Batch 63 (engine `layout.pageSetup`
    // whole section — `design.pageBorders`
    // lays every box 24 pt out and takes
    // no distance, and the watermark is a
    // document setting with no section to
    // lay it on): the caret section's
    // uniform box takes an offered
    // distance from the page edge, the
    // distance alone moving — style,
    // width, recorded colour, and the
    // whole section beside the box stand
    // exactly — and the consumer is the
    // page: the scene lines stand at that
    // inset on that section's pages
    // alone, the other section's record
    // standing exactly beside it.
    use crate::page_scene::LineStroke;
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.paragraph_selection_bytes();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The four sides as they paint on a
    // page at one inset, in this stroke
    // at this width in this colour —
    // bound to each side's own span (the
    // batch 57 oracle at the batch 63
    // inset), so a box painting at the
    // old distance, or on the wrong
    // section, cannot pass.
    let sides = |v: &mut DocumentView,
                 page: usize,
                 inset: f32,
                 stroke: LineStroke,
                 width: f32,
                 rgb: u32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let painted = |line: &crate::page_scene::LineSeg| {
            line.stroke == stroke
                && (line.width - width).abs() < 0.01
                && ((u32::from(line.color.r) << 16)
                    | (u32::from(line.color.g) << 8)
                    | u32::from(line.color.b))
                    == rgb
        };
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - inset).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - inset)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - inset).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - inset)).abs() < tol
            })
        };
        (
            vertical(inset),
            vertical(page_w - inset),
            horizontal(inset),
            horizontal(page_h - inset),
        )
    };
    let section_box = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .section_border_standing
            .expect("box stands")
    };

    // No box on this section: the chips
    // stand disabled with their reason,
    // and the act refuses with it,
    // keeping a seeded redo.
    let state = v.themes().unwrap();
    assert_eq!(
        state
            .section_border_distances
            .iter()
            .map(|c| (c.pt, c.label.as_str(), c.enabled))
            .collect::<Vec<_>>(),
        [
            (0, "0 pt", false),
            (6, "6 pt", false),
            (12, "12 pt", false),
            (18, "18 pt", false),
            (24, "24 pt", false),
            (31, "31 pt", false),
        ]
    );
    assert!(
        state
            .section_border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("apply one first")),
        "{:?}",
        state.section_border_distance_reason
    );
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_distance_section(12).unwrap_err();
    assert!(err.contains("apply one first"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the refusal keeps the seeded redo");
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());

    // A dashed 3 pt red box on this
    // section at the standard 24 pt, a
    // green box on the second: the chips
    // stand enabled, no reason beside
    // them.
    assert!(v.apply_page_border_style_section("dashed").unwrap());
    assert!(v.apply_page_border_width_section(24).unwrap());
    assert!(v.apply_page_border_color_section(Some(0xC0_0000)).unwrap());
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.apply_page_border_color_section(Some(0x1A_7F37)).unwrap());
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let state = v.themes().unwrap();
    assert_eq!(state.section_border_distance_reason, None);
    assert!(
        state.section_border_distances.iter().all(|c| c.enabled),
        "a uniform visible box enables every distance"
    );
    assert_eq!(section_box(&mut v).space, 24.0);
    assert_eq!(
        sides(&mut v, 0, 24.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true)
    );

    // 12 pt: the distance alone moves on
    // this section — the whole section
    // beside the box stands exactly, the
    // second section's record exactly,
    // the selection unmoved — and the
    // lines paint at the 12 pt inset
    // here and nowhere on the other page.
    let section_before = (*v.session.doc.sections()[0].1).clone();
    let second = v.session.doc.sections()[1].1.page_borders;
    assert!(v.apply_page_border_distance_section(12).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 3.0, Some(0xC0_0000), 12.0)
    );
    let mut expected = section_before.clone();
    if let Some(borders) = &mut expected.page_borders {
        for line in [
            &mut borders.top,
            &mut borders.left,
            &mut borders.bottom,
            &mut borders.right,
        ]
        .into_iter()
        .flatten()
        {
            line.space = 12.0;
        }
    }
    assert_eq!(
        *v.session.doc.sections()[0].1,
        expected,
        "the section stands exactly as left, distance alone moved"
    );
    assert_eq!(v.session.doc.sections()[1].1.page_borders, second);
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(
        sides(&mut v, 0, 12.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "the red dashed box paints at 12 pt on the caret section's page"
    );
    assert_eq!(
        sides(&mut v, 0, 24.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (false, false, false, false),
        "no red dashed line still paints at the old 24 pt inset"
    );
    assert_eq!(
        sides(&mut v, 1, 12.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (false, false, false, false),
        "no red dashed line paints on the other section's page"
    );
    assert_eq!(
        sides(&mut v, 1, 24.0, LineStroke::Solid, 1.0, 0x1A_7F37),
        (true, true, true, true),
        "the second section still paints its green box at 24 pt"
    );

    // One undo step restores the 24 pt
    // distance; redo lays it at 12 again.
    v.undo().unwrap();
    assert_eq!(section_box(&mut v).space, 24.0);
    v.redo().unwrap();
    assert_eq!(section_box(&mut v).space, 12.0);

    // The standing distance re-clicked is
    // a no-op keeping redo.
    assert!(v.apply_page_border_distance_section(18).unwrap());
    v.undo().unwrap();
    assert_eq!(section_box(&mut v).space, 12.0);
    let revision = v.content_revision();
    assert!(!v.apply_page_border_distance_section(12).unwrap());
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "standing section distance keeps redo");
    v.redo().unwrap();
    assert_eq!(section_box(&mut v).space, 18.0);
    assert!(v.apply_page_border_distance_section(12).unwrap());

    // The ends of the offered list paint
    // where they stand: 0 pt at the page
    // edge itself, 31 pt at the engine
    // check's own far end.
    assert!(v.apply_page_border_distance_section(0).unwrap());
    assert_eq!(section_box(&mut v).space, 0.0);
    assert_eq!(
        sides(&mut v, 0, 0.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "the box paints at the page edge at 0 pt"
    );
    assert!(v.apply_page_border_distance_section(31).unwrap());
    assert_eq!(
        sides(&mut v, 0, 31.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
        (true, true, true, true),
        "the box paints at 31 pt"
    );
    assert!(v.apply_page_border_distance_section(12).unwrap());

    // Save/reopen: the per-section
    // distance is document state,
    // standing and painting section by
    // section — 12 pt here beside 24 pt
    // there, so a writer collapsing the
    // distance to the standard inset on
    // one section cannot pass.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch63-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-section-distance.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    reopened.nav("caret.docStart", false).unwrap();
    assert_eq!(section_box(&mut reopened).space, 12.0);
    assert_eq!(
        sides(
            &mut reopened,
            0,
            12.0,
            LineStroke::BorderDashed,
            3.0,
            0xC0_0000
        ),
        (true, true, true, true),
        "the reopened first section paints red dashed at 12 pt"
    );
    reopened.nav("caret.docEnd", false).unwrap();
    assert_eq!(section_box(&mut reopened).space, 24.0);
    assert_eq!(
        sides(&mut reopened, 1, 24.0, LineStroke::Solid, 1.0, 0x1A_7F37),
        (true, true, true, true),
        "the reopened second section paints green at 24 pt"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // A distance the panel does not offer
    // refuses with nothing changed,
    // however plausible — the engine
    // check alone would keep any whole
    // point in 0–31.
    let revision = v.content_revision();
    for pt in [10, 32, 100] {
        let err = v.apply_page_border_distance_section(pt).unwrap_err();
        assert!(err.contains("not a page border distance"), "{pt}: {err}");
        assert!(err.contains("nothing changed"), "{pt}: {err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert_eq!(section_box(&mut v).space, 12.0);

    // An imported box at an unoffered
    // distance stands as stored and
    // matches no chip; a picked distance
    // then moves alone beside its
    // compound style, unoffered width,
    // and imported colour, exactly.
    let end = v.session.doc.sections()[0].0;
    let imported = Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 2.0,
        color: Some(Rgb(0x12, 0x3A, 0xBC)),
        space: 10.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(imported);
    let state = v.themes().unwrap();
    assert_eq!(state.section_border_distance_reason, None);
    assert_eq!(section_box(&mut v).space, 10.0);
    assert!(v.apply_page_border_distance_section(18).unwrap());
    let box_ = section_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("thinThickSmallGap", 2.0, Some(0x12_3ABC), 18.0),
        "the imported line stands exactly beside the moved distance"
    );
    assert_eq!(v.session.doc.sections()[1].1.page_borders, second);

    // Per-side, inner, and invisible
    // records on the caret section disable
    // the chips with their reason and
    // refuse the act, record exact.
    let line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 24.0,
    };
    for (record, reason) in [
        (
            Borders {
                bottom: None,
                ..Borders::box_(line)
            },
            "per-side borders stand",
        ),
        (
            Borders {
                between: Some(line),
                ..Borders::box_(line)
            },
            "inner borders stand",
        ),
        (
            Borders::box_(Border {
                style: BorderStyle::None,
                ..line
            }),
            "paints nothing",
        ),
    ] {
        v.session.doc.section_mut(end).page_borders = Some(record);
        let state = v.themes().unwrap();
        assert!(
            state.section_border_distances.iter().all(|c| !c.enabled),
            "{reason}: chips disabled"
        );
        assert!(
            state
                .section_border_distance_reason
                .as_deref()
                .is_some_and(|standing| standing.contains(reason)),
            "{reason}: {:?}",
            state.section_border_distance_reason
        );
        let revision = v.content_revision();
        let err = v.apply_page_border_distance_section(12).unwrap_err();
        assert!(err.contains(reason), "{err}");
        assert!(err.contains("nothing changed"), "{err}");
        assert_eq!(v.content_revision(), revision);
        assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(record));
    }

    // A box the engine page-setup check
    // would move beside the distance — a
    // 12 pt width it would clamp to 6 —
    // disables the chips and refuses,
    // never silently canonicalized; the
    // checked distance re-clicked still
    // preserves it whole, keeping redo.
    let wide = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 12.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    });
    v.session.doc.section_mut(end).page_borders = Some(wide);
    let state = v.themes().unwrap();
    assert!(state.section_border_distances.iter().all(|c| !c.enabled));
    assert!(
        state
            .section_border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("page-setup check would move")),
        "{:?}",
        state.section_border_distance_reason
    );
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the checked re-click");
    let revision = v.content_revision();
    assert!(
        !v.apply_page_border_distance_section(24).unwrap(),
        "the checked distance re-clicked is a no-op"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the checked re-click keeps the seeded redo");
    assert_eq!(
        v.session.doc.sections()[0].1.page_borders,
        Some(wide),
        "the imported width stands exactly"
    );
    let err = v.apply_page_border_distance_section(12).unwrap_err();
    assert!(err.contains("page-setup check would move"), "{err}");
    assert!(v.can_redo(), "the refusal keeps the seeded redo");
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());

    // A section value beside the box the
    // check would move — a gutter past
    // its range — refuses the same way,
    // the gutter standing exactly.
    v.session.doc.section_mut(end).page_borders = Some(imported);
    v.session.doc.section_mut(end).gutter = 2000.0;
    let err = v.apply_page_border_distance_section(12).unwrap_err();
    assert!(err.contains("page-setup check would move"), "{err}");
    assert_eq!(v.session.doc.sections()[0].1.gutter, 2000.0);
    assert_eq!(v.session.doc.sections()[0].1.page_borders, Some(imported));
    v.session.doc.section_mut(end).gutter = 0.0;

    // A single custom column width, each
    // value in range, is a normalization
    // the check would still move — it
    // clears a lone width and clamps the
    // count — so the chips stand disabled
    // and the act refuses before dispatch,
    // the whole section exact and a
    // seeded redo standing (Dot PR #80
    // P3).
    v.session.doc.section_mut(end).columns.widths = vec![(240.0, 18.0)];
    let section_standing = (*v.session.doc.sections()[0].1).clone();
    let state = v.themes().unwrap();
    assert!(state.section_border_distances.iter().all(|c| !c.enabled));
    assert!(
        state
            .section_border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("page-setup check would move")),
        "{:?}",
        state.section_border_distance_reason
    );
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_distance_section(12).unwrap_err();
    assert!(err.contains("page-setup check would move"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the refusal keeps the seeded redo");
    assert_eq!(
        *v.session.doc.sections()[0].1,
        section_standing,
        "the complete section stands exactly, lone column width included"
    );
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());
    v.session.doc.section_mut(end).columns.widths.clear();

    // A selection spanning sections
    // disables the chips and refuses: the
    // engine page-setup act would replace
    // every section it touches with the
    // handed one, and a distance here
    // moves this section alone.
    assert!(v.apply_page_border_distance_section(12).unwrap());
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.docEnd", true).unwrap();
    let state = v.themes().unwrap();
    assert!(state.section_border_distances.iter().all(|c| !c.enabled));
    assert!(
        state
            .section_border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("selection spans sections")),
        "{:?}",
        state.section_border_distance_reason
    );
    let revision = v.content_revision();
    let err = v.apply_page_border_distance_section(18).unwrap_err();
    assert!(err.contains("selection spans sections"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert_eq!(v.session.doc.sections()[1].1.page_borders, second);
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.themes().unwrap().section_border_distance_reason, None);

    // A standing distance is a no-op even
    // where another section carries an
    // unchanged non-finite record, and a
    // real distance act beside the NaN
    // record moves the caret section
    // alone, the hostile record unmoved
    // bit for bit.
    let end2 = v.session.doc.sections()[1].0;
    v.session.doc.section_mut(end2).page_borders = Some(Borders::box_(Border {
        style: BorderStyle::Single,
        width: f32::NAN,
        color: None,
        space: 24.0,
    }));
    assert!(v.apply_page_color(Some(0xFF_F2CC)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded beside the NaN record");
    let revision = v.content_revision();
    assert!(
        !v.apply_page_border_distance_section(12).unwrap(),
        "the standing distance on this section is a no-op"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the no-op keeps the seeded redo");
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());
    assert!(v.apply_page_border_distance_section(6).unwrap());
    let record = v.session.doc.sections()[1]
        .1
        .page_borders
        .expect("record stands");
    assert_eq!(
        record.top.map(|line| line.width.to_bits()),
        Some(f32::NAN.to_bits()),
        "the other section's NaN record stands bit for bit"
    );
    assert_eq!(section_box(&mut v).space, 6.0);
    v.session.doc.section_mut(end2).page_borders = second;

    // A caret in a header the two sections
    // share, on the second section's page,
    // lays the second section's box at
    // the distance alone.
    let mut headed = view("Front section.\nBody section.");
    headed.nav("caret.paraDown", false).unwrap();
    headed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    headed.nav("caret.docStart", false).unwrap();
    assert!(headed.apply_page_borders_section(true).unwrap());
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    headed.insert_text("Shared head").unwrap();
    headed.close_header_footer().unwrap();
    headed.nav("caret.docEnd", false).unwrap();
    assert!(headed.apply_page_borders_section(true).unwrap());
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert_eq!(
        (
            headed.themes().unwrap().caret_section_index,
            headed.themes().unwrap().caret_section_count
        ),
        (1, 2)
    );
    assert_eq!(
        headed.themes().unwrap().section_border_distance_reason,
        None
    );
    assert!(headed.apply_page_border_distance_section(12).unwrap());
    assert_eq!(
        headed.session.doc.sections()[0].1.page_borders,
        Some(Borders::box_(Border {
            style: BorderStyle::Single,
            width: 1.0,
            color: None,
            space: 24.0,
        })),
        "the first section's box stands at 24 pt"
    );
    assert_eq!(
        sides(&mut headed, 1, 12.0, LineStroke::Solid, 1.0, 0x00_0000),
        (true, true, true, true),
        "the second section's box paints at 12 pt from the header caret"
    );
    assert_eq!(
        sides(&mut headed, 0, 24.0, LineStroke::Solid, 1.0, 0x00_0000),
        (true, true, true, true)
    );

    // A protected document refuses a
    // distance with nothing changed —
    // over a seeded redo entry, which the
    // refusal keeps standing and
    // reappliable.
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the protected refusal");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    let err = v.apply_page_border_distance_section(18).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the protected refusal keeps the seeded redo");
    assert_eq!(section_box(&mut v).space, 6.0);
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xE2_EFDA));
}

#[test]
fn page_border_distance_paints_at_the_inset_on_every_section() {
    // Batch 64 (engine `layout.pageSetup`
    // whole section handed each section in
    // turn — `design.pageBorders` lays
    // every box 24 pt out and takes no
    // distance, and one page setup over a
    // spanning selection would replace
    // every section it touches with the
    // handed one): the whole document's
    // uniform box takes an offered
    // distance from the page edge, the
    // distance alone moving on every
    // section — style, width, recorded
    // colour, and each whole section
    // beside the box stand exactly,
    // differing setups included — and the
    // consumer is the page: the scene
    // lines stand at that inset on every
    // section's pages.
    use crate::page_scene::LineStroke;
    use wordcraft_engine::doc::props::{Border, BorderStyle, Borders, Rgb};
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    assert_eq!(v.session.doc.sections().len(), 2);
    // The second section's setup differs
    // from the first: a whole-document
    // distance that handed one section to
    // a spanning page setup would
    // homogenize it away.
    let end2 = v.session.doc.sections()[1].0;
    v.session.doc.section_mut(end2).margin_top = 36.0;
    v.session.doc.section_mut(end2).margin_left = 54.0;
    // The four sides as they paint on a
    // page at one inset, in this stroke
    // at this width in this colour —
    // bound to each side's own span (the
    // batch 63 oracle on every page), so
    // a box painting at the old distance,
    // or on one section alone, cannot
    // pass.
    let sides = |v: &mut DocumentView,
                 page: usize,
                 inset: f32,
                 stroke: LineStroke,
                 width: f32,
                 rgb: u32| {
        let (page_w, page_h) = v.page_size(page);
        let scene = v.scene(page).expect("page scene");
        let tol = 2.0 + width / 2.0;
        let painted = |line: &crate::page_scene::LineSeg| {
            line.stroke == stroke
                && (line.width - width).abs() < 0.01
                && ((u32::from(line.color.r) << 16)
                    | (u32::from(line.color.g) << 8)
                    | u32::from(line.color.b))
                    == rgb
        };
        let vertical = |x: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.x0 - x).abs() < tol
                    && (line.x1 - x).abs() < tol
                    && (line.y0.min(line.y1) - inset).abs() < tol
                    && (line.y0.max(line.y1) - (page_h - inset)).abs() < tol
            })
        };
        let horizontal = |y: f32| {
            scene.lines().any(|line| {
                painted(line)
                    && (line.y0 - y).abs() < tol
                    && (line.y1 - y).abs() < tol
                    && (line.x0.min(line.x1) - inset).abs() < tol
                    && (line.x0.max(line.x1) - (page_w - inset)).abs() < tol
            })
        };
        (
            vertical(inset),
            vertical(page_w - inset),
            horizontal(inset),
            horizontal(page_h - inset),
        )
    };
    let whole_box = |v: &mut DocumentView| v.themes().unwrap().border_standing.expect("box stands");
    let sections_exact =
        |v: &DocumentView, expected: &[wordcraft_engine::doc::section::SectionProps]| {
            v.session
                .doc
                .sections()
                .iter()
                .zip(expected)
                .all(|((_, section), expected)| *section == expected)
        };

    // No box on the document: the chips
    // stand disabled with their reason,
    // and the act refuses with it,
    // keeping a seeded redo.
    let state = v.themes().unwrap();
    assert_eq!(
        state
            .border_distances
            .iter()
            .map(|c| (c.pt, c.label.as_str(), c.enabled))
            .collect::<Vec<_>>(),
        [
            (0, "0 pt", false),
            (6, "6 pt", false),
            (12, "12 pt", false),
            (18, "18 pt", false),
            (24, "24 pt", false),
            (31, "31 pt", false),
        ]
    );
    assert!(
        state
            .border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("apply one first")),
        "{:?}",
        state.border_distance_reason
    );
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_distance(12).unwrap_err();
    assert!(err.contains("apply one first"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the refusal keeps the seeded redo");
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());

    // A dashed 3 pt red box on every
    // section at the standard 24 pt: the
    // chips stand enabled, no reason
    // beside them.
    assert!(v.apply_page_border_style("dashed").unwrap());
    assert!(v.apply_page_border_width(24).unwrap());
    assert!(v.apply_page_border_color(Some(0xC0_0000)).unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.border_distance_reason, None);
    assert!(
        state.border_distances.iter().all(|c| c.enabled),
        "a uniform visible box enables every distance"
    );
    assert_eq!(whole_box(&mut v).space, 24.0);

    // 12 pt under a selection spanning
    // both sections: the distance alone
    // moves on every section — each whole
    // section beside the box stands
    // exactly, the second section's
    // differing margins included, the
    // spanning selection unmoved — and
    // the lines paint at the 12 pt inset
    // on both pages, nowhere at 24 pt.
    let before: Vec<_> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(_, section)| (*section).clone())
        .collect();
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.docEnd", true).unwrap();
    let selection = v.session.sel.clone();
    v.session.also_selected = vec![Pos::body(0, 0), Pos::body(1, 0)];
    assert!(v.apply_page_border_distance(12).unwrap());
    assert_eq!(v.session.sel, selection, "the spanning selection stands");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0), Pos::body(1, 0)],
        "the secondary selection stands beside it"
    );
    v.session.also_selected.clear();
    let box_ = whole_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("dashed", 3.0, Some(0xC0_0000), 12.0)
    );
    let mut expected = before.clone();
    for section in &mut expected {
        if let Some(borders) = &mut section.page_borders {
            for line in [
                &mut borders.top,
                &mut borders.left,
                &mut borders.bottom,
                &mut borders.right,
            ]
            .into_iter()
            .flatten()
            {
                line.space = 12.0;
            }
        }
    }
    assert!(
        sections_exact(&v, &expected),
        "every section stands exactly as left, distance alone moved"
    );
    for page in [0, 1] {
        assert_eq!(
            sides(&mut v, page, 12.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
            (true, true, true, true),
            "the red dashed box paints at 12 pt on page {page}"
        );
        assert_eq!(
            sides(&mut v, page, 24.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
            (false, false, false, false),
            "no red dashed line still paints at 24 pt on page {page}"
        );
    }

    // One undo step restores the 24 pt
    // distance on every section and the
    // spanning selection the act found;
    // redo lays it at 12 again, selection
    // standing.
    v.undo().unwrap();
    assert_eq!(whole_box(&mut v).space, 24.0);
    assert!(sections_exact(&v, &before), "undo restores every section");
    assert_eq!(v.session.sel, selection, "undo restores the selection");
    v.redo().unwrap();
    assert_eq!(whole_box(&mut v).space, 12.0);
    assert_eq!(v.session.sel, selection, "redo keeps the selection");

    // The standing distance re-clicked is
    // a no-op keeping redo.
    assert!(v.apply_page_border_distance(18).unwrap());
    v.undo().unwrap();
    assert_eq!(whole_box(&mut v).space, 12.0);
    let revision = v.content_revision();
    assert!(!v.apply_page_border_distance(12).unwrap());
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "standing whole distance keeps redo");
    v.redo().unwrap();
    assert_eq!(whole_box(&mut v).space, 18.0);
    assert!(v.apply_page_border_distance(12).unwrap());

    // The ends of the offered list paint
    // where they stand on every page:
    // 0 pt at the page edge itself, 31 pt
    // at the engine check's far end.
    assert!(v.apply_page_border_distance(0).unwrap());
    for page in [0, 1] {
        assert_eq!(
            sides(&mut v, page, 0.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
            (true, true, true, true),
            "the box paints at the page edge on page {page}"
        );
    }
    assert!(v.apply_page_border_distance(31).unwrap());
    for page in [0, 1] {
        assert_eq!(
            sides(&mut v, page, 31.0, LineStroke::BorderDashed, 3.0, 0xC0_0000),
            (true, true, true, true),
            "the box paints at 31 pt on page {page}"
        );
    }
    assert!(v.apply_page_border_distance(12).unwrap());

    // Save/reopen: the whole-document
    // distance is document state,
    // standing and painting on every
    // section — a writer collapsing the
    // distance to the standard inset on
    // either section cannot pass.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch64-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page-border-distance-whole.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(whole_box(&mut reopened).space, 12.0);
    for page in [0, 1] {
        assert_eq!(
            sides(
                &mut reopened,
                page,
                12.0,
                LineStroke::BorderDashed,
                3.0,
                0xC0_0000
            ),
            (true, true, true, true),
            "the reopened box paints at 12 pt on page {page}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);

    // A distance the panel does not offer
    // refuses with nothing changed,
    // however plausible.
    let revision = v.content_revision();
    for pt in [10, 32, 100] {
        let err = v.apply_page_border_distance(pt).unwrap_err();
        assert!(err.contains("not a page border distance"), "{pt}: {err}");
        assert!(err.contains("nothing changed"), "{pt}: {err}");
    }
    assert_eq!(v.content_revision(), revision);
    assert_eq!(whole_box(&mut v).space, 12.0);

    // An imported box at an unoffered
    // distance on every section stands as
    // stored and matches no chip; a picked
    // distance then moves alone beside its
    // compound style, unoffered width, and
    // imported colour, exactly, on every
    // section.
    let imported = Borders::box_(Border {
        style: BorderStyle::ThinThickSmallGap,
        width: 2.0,
        color: Some(Rgb(0x12, 0x3A, 0xBC)),
        space: 10.0,
    });
    let ends: Vec<usize> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(end, _)| *end)
        .collect();
    for end in ends {
        v.session.doc.section_mut(end).page_borders = Some(imported);
    }
    let state = v.themes().unwrap();
    assert_eq!(state.border_distance_reason, None);
    assert_eq!(whole_box(&mut v).space, 10.0);
    assert!(v.apply_page_border_distance(18).unwrap());
    let box_ = whole_box(&mut v);
    assert_eq!(
        (box_.style.as_str(), box_.width, box_.color, box_.space),
        ("thinThickSmallGap", 2.0, Some(0x12_3ABC), 18.0),
        "the imported line stands exactly beside the moved distance"
    );
    assert_eq!(v.session.doc.sections()[1].1.margin_top, 36.0);
    assert_eq!(v.session.doc.sections()[1].1.margin_left, 54.0);

    // Per-side, inner, invisible, and
    // mixed records disable the chips with
    // their reason and refuse the act,
    // every record exact.
    let line = Border {
        style: BorderStyle::Dashed,
        width: 2.0,
        color: None,
        space: 24.0,
    };
    for (record, reason) in [
        (
            Borders {
                bottom: None,
                ..Borders::box_(line)
            },
            "per-side borders stand",
        ),
        (
            Borders {
                between: Some(line),
                ..Borders::box_(line)
            },
            "inner borders stand",
        ),
        (
            Borders::box_(Border {
                style: BorderStyle::None,
                ..line
            }),
            "paints nothing",
        ),
    ] {
        let ends: Vec<usize> = v
            .session
            .doc
            .sections()
            .iter()
            .map(|(end, _)| *end)
            .collect();
        for end in ends {
            v.session.doc.section_mut(end).page_borders = Some(record);
        }
        let state = v.themes().unwrap();
        assert!(
            state.border_distances.iter().all(|c| !c.enabled),
            "{reason}: chips disabled"
        );
        assert!(
            state
                .border_distance_reason
                .as_deref()
                .is_some_and(|standing| standing.contains(reason)),
            "{reason}: {:?}",
            state.border_distance_reason
        );
        let revision = v.content_revision();
        let err = v.apply_page_border_distance(12).unwrap_err();
        assert!(err.contains(reason), "{err}");
        assert!(err.contains("nothing changed"), "{err}");
        assert_eq!(v.content_revision(), revision);
        assert!(
            v.session
                .doc
                .sections()
                .iter()
                .all(|(_, s)| s.page_borders == Some(record)),
            "{reason}: every record exact"
        );
    }
    // Mixed: one section's box beside
    // another's differing box.
    let ends: Vec<usize> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(end, _)| *end)
        .collect();
    for end in ends {
        v.session.doc.section_mut(end).page_borders = Some(Borders::box_(line));
    }
    v.session.doc.section_mut(end2).page_borders = Some(Borders::box_(Border {
        color: Some(Rgb(0x1A, 0x7F, 0x37)),
        ..line
    }));
    let state = v.themes().unwrap();
    assert!(state.border_distances.iter().all(|c| !c.enabled));
    assert!(
        state
            .border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("borders differ")),
        "{:?}",
        state.border_distance_reason
    );
    let err = v.apply_page_border_distance(12).unwrap_err();
    assert!(err.contains("borders differ"), "{err}");
    let ends: Vec<usize> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(end, _)| *end)
        .collect();
    for end in ends {
        v.session.doc.section_mut(end).page_borders = Some(imported);
    }
    assert!(v.apply_page_border_distance(12).unwrap());

    // A box the engine page-setup check
    // would move beside the distance — a
    // 12 pt width it would clamp to 6 —
    // disables the chips and refuses on
    // every section, never silently
    // canonicalized; the checked distance
    // re-clicked still preserves it whole,
    // keeping redo.
    let wide = Borders::box_(Border {
        style: BorderStyle::Dashed,
        width: 12.0,
        color: Some(Rgb(0xC0, 0x00, 0x00)),
        space: 24.0,
    });
    let ends: Vec<usize> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(end, _)| *end)
        .collect();
    for end in ends {
        v.session.doc.section_mut(end).page_borders = Some(wide);
    }
    let state = v.themes().unwrap();
    assert!(state.border_distances.iter().all(|c| !c.enabled));
    assert!(
        state
            .border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("page-setup check would move")),
        "{:?}",
        state.border_distance_reason
    );
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the checked re-click");
    let revision = v.content_revision();
    assert!(
        !v.apply_page_border_distance(24).unwrap(),
        "the checked distance re-clicked is a no-op"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the checked re-click keeps the seeded redo");
    assert!(
        v.session
            .doc
            .sections()
            .iter()
            .all(|(_, s)| s.page_borders == Some(wide)),
        "the imported width stands exactly on every section"
    );
    let err = v.apply_page_border_distance(12).unwrap_err();
    assert!(err.contains("page-setup check would move"), "{err}");
    assert!(v.can_redo(), "the refusal keeps the seeded redo");
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());

    // A value beside the box on the
    // second section alone that the check
    // would move — a gutter past its
    // range, then a single custom column
    // width it would clear — refuses the
    // whole act atomically: the first
    // section never stands already laid
    // at the distance beside the refused
    // second, and a seeded redo stands.
    let ends: Vec<usize> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(end, _)| *end)
        .collect();
    for end in ends {
        v.session.doc.section_mut(end).page_borders = Some(imported);
    }
    v.session.doc.section_mut(end2).gutter = 2000.0;
    let standing_sections: Vec<_> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(_, section)| (*section).clone())
        .collect();
    let err = v.apply_page_border_distance(12).unwrap_err();
    assert!(err.contains("page-setup check would move"), "{err}");
    assert!(
        sections_exact(&v, &standing_sections),
        "the refusal is atomic: no section moved"
    );
    v.session.doc.section_mut(end2).gutter = 0.0;
    v.session.doc.section_mut(end2).columns.widths = vec![(240.0, 18.0)];
    let standing_sections: Vec<_> = v
        .session
        .doc
        .sections()
        .iter()
        .map(|(_, section)| (*section).clone())
        .collect();
    let state = v.themes().unwrap();
    assert!(state.border_distances.iter().all(|c| !c.enabled));
    assert!(v.apply_page_color(Some(0xDE_EAF6)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the atomic refusal");
    let revision = v.content_revision();
    let err = v.apply_page_border_distance(12).unwrap_err();
    assert!(err.contains("page-setup check would move"), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the atomic refusal keeps the seeded redo");
    assert!(
        sections_exact(&v, &standing_sections),
        "every section exact, lone column width included"
    );
    v.redo().unwrap();
    assert!(v.apply_page_color(None).unwrap());
    v.session.doc.section_mut(end2).columns.widths.clear();
    assert!(v.apply_page_border_distance(12).unwrap());

    // A caret in a header the two sections
    // share, on the second section's page,
    // lays every section's box at the
    // distance, the header caret standing
    // where it stood.
    let mut headed = view("Front section.\nBody section.");
    headed.nav("caret.paraDown", false).unwrap();
    headed
        .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    headed.nav("caret.docStart", false).unwrap();
    assert!(headed.apply_page_borders(true).unwrap());
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    headed.insert_text("Shared head").unwrap();
    headed.close_header_footer().unwrap();
    headed.nav("caret.docEnd", false).unwrap();
    headed.edit_header_footer(HeaderFooterKind::Header).unwrap();
    assert_eq!(
        (
            headed.themes().unwrap().caret_section_index,
            headed.themes().unwrap().caret_section_count
        ),
        (1, 2)
    );
    assert_eq!(headed.themes().unwrap().border_distance_reason, None);
    let header_selection = headed.session.sel.clone();
    assert!(headed.apply_page_border_distance(12).unwrap());
    assert_eq!(
        headed.session.sel, header_selection,
        "the header caret stands where it stood"
    );
    for page in [0, 1] {
        assert_eq!(
            sides(&mut headed, page, 12.0, LineStroke::Solid, 1.0, 0x00_0000),
            (true, true, true, true),
            "every section paints at 12 pt from the header caret, page {page}"
        );
    }

    // Explicitly non-recordable, and out
    // of Repeat (Dot PR #81 P2): a
    // recording would keep the full
    // section payloads without the
    // caret re-seats, and replay over a
    // spanning selection could lay one
    // section's whole setup over both.
    // While a recording stands the
    // chips disable with the reason and
    // the act refuses; the stopped
    // macro carries no step, and
    // replaying it over a spanning
    // selection moves no margin.
    let sections_before: Vec<_> = v
        .session
        .doc
        .sections()
        .into_iter()
        .map(|(_, section)| section.clone())
        .collect();
    v.start_recording_macro("Distance").unwrap();
    let state = v.themes().unwrap();
    assert!(
        state
            .border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("a macro is recording")),
        "{:?}",
        state.border_distance_reason
    );
    assert!(state.border_distances.iter().all(|chip| !chip.enabled));
    let err = v.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("a macro is recording"), "{err}");
    assert_eq!(
        v.session
            .doc
            .sections()
            .into_iter()
            .map(|(_, section)| section.clone())
            .collect::<Vec<_>>(),
        sections_before,
        "the recording refusal moved no section"
    );
    let report = v.stop_recording_macro().unwrap();
    assert_eq!(report.steps, 0, "nothing was recorded");
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.docEnd", true).unwrap();
    let row = v
        .macros_state()
        .unwrap()
        .macros
        .into_iter()
        .find(|row| row.name == "Distance")
        .unwrap();
    v.run_macro(&row).unwrap();
    assert_eq!(
        v.session
            .doc
            .sections()
            .into_iter()
            .map(|(_, section)| section.clone())
            .collect::<Vec<_>>(),
        sections_before,
        "replay over a spanning selection lays no section over another"
    );
    // Repeat keeps the command it found:
    // the act's own page setups never
    // stand as the repeatable command.
    v.session.last_command = Some((
        "design.pageColor".to_string(),
        serde_json::json!({ "color": "FFFF00" }),
    ));
    let last_before = v.session.last_command.clone();
    assert!(v.apply_page_border_distance(18).unwrap());
    assert_eq!(
        v.session.last_command, last_before,
        "the distance act leaves Repeat as it found it"
    );
    v.session
        .run("edit.repeat", &serde_json::json!({}))
        .unwrap();
    let sections_now: Vec<_> = v
        .session
        .doc
        .sections()
        .into_iter()
        .map(|(_, section)| section.clone())
        .collect();
    assert_eq!(sections_now[0].margin_top, sections_before[0].margin_top);
    assert_eq!(sections_now[1].margin_top, 36.0);
    assert_eq!(sections_now[1].margin_left, 54.0);
    assert!(v.apply_page_border_distance(12).unwrap());

    // A final section sharing the last
    // paragraph's end with the section
    // before it has no block a page setup
    // could move alone: the chips stand
    // disabled with that reason and the
    // act refuses, records exact — never
    // a caret re-seated for it naming the
    // earlier section instead.
    let mut phantom = view("Only section.");
    assert!(phantom.apply_page_borders(true).unwrap());
    let last = phantom.session.doc.sections()[0].1.clone();
    match std::sync::Arc::make_mut(phantom.session.doc.body.last_mut().unwrap()) {
        wordcraft_engine::doc::Block::Para(p) => p.section = Some(Box::new(last)),
        _ => panic!("paragraph stands"),
    }
    assert_eq!(phantom.session.doc.sections().len(), 2);
    let state = phantom.themes().unwrap();
    assert!(state.border_distances.iter().all(|c| !c.enabled));
    assert!(
        state
            .border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("no block of its own")),
        "{:?}",
        state.border_distance_reason
    );
    let err = phantom.apply_page_border_distance(12).unwrap_err();
    assert!(err.contains("no block of its own"), "{err}");
    assert!(
        phantom.session.doc.sections().iter().all(|(_, s)| s
            .page_borders
            .is_some_and(|b| b.top.is_some_and(|l| l.space == 24.0))),
        "both records stand at 24 pt"
    );

    // A protected document refuses a
    // distance with nothing changed on
    // any section — over a seeded redo
    // entry, which the refusal keeps
    // standing and reappliable, the
    // selection standing.
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(2, 2);
    let selection = v.session.sel.clone();
    assert!(v.apply_page_color(Some(0xE2_EFDA)).unwrap());
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded before the protected refusal");
    v.session.doc.settings.protection = Some("readOnly".into());
    // A secondary selection stands beside
    // the primary one (Dot PR #81 P2):
    // the snapshot rollback clears it, so
    // the refusal must stand it back
    // after the rollback, not before.
    v.session.also_selected = vec![Pos::body(0, 0), Pos::body(1, 0)];
    let revision = v.content_revision();
    let err = v.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(v.content_revision(), revision);
    assert!(v.can_redo(), "the protected refusal keeps the seeded redo");
    assert_eq!(whole_box(&mut v).space, 12.0);
    assert_eq!(v.session.sel, selection, "the selection stands");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0), Pos::body(1, 0)],
        "the secondary selection stands through the refusal"
    );
    v.session.doc.settings.protection = None;
    v.redo().unwrap();
    assert_eq!(v.themes().unwrap().page_color, Some(0xE2_EFDA));

    // Formatting waiting at the caret
    // fails closed (Dot PR #81 P2):
    // Backspace carries the deleted
    // character's formatting anchored
    // at the caret, the synthetic
    // section-start carets would drop
    // the anchor, and handing the
    // props back unanchored would let
    // them leak to a click elsewhere.
    // Every branch on a fresh
    // two-section fixture: the act
    // refuses with the reason, chips
    // disabled, box unmoved — then the
    // immediate replacement is bold,
    // and a click elsewhere types
    // regular. The click-elsewhere
    // branches isolate the raw
    // selection assignment itself
    // (Dot PR #81 P3): no navigation
    // command runs between the
    // refusal and the move, since
    // `caret.docStart` would clear the
    // pending formatting on its own
    // and a refusal that promoted the
    // bold to unanchored pending
    // would still pass. The click
    // point in the first paragraph is
    // captured before the carried
    // bold is seeded, so capturing it
    // cannot clear what it tests.
    let carried = || {
        let mut fresh = view("Regular paragraph.\nSecond paragraph.");
        fresh.nav("caret.paraDown", false).unwrap();
        fresh
            .run("layout.break", serde_json::json!({ "kind": "nextPage" }))
            .unwrap();
        assert_eq!(fresh.session.doc.sections().len(), 2);
        assert!(fresh.apply_page_borders(true).unwrap());
        assert!(fresh.apply_page_border_distance(12).unwrap());
        fresh.nav("caret.docStart", false).unwrap();
        fresh.nav("caret.right", false).unwrap();
        fresh.nav("caret.right", false).unwrap();
        let (page, rect) = fresh.caret_rect().expect("first paragraph caret");
        let point = (page, rect.x, rect.y + rect.h / 2.0);
        fresh.nav("caret.docEnd", false).unwrap();
        fresh.toggle_bold().unwrap();
        fresh.insert_text("B").unwrap();
        fresh.backspace().unwrap();
        assert!(
            fresh
                .session
                .waiting()
                .is_some_and(|props| props.bold == Some(true)),
            "bold waits anchored at the caret Backspace left"
        );
        let (page, rect) = fresh.caret_rect().expect("anchored caret");
        let anchor = (page, rect.x, rect.y + rect.h / 2.0);
        (fresh, point, anchor)
    };
    let (mut immediate, _, _) = carried();
    let state = immediate.themes().unwrap();
    assert!(
        state
            .border_distance_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("formatting is waiting")),
        "{:?}",
        state.border_distance_reason
    );
    assert!(state.border_distances.iter().all(|chip| !chip.enabled));
    let err = immediate.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("formatting is waiting"), "{err}");
    assert_eq!(whole_box(&mut immediate).space, 12.0);
    immediate.insert_text("R").unwrap();
    immediate.nav("caret.left", true).unwrap();
    assert!(
        immediate.format_state().bold,
        "the immediate replacement carries the deleted character's bold"
    );
    assert!(
        immediate.apply_page_border_distance(18).unwrap(),
        "typed, the distance lays"
    );
    // The actual single click the shell
    // dispatches (`click` count 1),
    // straight from the refusal: the
    // click drops the carried bold —
    // the engine's front-end selection
    // move, not a raw assignment — and
    // the character typed at the
    // clicked caret is regular.
    let (mut elsewhere, (page, x, y), _) = carried();
    let err = elsewhere.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("formatting is waiting"), "{err}");
    assert_eq!(whole_box(&mut elsewhere).space, 12.0);
    assert!(
        elsewhere.click(page, x + 0.1, y, 1, false),
        "single click lands in the first paragraph"
    );
    assert_eq!(elsewhere.paragraph_text(), "Regular paragraph.");
    assert_eq!(elsewhere.paragraph_selection_bytes(), (2, 2));
    assert!(
        elsewhere.session.waiting().is_none(),
        "the click elsewhere dropped the carried bold"
    );
    elsewhere.insert_text("X").unwrap();
    elsewhere.nav("caret.left", true).unwrap();
    assert!(
        !elsewhere.format_state().bold,
        "a single click elsewhere types regular — the carried bold does not leak"
    );
    // Clicking elsewhere and back does
    // not resurrect it (batch 65): the
    // raw assignment this replaced
    // left the anchor standing, so a
    // click back to the document end
    // typed bold again. Its own
    // fixture, no navigation command
    // anywhere in the branch.
    let (mut returned, (page, x, y), (anchor_page, anchor_x, anchor_y)) = carried();
    let err = returned.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("formatting is waiting"), "{err}");
    assert!(returned.click(page, x + 0.1, y, 1, false));
    assert_eq!(returned.paragraph_selection_bytes(), (2, 2));
    assert!(
        returned.click(anchor_page, anchor_x, anchor_y, 1, false),
        "single click back to the anchored caret"
    );
    assert_eq!(returned.paragraph_text(), "Second paragraph.");
    assert_eq!(
        returned.paragraph_selection_bytes(),
        ("Second paragraph.".len(), "Second paragraph.".len())
    );
    assert!(
        returned.session.waiting().is_none(),
        "coming back does not bring the carried bold back"
    );
    returned.insert_text("X").unwrap();
    returned.nav("caret.left", true).unwrap();
    assert!(
        !returned.format_state().bold,
        "clicking elsewhere and back types regular — no resurrection"
    );
    // The shell's other front-end move,
    // the input model's paragraph
    // selection bytes, isolated the
    // same way on its own fixture: no
    // navigation command first, the
    // carried bold dropped by the
    // assignment, assigning back to
    // the anchored offset does not
    // resurrect it, and the typed
    // character is regular.
    let (mut assigned, _, _) = carried();
    let err = assigned.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("formatting is waiting"), "{err}");
    assert_eq!(whole_box(&mut assigned).space, 12.0);
    assigned.set_paragraph_selection_bytes(2, 2);
    assert!(
        assigned.session.waiting().is_none(),
        "the assignment elsewhere dropped the carried bold"
    );
    assigned.insert_text("X").unwrap();
    assigned.nav("caret.left", true).unwrap();
    assert!(
        !assigned.format_state().bold,
        "a direct assignment elsewhere types regular — the carried bold does not leak"
    );
    let (mut reassigned, _, _) = carried();
    let err = reassigned.apply_page_border_distance(18).unwrap_err();
    assert!(err.contains("formatting is waiting"), "{err}");
    reassigned.set_paragraph_selection_bytes(2, 2);
    let end = "Second paragraph.".len();
    reassigned.set_paragraph_selection_bytes(end, end);
    assert!(
        reassigned.session.waiting().is_none(),
        "assigning back does not bring the carried bold back"
    );
    reassigned.insert_text("X").unwrap();
    reassigned.nav("caret.left", true).unwrap();
    assert!(
        !reassigned.format_state().bold,
        "assigning elsewhere and back types regular — no resurrection"
    );
}

#[test]
fn watermark_authored_size_stands_beside_every_act() {
    // Batch 55 (Dot PR #71 P3): an authored
    // watermark size — the box the text is
    // stretched to fill, not the engine's
    // default frame — stands in the record
    // the panel states, and survives a
    // text, layout, and colour act and
    // their undos whole. Every earlier
    // watermark test carried the default
    // frame, so a size reset beside an act
    // would have passed them all. The
    // consumer is the page: the slot the
    // ink paints in stands at the authored
    // box, level and turned.
    use crate::page_scene::{OpKind, SlotKind};
    let slot_rect = |v: &mut DocumentView| {
        let scene = v.scene(0).expect("page scene");
        match scene.ops.first().map(|op| &op.kind) {
            Some(OpKind::RasterSlot(slot)) if slot.kind == SlotKind::Watermark => {
                slot.rect.expect("watermark rect")
            }
            _ => panic!("watermark slot at z-index 0"),
        }
    };
    let mut v = view("Body text\nMore body");
    v.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "Custom".into(),
        font: "Georgia".into(),
        color: wordcraft_engine::doc::props::Rgb(0x12, 0x3A, 0xBC),
        diagonal: false,
        semitransparent: false,
        size: Some([240.0, 60.0]),
    });
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.size, Some([240.0, 60.0]));
    let rect = slot_rect(&mut v);
    assert!(
        (rect.w - 240.0).abs() < 1.0 && (rect.h - 60.0).abs() < 1.0,
        "the slot stands at the authored box, not the default frame: {rect:?}"
    );

    // A gallery text over it: the size
    // stands, and the longer text still
    // fills the authored box.
    assert!(v.apply_watermark(Some("CONFIDENTIAL")).unwrap());
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "CONFIDENTIAL");
    assert_eq!(standing.size, Some([240.0, 60.0]));
    let rect = slot_rect(&mut v);
    assert!(
        (rect.w - 240.0).abs() < 1.0 && (rect.h - 60.0).abs() < 1.0,
        "the longer text fills the authored box: {rect:?}"
    );

    // Layout and colour move alone beside
    // it; turned, the slot stands at the
    // authored box's diagonal extent.
    assert!(v.apply_watermark_layout(true).unwrap());
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert!(standing.diagonal);
    assert_eq!(standing.size, Some([240.0, 60.0]));
    let rect = slot_rect(&mut v);
    let extent = (240.0 + 60.0) * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rect.w - extent).abs() < 1.0 && (rect.h - extent).abs() < 1.0,
        "the turned slot stands at the authored extent: {rect:?} vs {extent}"
    );
    assert!(v.apply_watermark_color(0xC0_0000).unwrap());
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.color, 0xC0_0000);
    assert_eq!(standing.size, Some([240.0, 60.0]));

    // Undo walks each act back with the
    // size standing at every step; redo
    // replays them the same.
    v.undo().unwrap();
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.color, 0x12_3ABC);
    assert_eq!(standing.size, Some([240.0, 60.0]));
    v.undo().unwrap();
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert!(!standing.diagonal);
    assert_eq!(standing.size, Some([240.0, 60.0]));
    v.undo().unwrap();
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "Custom");
    assert_eq!(standing.size, Some([240.0, 60.0]));
    v.redo().unwrap();
    v.redo().unwrap();
    v.redo().unwrap();
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.text, "CONFIDENTIAL");
    assert!(standing.diagonal && standing.color == 0xC0_0000);
    assert_eq!(standing.size, Some([240.0, 60.0]));

    // Remove, then Undo restores it whole,
    // size included.
    assert!(v.apply_watermark(None).unwrap());
    assert_eq!(v.themes().unwrap().watermark, None);
    v.undo().unwrap();
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.size, Some([240.0, 60.0]));

    // Save/reopen: the authored size is
    // document state, standing whole.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch55-wm-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("watermark-size.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    let standing = reopened.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.size, Some([240.0, 60.0]));
    let rect = slot_rect(&mut reopened);
    let extent = (240.0 + 60.0) * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (rect.w - extent).abs() < 1.0,
        "the reopened slot stands at the authored extent: {rect:?}"
    );

    // A protected document refuses every
    // watermark act with the authored
    // record unmoved whole.
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    for err in [
        v.apply_watermark(Some("DRAFT")).unwrap_err(),
        v.apply_watermark(None).unwrap_err(),
        v.apply_watermark_layout(false).unwrap_err(),
        v.apply_watermark_color(0x2E_75B6).unwrap_err(),
    ] {
        assert!(err.contains("protected"), "{err}");
    }
    assert_eq!(v.content_revision(), revision);
    let standing = v.themes().unwrap().watermark.expect("stands");
    assert_eq!(standing.size, Some([240.0, 60.0]));
    v.session.doc.settings.protection = None;

    // A hostile size the frame ignores —
    // NaN across, negative down — stands
    // as stored beside each act, bit for
    // bit, and the page paints the
    // default frame meanwhile.
    let mut hostile = view("Body text");
    hostile.session.doc.settings.watermark = Some(wordcraft_engine::doc::Watermark {
        text: "Custom".into(),
        diagonal: false,
        size: Some([f32::NAN, -5.0]),
        ..Default::default()
    });
    let size_bits = |v: &mut DocumentView| {
        v.themes()
            .unwrap()
            .watermark
            .expect("stands")
            .size
            .map(|size| size.map(f32::to_bits))
    };
    let before = size_bits(&mut hostile);
    assert!(hostile.apply_watermark(Some("DRAFT")).unwrap());
    assert_eq!(size_bits(&mut hostile), before);
    assert!(hostile.apply_watermark_layout(true).unwrap());
    assert_eq!(size_bits(&mut hostile), before);
    assert!(hostile.apply_watermark_color(0xC0_0000).unwrap());
    assert_eq!(size_bits(&mut hostile), before);
    hostile.undo().unwrap();
    assert_eq!(size_bits(&mut hostile), before);
    let rect = slot_rect(&mut hostile);
    assert!(
        rect.w > 100.0 && rect.h > 100.0,
        "the default frame paints meanwhile: {rect:?}"
    );
}

#[test]
fn font_scale_steps_every_style_and_moves_the_layout() {
    // Batch 53 (engine
    // `design.scaleFontSizes`): the offered
    // steps move every style's size at
    // once — the scene glyphs paint at the
    // stepped sizes, direct run formatting
    // stands, and the row states the sizes
    // as they stand before and after.
    let mut v = view("A heading\nBody text\nDirect words");
    v.set_paragraph_selection_bytes(0, 0);
    v.set_para_style(ParaStyle::Heading1).unwrap();
    // Direct formatting on the third
    // paragraph's first word: 24 pt by hand.
    v.nav("caret.paraDown", false).unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.set_paragraph_selection_bytes(0, 6);
    v.set_font_size(24.0).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.set_paragraph_selection_bytes(0, 0);
    let selection = v.paragraph_selection_bytes();

    // A custom character style and a table
    // style part carry explicit sizes too:
    // the command moves those, unlike
    // paragraph spacing, which leaves
    // custom styles standing.
    let mut custom = wordcraft_engine::doc::Style {
        id: "Big".into(),
        name: "Big".into(),
        kind: wordcraft_engine::doc::StyleKind::Character,
        ..Default::default()
    };
    custom.chr.size = Some(20.0);
    custom.chr.size_cs = Some(22.0);
    let mut grid = wordcraft_engine::doc::Style {
        id: "Grid".into(),
        name: "Grid".into(),
        kind: wordcraft_engine::doc::StyleKind::Table,
        ..Default::default()
    };
    let mut parts = wordcraft_engine::doc::styles::TableStyleParts::default();
    parts.header_chr.size = Some(14.0);
    grid.table = Some(parts);
    std::sync::Arc::make_mut(&mut v.session.doc.styles)
        .styles
        .extend([custom, grid]);

    let state = v.themes().unwrap();
    assert_eq!(
        state
            .font_scales
            .iter()
            .map(|s| (s.delta, s.label.as_str()))
            .collect::<Vec<_>>(),
        [(-2, "-2 pt"), (-1, "-1 pt"), (1, "+1 pt"), (2, "+2 pt")]
    );
    assert_eq!(state.font_size_standing, "Normal 12 pt · Heading 1 20 pt");

    // Scene glyph sizes as they paint, bound
    // to the line and run that carry them
    // (Dot PR #70 P3): runs grouped by their
    // baseline, lines top to bottom, runs
    // left to right within a line — the
    // heading line, the body line, then the
    // direct words beside the words that
    // follow them at the body size. A bare
    // sorted set of sizes would pass with
    // the heading and body sizes swapped,
    // or the direct size on the wrong run;
    // this pairing cannot.
    let glyph_sizes = |v: &mut DocumentView| {
        let scene = v.scene(0).expect("first page scene");
        let mut runs: Vec<(f32, f32, f32)> = scene
            .glyph_runs()
            .filter_map(|run| {
                run.glyphs
                    .first()
                    .map(|(_, x, baseline)| (*baseline, *x, run.size))
            })
            .collect();
        runs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut lines: Vec<Vec<f32>> = Vec::new();
        let mut line_baseline: Option<f32> = None;
        for (baseline, _, size) in runs {
            if line_baseline.is_none_or(|standing| (baseline - standing).abs() > 0.5) {
                lines.push(Vec::new());
                line_baseline = Some(baseline);
            }
            // Consecutive runs at one size on
            // a line stand as that size once:
            // a font-fallback split inside the
            // heading is not a second size,
            // and the direct run beside the
            // body run still stands apart.
            let line = lines.last_mut().expect("line stands");
            if line.last() != Some(&size) {
                line.push(size);
            }
        }
        lines
    };
    assert_eq!(
        glyph_sizes(&mut v),
        [vec![20.0], vec![12.0], vec![24.0, 12.0]],
        "heading, body, and direct runs at their own sizes"
    );

    assert!(v.apply_font_scale(2).unwrap());
    let state = v.themes().unwrap();
    assert_eq!(state.font_size_standing, "Normal 14 pt · Heading 1 22 pt");
    assert_eq!(state.current, "Craft", "the theme name stands");
    assert_eq!(state.accent, Some(0x156082), "the accent stands");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "scaling does not move the selection"
    );
    // The consumer: body and heading glyphs
    // paint 2 pt larger; the direct 24 pt
    // words stand where the hand put them.
    assert_eq!(
        glyph_sizes(&mut v),
        [vec![22.0], vec![14.0], vec![24.0, 14.0]],
        "heading and body lines stepped, direct run standing"
    );
    let custom = v.session.doc.styles.get("Big").unwrap();
    assert_eq!(custom.chr.size, Some(22.0), "custom style size moves");
    assert_eq!(custom.chr.size_cs, Some(24.0), "complex-script size moves");
    let grid = v.session.doc.styles.get("Grid").unwrap();
    assert_eq!(
        grid.table.as_ref().unwrap().header_chr.size,
        Some(16.0),
        "table style part size moves"
    );

    // One undo step restores every size;
    // redo steps them again.
    v.undo().unwrap();
    assert_eq!(
        v.themes().unwrap().font_size_standing,
        "Normal 12 pt · Heading 1 20 pt"
    );
    assert_eq!(
        glyph_sizes(&mut v),
        [vec![20.0], vec![12.0], vec![24.0, 12.0]],
        "undo restores each line's own size"
    );
    v.redo().unwrap();
    assert_eq!(
        v.themes().unwrap().font_size_standing,
        "Normal 14 pt · Heading 1 22 pt"
    );

    // A step back down lands between: the
    // sizes stand at 13 and 21, stated as
    // they are, never rounded to a preset.
    assert!(v.apply_font_scale(-1).unwrap());
    assert_eq!(
        v.themes().unwrap().font_size_standing,
        "Normal 13 pt · Heading 1 21 pt"
    );

    // The stepped sizes are document state,
    // not panel state: they save to .docx
    // and stand on reopen, glyphs included.
    let dir = std::env::temp_dir().join(format!("wc-bridge-batch53-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("font-scale.docx");
    v.save_to(&path).unwrap();
    let mut reopened = DocumentView::open_path(&path).unwrap();
    assert_eq!(
        reopened.themes().unwrap().font_size_standing,
        "Normal 13 pt · Heading 1 21 pt",
        "the stepped sizes stand whole on reopen"
    );
    assert_eq!(
        glyph_sizes(&mut reopened),
        [vec![21.0], vec![13.0], vec![24.0, 13.0]],
        "reopened lines paint at the stepped sizes, direct standing"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // At the 1 pt floor a step down can
    // move nothing: an honest no-op keeping
    // redo, never an empty undo step. The
    // floor is set by hand over a redo the
    // watermark undo left standing.
    let mut floored = view("Body text");
    assert!(floored.apply_watermark(Some("DRAFT")).unwrap());
    floored.undo().unwrap();
    assert!(floored.can_redo());
    {
        let styles = std::sync::Arc::make_mut(&mut floored.session.doc.styles);
        styles.default_chr.size = Some(1.0);
        styles.default_chr.size_cs = None;
        for style in &mut styles.styles {
            style.chr.size = Some(1.0);
            style.chr.size_cs = None;
            if let Some(table) = style.table.as_mut() {
                for part in [
                    &mut table.header_chr,
                    &mut table.band_chr,
                    &mut table.first_col_chr,
                    &mut table.last_col_chr,
                    &mut table.total_chr,
                    &mut table.col_band_chr,
                ] {
                    part.size = None;
                    part.size_cs = None;
                }
                for part in table.regions.values_mut() {
                    part.chr.size = None;
                    part.chr.size_cs = None;
                }
            }
        }
    }
    assert_eq!(
        floored.themes().unwrap().font_size_standing,
        "Normal 1 pt · Heading 1 1 pt"
    );
    let revision = floored.content_revision();
    assert!(!floored.apply_font_scale(-1).unwrap());
    assert_eq!(floored.content_revision(), revision);
    assert!(floored.can_redo(), "no-op scale keeps redo");
    floored.redo().unwrap();
    assert_eq!(
        floored.themes().unwrap().watermark.map(|wm| wm.text),
        Some("DRAFT".into()),
        "redo still reapplies after the no-op"
    );
}

#[test]
fn refused_design_acts_keep_autocap_pronoun_continuation() {
    // Batch 75 (the batch-68 class): the AutoCorrect
    // continuation behind an auto-capitalised `I ` —
    // Backspace restores the lowercase `i` the user
    // typed — is engine-private state no snapshot
    // covers. Running a protected design act (theme,
    // colours, fonts, style set, spacing, page colour
    // or borders whole or on the caret section,
    // watermark, font scale, section distance) into
    // the guard cleared it, and the whole-document
    // page-border distance checkpointed, re-seated
    // the caret per section, ran into the guard, and
    // rolled back over it. The guard's refusal is now
    // asked for at the standing selection before
    // anything runs — centrally in `design_act`, and
    // in the whole-document distance before its
    // checkpoint — so no command runs, no caret
    // re-seats, no snapshot restores, and the
    // reversal survives every act.
    let mut v = view("Tail");
    assert!(v.apply_page_borders(true).unwrap(), "box stands");
    assert!(
        v.apply_watermark(Some("CONFIDENTIAL")).unwrap(),
        "watermark stands"
    );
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
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    for (command, err) in [
        ("design.theme", v.apply_theme("Studio").unwrap_err()),
        (
            "design.themeColors",
            v.apply_theme_colors("Studio").unwrap_err(),
        ),
        (
            "design.themeFonts",
            v.apply_theme_fonts("Georgia", "Georgia").unwrap_err(),
        ),
        (
            "design.styleSet",
            v.apply_style_set("centered").unwrap_err(),
        ),
        (
            "design.paragraphSpacing",
            v.apply_paragraph_spacing("double").unwrap_err(),
        ),
        (
            "design.pageColor",
            v.apply_page_color(Some(0xFF_F2CC)).unwrap_err(),
        ),
        ("design.pageColor", v.apply_page_color(None).unwrap_err()),
        (
            "design.pageBorders",
            v.apply_page_borders(true).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_borders(false).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_style("dashed").unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_width(24).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_color(Some(0xC0_0000)).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_color(None).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_side("top").unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_borders_section(true).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_borders_section(false).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_side_section("top").unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_style_section("dashed").unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_width_section(24).unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_color_section(Some(0xC0_0000))
                .unwrap_err(),
        ),
        (
            "design.pageBorders",
            v.apply_page_border_color_section(None).unwrap_err(),
        ),
        (
            "layout.pageSetup",
            v.apply_page_border_distance(12).unwrap_err(),
        ),
        (
            "layout.pageSetup",
            v.apply_page_border_distance_section(12).unwrap_err(),
        ),
        (
            "design.watermark",
            v.apply_watermark(Some("DRAFT")).unwrap_err(),
        ),
        ("design.watermark", v.apply_watermark(None).unwrap_err()),
        (
            "design.watermark",
            v.apply_watermark_layout(false).unwrap_err(),
        ),
        (
            "design.watermark",
            v.apply_watermark_color(0x2E_75B6).unwrap_err(),
        ),
        ("design.scaleFontSizes", v.apply_font_scale(2).unwrap_err()),
        ("design.scaleFontSizes", v.apply_font_scale(-1).unwrap_err()),
    ] {
        assert!(
            err.contains(command) && err.contains("protected"),
            "{command}: {err}"
        );
    }
    let state = v.themes().unwrap();
    assert_eq!(state.current, "Craft", "theme unmoved");
    assert_eq!(state.accent, Some(0x156082), "accent unmoved");
    let standing = state.border_standing.expect("box still stands");
    assert_eq!(standing.style, "single");
    assert_eq!(standing.width, 1.0);
    assert_eq!(standing.color, None);
    assert_eq!(standing.space, 24.0, "distance unmoved on every section");
    let watermark = state.watermark.expect("watermark still stands");
    assert_eq!(watermark.text, "CONFIDENTIAL");
    assert!(watermark.diagonal, "watermark layout unmoved");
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
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused design acts"
    );
}

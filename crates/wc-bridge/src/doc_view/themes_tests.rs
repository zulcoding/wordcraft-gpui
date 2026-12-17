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
    use crate::page_scene::OpKind;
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
    // The rendered scene: an accent fill and
    // white glyphs stand on the page.
    let scene = v.scene(0).expect("first page scene");
    assert!(
        scene.ops.iter().any(|op| matches!(
            &op.kind,
            OpKind::Fill(fill)
                if (fill.color.r, fill.color.g, fill.color.b)
                    == (craft.0, craft.1, craft.2)
        )),
        "accent shading fill paints"
    );
    assert!(
        scene
            .glyph_runs()
            .any(|run| { (run.color.r, run.color.g, run.color.b) == (0xFF, 0xFF, 0xFF) }),
        "white heading glyphs paint"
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
    use crate::page_scene::OpKind;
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
    let scene = v.scene(0).expect("first page scene");
    assert!(
        scene
            .glyph_runs()
            .any(|run| (run.color.r, run.color.g, run.color.b) == (0, 0, 0)),
        "black heading glyphs paint"
    );
    assert!(
        scene.ops.iter().any(|op| matches!(
            &op.kind,
            OpKind::Fill(fill)
                if (fill.color.r, fill.color.g, fill.color.b)
                    == (0xFF, 0xFF, 0xFF)
        )),
        "white shading fill paints"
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

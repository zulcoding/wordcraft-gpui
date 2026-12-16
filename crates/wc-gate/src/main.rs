//! wc-gate (issue #4): native GPUI glyph rendering of an upstream page,
//! ported from the Gate E spike harness. Fixture is synthetic (generated
//! in-code) plus the upstream sample document; no personal .docx files.
//! Engine layout -> page_display() Draw items -> GPUI paint_glyph at engine
//! positions, faces loaded into GPUI TextSystem from engine face bytes.
//! Modes: (default) audit + window screenshot target; `bench` typing-loop CPU
//! comparison native extraction vs raster render_page on the Gate B fixture.
use gpui::{
    App, Bounds, Corners, Font, FontStyle, FontWeight, GlyphId, Hsla, Render, Rgba, Window,
    WindowBounds, WindowOptions, div, fill, point, prelude::*, px, quad, rgb, rgba, size,
};
use gpui_platform::application;
use std::borrow::Cow;
use std::collections::HashMap;
use std::time::Instant;
use wordcraft_engine::doc::props::{Align, CharProps};
use wordcraft_engine::doc::{Block, Document, Paragraph, Pos, Table, para_block};
use wordcraft_engine::layout::display::{DisplayOptions, Draw, page_display};
use wordcraft_engine::render::{RenderOptions, render_page};
use wordcraft_engine::{Selection, Session, sample};

fn hsla(c: wordcraft_engine::doc::props::Rgb, alpha: f32) -> Hsla {
    Rgba {
        r: c.0 as f32 / 255.0,
        g: c.1 as f32 / 255.0,
        b: c.2 as f32 / 255.0,
        a: alpha,
    }
    .into()
}

#[derive(Default)]
struct Census {
    glyph_runs: usize,
    glyphs: usize,
    fills: usize,
    lines: usize,
    images: usize,
    shapes: usize,
    other: usize,
    synth_bold: usize,
    synth_italic: usize,
    x_scaled: usize,
    color_faces: usize,
}

fn census(draws: &[Draw], c: &mut Census, faces: &mut HashMap<u32, String>) {
    for d in draws {
        match d {
            Draw::Glyphs {
                face,
                glyphs,
                synth_bold,
                synth_italic,
                x_scale,
                ..
            } => {
                c.glyph_runs += 1;
                c.glyphs += glyphs.len();
                if *synth_bold {
                    c.synth_bold += 1;
                }
                if *synth_italic {
                    c.synth_italic += 1;
                }
                if (*x_scale - 1.0).abs() > 0.001 {
                    c.x_scaled += 1;
                }
                if face.has_color_glyphs() {
                    c.color_faces += 1;
                }
                faces.entry(face.id()).or_insert_with(|| {
                    format!(
                        "{}|{}|w={:.0}|italic={}|index={}|coords={:?}|bytes={}",
                        face.family,
                        face.style,
                        face.weight,
                        face.italic,
                        face.index(),
                        face.coords,
                        face.data().len()
                    )
                });
            }
            Draw::Fill { .. } => c.fills += 1,
            Draw::Line { .. } => c.lines += 1,
            Draw::Image { .. } => c.images += 1,
            Draw::Shape { .. } => c.shapes += 1,
            Draw::Figure { draws, .. }
            | Draw::Turned { items: draws, .. }
            | Draw::Rotated { items: draws, .. }
            | Draw::Clip { items: draws, .. } => {
                c.other += 1;
                census(draws, c, faces);
            }
            _ => c.other += 1,
        }
    }
}

/// One paintable item, pre-extracted from Draw (what a native frontend caches).
enum Item {
    Glyph {
        face_id: u32,
        gid: u32,
        x: f32,
        y: f32,
        size: f32,
        color: Hsla,
    },
    Fill {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Hsla,
    },
    Line {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        width: f32,
        color: Hsla,
    },
}

fn extract(draws: &[Draw], items: &mut Vec<Item>) {
    for d in draws {
        match d {
            Draw::Glyphs {
                face,
                size,
                glyphs,
                color,
                alpha,
                ..
            } => {
                for (gid, x, y) in glyphs {
                    items.push(Item::Glyph {
                        face_id: face.id(),
                        gid: *gid,
                        x: *x,
                        y: *y,
                        size: *size,
                        color: hsla(*color, *alpha),
                    });
                }
            }
            Draw::Fill {
                rect, color, alpha, ..
            } => items.push(Item::Fill {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                color: hsla(*color, *alpha),
            }),
            Draw::Line {
                x0,
                y0,
                x1,
                y1,
                width,
                color,
                alpha,
                ..
            } => items.push(Item::Line {
                x0: *x0,
                y0: *y0,
                x1: *x1,
                y1: *y1,
                width: *width,
                color: hsla(*color, *alpha),
            }),
            Draw::Figure { draws, .. }
            | Draw::Turned { items: draws, .. }
            | Draw::Rotated { items: draws, .. }
            | Draw::Clip { items: draws, .. } => extract(draws, items),
            _ => {}
        }
    }
}

struct Native {
    items: std::sync::Arc<Vec<Item>>,
    font_ids: HashMap<u32, gpui::FontId>,
    caret: Option<(f32, f32, f32)>,
    sel: Vec<(f32, f32, f32, f32)>,
    painted: bool,
}

impl Render for Native {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        if !self.painted {
            self.painted = true;
            cx.spawn(async move |_this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(20))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        let items = self.items.clone();
        let font_ids = self.font_ids.clone();
        let caret = self.caret;
        let sel = self.sel.clone();
        div().size_full().bg(rgb(0x3a3a3a)).child(
            gpui::canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let t0 = Instant::now();
                    let ox = bounds.origin.x + px(20.0);
                    let oy = bounds.origin.y + px(20.0);
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(ox, oy),
                            size: size(px(612.0), px(792.0)),
                        },
                        rgb(0xffffff),
                    ));
                    let mut glyphs_painted = 0usize;
                    let mut glyph_errors = 0usize;
                    for it in items.iter() {
                        match it {
                            Item::Fill { x, y, w, h, color } => window.paint_quad(fill(
                                Bounds {
                                    origin: point(ox + px(*x), oy + px(*y)),
                                    size: size(px(*w), px(*h)),
                                },
                                *color,
                            )),
                            Item::Line {
                                x0,
                                y0,
                                x1,
                                y1,
                                width,
                                color,
                            } => {
                                let (x, y, w, h) = if (y1 - y0).abs() < (x1 - x0).abs() {
                                    (x0.min(*x1), *y0, (x1 - x0).abs(), width.max(0.75))
                                } else {
                                    (*x0, y0.min(*y1), width.max(0.75), (y1 - y0).abs())
                                };
                                window.paint_quad(fill(
                                    Bounds {
                                        origin: point(ox + px(x), oy + px(y)),
                                        size: size(px(w), px(h)),
                                    },
                                    *color,
                                ));
                            }
                            Item::Glyph {
                                face_id,
                                gid,
                                x,
                                y,
                                size: fs,
                                color,
                            } => {
                                // A glyph with no registered font is an
                                // error, never a silent skip: otherwise a
                                // broken registration reports errors=0.
                                let painted = font_ids.get(face_id).map(|fid| {
                                    window
                                        .paint_glyph(
                                            point(ox + px(*x), oy + px(*y)),
                                            *fid,
                                            GlyphId(*gid),
                                            px(*fs),
                                            *color,
                                        )
                                        .map_err(|_| ())
                                });
                                let (p, e) = glyph_outcome(painted);
                                glyphs_painted += p;
                                glyph_errors += e;
                            }
                        }
                    }
                    for (x, y, w, h) in &sel {
                        window.paint_quad(quad(
                            Bounds {
                                origin: point(ox + px(*x), oy + px(*y)),
                                size: size(px(*w), px(*h)),
                            },
                            Corners::default(),
                            rgba(0x3366ff55),
                            px(0.0),
                            rgba(0),
                            gpui::BorderStyle::default(),
                        ));
                    }
                    if let Some((x, top, h)) = caret {
                        window.paint_quad(fill(
                            Bounds {
                                origin: point(ox + px(x), oy + px(top)),
                                size: size(px(2.0), px(h)),
                            },
                            rgb(0xff0000),
                        ));
                    }
                    println!(
                        "native_paint glyphs={} errors={} paint_ms={:.3}",
                        glyphs_painted,
                        glyph_errors,
                        t0.elapsed().as_secs_f64() * 1e3
                    );
                },
            )
            .size_full(),
        )
    }
}

// --- Gate B fixture (copied from headless spike, same generator) ---
fn para(text: &str) -> Paragraph {
    Paragraph::with_text(text, CharProps::default())
}
fn prose(seed: usize, words: usize) -> String {
    const W: &[&str] = &[
        "the", "studio", "keeps", "careful", "records", "of", "every", "shared", "tool", "and",
        "member", "who", "borrows", "it", "during", "long", "evenings", "when", "rain", "covers",
        "roof", "while", "printers", "hum", "beside", "windows", "facing", "narrow", "street",
        "where", "bicycles", "lean", "against", "brick", "walls", "painted", "decades", "ago",
        "by", "founders", "whose", "names", "still", "appear", "inside", "ledger", "kept", "near",
        "door",
    ];
    let mut s = String::new();
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(97);
    for i in 0..words {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        if i > 0 {
            s.push(' ');
        }
        let w = W[x % W.len()];
        if i == 0 {
            let mut c = w.chars();
            s.extend(c.next().unwrap().to_uppercase());
            s.push_str(c.as_str());
        } else {
            s.push_str(w);
        }
        if i % 14 == 13 && i + 1 < words {
            s.push('.');
        }
    }
    s.push('.');
    s
}
fn fixture(target_pages: usize, with_table: bool) -> Document {
    let mut d = Document::new();
    let mut b: Vec<Block> = Vec::new();
    b.push(Block::Para(
        para(&format!("Spike fixture, target {target_pages} pages")).styled("Title"),
    ));
    let paras = target_pages * 7;
    for i in 0..paras {
        if i % 21 == 0 {
            b.push(Block::Para(
                para(&format!("Section {}", i / 21 + 1)).styled("Heading1"),
            ));
        }
        let mut p = para(&prose(i + 1, 110));
        p.props.align = Some(Align::Justify);
        b.push(Block::Para(p));
        if with_table && i == paras / 2 {
            let mut t = Table::new(12, 4, 468.0);
            t.props.style = Some("GridTable4AccentBlue".into());
            for r in 0..12 {
                for c in 0..4 {
                    if let Some(cell) = t.rows.get_mut(r).and_then(|x| x.cells.get_mut(c)) {
                        cell.blocks = vec![para_block(para(&format!(
                            "Cell {r}-{c} {}",
                            prose(r * 4 + c + 500, 6)
                        )))];
                    }
                }
            }
            if let Some(r) = t.rows.first_mut() {
                r.props.header = true;
            }
            b.push(Block::Table(t));
        }
    }
    d.body = b.into_iter().map(std::sync::Arc::new).collect();
    d
}

/// (painted, errors) for one glyph: missing font registration and
/// paint failure both count as errors, never silent skips.
fn glyph_outcome(painted: Option<Result<(), ()>>) -> (usize, usize) {
    match painted {
        Some(Ok(())) => (1, 0),
        Some(Err(())) | None => (0, 1),
    }
}

/// Font registration gate: add_fonts failure or a resolve that fell
/// back to a different family invalidates the run — painting with a
/// substitute font would report glyph_errors=0 for wrong glyphs.
fn font_registration_check(
    family: &str,
    add_fonts: Result<(), String>,
    resolved_family: Option<&str>,
) -> Result<(), String> {
    add_fonts.map_err(|e| format!("add_fonts failed for {family}: {e}"))?;
    match resolved_family {
        Some(r) if r.eq_ignore_ascii_case(family) => Ok(()),
        Some(r) => Err(format!(
            "resolve_font({family}) fell back to {r}; registration did not take"
        )),
        None => Err(format!("resolve_font({family}) returned no font")),
    }
}

/// One scripted typing command. On failure the run is INVALID and the
/// document text + caret are restored to the pre-run snapshot, so a
/// failed insert is never followed by a backspace deleting original
/// text (or vice versa) while the harness reports success.
fn gate6_run_step(
    session: &mut Session,
    cmd: &str,
    params: &serde_json::Value,
    original_doc: &Document,
    original_sel: &Selection,
) -> Result<(), String> {
    session.run(cmd, params).map(|_| ()).map_err(|e| {
        session.doc = original_doc.clone();
        session.sel = original_sel.clone();
        session.dirty = false;
        format!("{cmd} failed: {e}; text/caret restored, run INVALID")
    })
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

/// Typing-loop CPU: insert+layout+page_display+extract (native) vs
/// insert+layout+render_page+swizzle (raster), same fixture/caret as Gate B.
/// GPU glyph paint itself is measured in window mode (native_paint line);
/// here the per-keystroke CPU work is compared like-for-like.
fn bench(mode: &str) {
    let mut s = Session::new(fixture(25, true));
    let lay = s.layout();
    let pages = lay.pages.len();
    let mid_block = 1 + 25 * 7 / 2;
    s.sel = Selection::caret(Pos::body(mid_block, 100));
    let lay = s.layout();
    let caret_page = lay.caret_on(&s.sel.focus, 0).map(|c| c.page).unwrap_or(0);
    println!(
        "bench fixture pages={pages} words={} caret_page={caret_page}",
        s.word_count()
    );
    let opts = RenderOptions::default();
    let dopts = DisplayOptions::default();
    let original_doc = s.doc.clone();
    let original_sel = s.sel.clone();
    let step = |s: &mut Session, cmd: &str, params: &serde_json::Value| {
        gate6_run_step(s, cmd, params, &original_doc, &original_sel)
            .unwrap_or_else(|e| panic!("bench {e}"))
    };
    for _ in 0..5 {
        step(&mut s, "text.insert", &serde_json::json!({"text": "x"}));
        let l = s.layout();
        let _ = page_display(&s.doc, &l.pages[caret_page], &dopts);
        step(&mut s, "text.backspace", &serde_json::json!({}));
        let _ = s.layout();
    }
    let n = 60;
    let (mut nat, mut ras, mut disp, mut lay_t) = (vec![], vec![], vec![], vec![]);
    for iter in 0..n {
        let raster_first = false;
        let _ = iter;
        // native path
        let t0 = Instant::now();
        step(&mut s, "text.insert", &serde_json::json!({"text": "x"}));
        let t1 = Instant::now();
        let l = s.layout();
        let t2 = Instant::now();
        let mut raster_ms = 0.0f64;
        if raster_first && mode != "native" {
            let tr = Instant::now();
            let img = render_page(&s.doc, &l.pages[caret_page], 2.0, &opts);
            std::hint::black_box(&img.pixels);
            raster_ms = tr.elapsed().as_secs_f64() * 1e3;
        }
        if mode != "raster" {
            let draws = page_display(&s.doc, &l.pages[caret_page], &dopts);
            let mut items = Vec::new();
            extract(&draws, &mut items);
            std::hint::black_box(items.len());
        }
        let t3 = Instant::now();
        nat.push(t3.duration_since(t0).as_secs_f64() * 1e3);
        disp.push(t3.duration_since(t2).as_secs_f64() * 1e3);
        lay_t.push(t2.duration_since(t1).as_secs_f64() * 1e3);
        // raster path on same state (render only; BGRA swizzle in this opt0
        // crate measures compiler setting, Gate B microbench -O = 1.30ms P50)
        if !raster_first && mode != "native" {
            let tr = Instant::now();
            let img = render_page(&s.doc, &l.pages[caret_page], 2.0, &opts);
            std::hint::black_box(&img.pixels);
            raster_ms = tr.elapsed().as_secs_f64() * 1e3;
        }
        ras.push(raster_ms + t2.duration_since(t0).as_secs_f64() * 1e3);
        step(&mut s, "text.backspace", &serde_json::json!({}));
        let _ = s.layout();
    }
    for line in bench_csv_lines(mode, pages, &nat, &ras, &disp, &lay_t) {
        println!("{line}");
    }
}

/// CSV rows for paths actually measured in `mode` only: single-mode runs
/// must not emit a row for the renderer that never ran (its samples would
/// be insert/layout-only or ~0 and read as a real measurement).
fn bench_csv_lines(
    mode: &str,
    pages: usize,
    nat: &[f64],
    ras: &[f64],
    disp: &[f64],
    lay_t: &[f64],
) -> Vec<String> {
    let row = |name: &str, v: &[f64]| {
        format!(
            "CSV,{name},{pages},2,p50_p95,{:.3},{:.3}",
            pct(v, 0.5),
            pct(v, 0.95)
        )
    };
    let mut lines = Vec::new();
    if mode != "raster" {
        lines.push(row("native_loop_cpu", nat));
    }
    if mode != "native" {
        lines.push(row("raster_loop_cpu", ras));
    }
    if mode != "raster" {
        lines.push(row("page_display_extract", disp));
    }
    lines.push(row("layout", lay_t));
    lines
}

/// Issue #5 smoke: twin-family collision end-to-end through GPUI.
/// Two different face byte sets claiming one family: first registers
/// under the real family, second via FontBridge::registration_bytes
/// (SFNT name table rewritten to `__wc_<hash>`). PASS iff GPUI
/// add_fonts accepts both and resolve_font(synthetic) returns a
/// different FontId whose family is the synthetic name — proving the
/// rewrite, not a Rust label, drives resolution.
fn font_smoke() {
    use wc_bridge::font_bridge::{FaceKey, FontBridge};
    let mut s = Session::new(sample::sample_document());
    let lay = s.layout();
    let draws = page_display(&s.doc, &lay.pages[0], &DisplayOptions::default());
    let mut faces: Vec<(String, f32, bool, Vec<u8>)> = Vec::new();
    fn collect(draws: &[Draw], out: &mut Vec<(String, f32, bool, Vec<u8>)>) {
        for d in draws {
            match d {
                Draw::Glyphs { face, .. } => {
                    if !out.iter().any(|(_, _, _, b)| b == face.data()) {
                        out.push((
                            face.family.clone(),
                            face.weight,
                            face.italic,
                            face.data().to_vec(),
                        ));
                    }
                }
                Draw::Figure { draws, .. }
                | Draw::Turned { items: draws, .. }
                | Draw::Rotated { items: draws, .. }
                | Draw::Clip { items: draws, .. } => collect(draws, out),
                _ => {}
            }
        }
    }
    collect(&draws, &mut faces);
    assert!(
        faces.len() >= 2,
        "need 2 distinct faces, got {}",
        faces.len()
    );
    let (family, weight, italic, bytes_a) = faces[0].clone();
    // Twin: different bytes, same claimed family/weight/style.
    let bytes_b = faces[1].3.clone();
    assert_ne!(bytes_a, bytes_b);
    let mut bridge = FontBridge::new();
    let key_a = FaceKey::from_fields(
        &family,
        "Regular",
        weight,
        italic,
        0,
        vec![],
        false,
        &bytes_a,
    );
    let key_b = FaceKey::from_fields(
        &family,
        "Regular",
        weight,
        italic,
        0,
        vec![],
        false,
        &bytes_b,
    );
    let (reg_a, reg_bytes_a) = bridge.registration_bytes(&key_a, &bytes_a).expect("reg A");
    let (reg_b, reg_bytes_b) = bridge.registration_bytes(&key_b, &bytes_b).expect("reg B");
    assert!(!reg_a.collision && reg_b.collision, "{reg_a:?} {reg_b:?}");
    println!(
        "font_smoke family={family} synthetic={} bytes_a={} bytes_b_rewritten={}",
        reg_b.gpui_family,
        reg_bytes_a.len(),
        reg_bytes_b.len()
    );
    let synthetic = reg_b.gpui_family.clone();
    application().run(move |cx: &mut App| {
        let fonts = vec![Cow::Owned(reg_bytes_a), Cow::Owned(reg_bytes_b)];
        let added = cx.text_system().add_fonts(fonts);
        println!("font_smoke add_fonts={added:?}");
        let resolve = |cx: &App, fam: &str| {
            let font = Font {
                family: fam.to_string().into(),
                features: Default::default(),
                fallbacks: None,
                weight: FontWeight(weight),
                style: if italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
            };
            let fid = cx.text_system().resolve_font(&font);
            (fid, cx.text_system().get_font_for_id(fid))
        };
        let (id_a, font_a) = resolve(cx, &family);
        let (id_b, font_b) = resolve(cx, &synthetic);
        println!("font_smoke resolve real -> {id_a:?} {font_a:?}");
        println!("font_smoke resolve synthetic -> {id_b:?} {font_b:?}");
        let pass = added.is_ok()
            && id_a != id_b
            && font_b.as_ref().map(|f| f.family.as_ref()) == Some(synthetic.as_str());
        println!("font_smoke {}", if pass { "PASS" } else { "FAIL" });
        // No window open: app loop would idle forever on cx.quit alone.
        std::process::exit(if pass { 0 } else { 1 });
    });
}

// --- Gate #6: real-display harness (issue #6) ---
// Scripted typing loop in a real GPUI window: insert/backspace on the
// 46-page fixture, native glyph paint of the caret page every frame.
// Records paint_ms (canvas closure), frame interval, glyph errors and
// process RSS. This measures whatever display it runs on: under
// Xvfb/SwiftShader the numbers are a headless baseline only and do NOT
// prove real-display GPU paint, VRAM plateau, or input latency — see
// docs/GATE6-REAL-DISPLAY.md for the checklist that closes #6.
#[derive(Default)]
struct PaintSink {
    paint_ms: Vec<f64>,
    glyphs: usize,
    errors: usize,
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

fn gate6_summary_lines(
    frames: usize,
    paint_ms: &[f64],
    frame_ms: &[f64],
    rss: &[u64],
    glyphs: usize,
    errors: usize,
    invalid: Option<&str>,
) -> Vec<String> {
    let mut lines = vec![format!(
        "gate6 frames={frames} glyphs={glyphs} glyph_errors={errors}"
    )];
    if let Some(reason) = invalid {
        lines.push(format!("gate6 INVALID {reason}"));
    }
    if !paint_ms.is_empty() {
        lines.push(format!(
            "CSV,real_display_paint_ms,{frames},1,p50_p95,{:.3},{:.3}",
            pct(paint_ms, 0.5),
            pct(paint_ms, 0.95)
        ));
    }
    if !frame_ms.is_empty() {
        lines.push(format!(
            "CSV,real_display_frame_ms,{frames},1,p50_p95,{:.3},{:.3}",
            pct(frame_ms, 0.5),
            pct(frame_ms, 0.95)
        ));
    }
    if let (Some(first), Some(last)) = (rss.first(), rss.last()) {
        lines.push(format!(
            "gate6 rss_kb start={first} end={last} max={}",
            rss.iter().max().copied().unwrap_or(0)
        ));
    }
    lines
}

#[derive(Debug, PartialEq, Eq)]
enum Gate6Final {
    /// Last frame's paint callback has not landed yet.
    Waiting,
    Done,
    Invalid,
}

/// Default bound on waiting for the last frame's paint callback.
/// A paint callback that never lands (occluded window, compositor
/// stall, renderer wedge) must fail the run, not hang it forever:
/// an unbounded wait produces no verdict at all, and a harness
/// killed by hand could be misread as a pass. Override with
/// `WC_GATE6_PAINT_TIMEOUT_MS` on very slow machines.
const GATE6_PAINT_TIMEOUT_DEFAULT_MS: u64 = 10_000;

/// Parse `WC_GATE6_FRAMES`: unset means the default target; a set
/// value must be a positive integer. `0` is rejected outright —
/// a zero-frame run paints nothing and must never report DONE —
/// and unparseable values are rejected instead of silently
/// falling back to the default, so a typo cannot fake a run
/// configuration that was never actually used.
fn gate6_parse_frames(raw: Option<&str>) -> Result<usize, String> {
    match raw {
        None => Ok(300),
        Some(v) => match v.trim().parse::<usize>() {
            Ok(n) if n >= 1 => Ok(n),
            _ => Err(format!(
                "WC_GATE6_FRAMES={v:?} is not a positive frame count; run INVALID"
            )),
        },
    }
}

/// Parse `WC_GATE6_PAINT_TIMEOUT_MS` with the same discipline:
/// unset means the default bound; a set value must be positive.
fn gate6_parse_paint_timeout_ms(raw: Option<&str>) -> Result<u64, String> {
    match raw {
        None => Ok(GATE6_PAINT_TIMEOUT_DEFAULT_MS),
        Some(v) => match v.trim().parse::<u64>() {
            Ok(n) if n >= 1 => Ok(n),
            _ => Err(format!(
                "WC_GATE6_PAINT_TIMEOUT_MS={v:?} is not a positive timeout; run INVALID"
            )),
        },
    }
}

/// Whether the bounded paint-callback wait has expired.
fn gate6_paint_wait_expired(
    wait_started: Option<Instant>,
    now: Instant,
    timeout: std::time::Duration,
) -> bool {
    wait_started.is_some_and(|started| now.duration_since(started) >= timeout)
}

/// Finalize only after the last frame's paint callback: DONE requires
/// one paint sample per target frame and zero glyph errors, so an
/// error on the final frame can never slip past as DONE. An invalid
/// run likewise waits for its last produced frame to paint — but
/// only up to the paint timeout: if the callback never lands, the
/// run finalizes INVALID instead of waiting forever. A zero target
/// is invalid by construction (nothing was painted).
fn gate6_final(
    frames: usize,
    target: usize,
    paint_samples: usize,
    errors: usize,
    invalid: bool,
    paint_wait_expired: bool,
) -> Gate6Final {
    if target == 0 {
        return Gate6Final::Invalid;
    }
    if paint_samples < frames {
        if paint_wait_expired {
            return Gate6Final::Invalid;
        }
        return Gate6Final::Waiting;
    }
    if invalid || errors > 0 {
        return Gate6Final::Invalid;
    }
    if frames >= target && paint_samples >= target {
        Gate6Final::Done
    } else {
        Gate6Final::Waiting
    }
}

fn gate6_exit_code(final_state: &Gate6Final) -> i32 {
    match final_state {
        Gate6Final::Done => 0,
        Gate6Final::Invalid | Gate6Final::Waiting => 1,
    }
}

struct RealDisplay {
    session: Session,
    caret_page: usize,
    font_ids: HashMap<u32, gpui::FontId>,
    items: std::sync::Arc<Vec<Item>>,
    sink: std::rc::Rc<std::cell::RefCell<PaintSink>>,
    frames: usize,
    target: usize,
    frame_ms: Vec<f64>,
    rss: Vec<u64>,
    last: Option<Instant>,
    reported: bool,
    original_doc: Document,
    original_sel: Selection,
    invalid: Option<String>,
    paint_timeout: std::time::Duration,
    /// When the bounded wait for the last paint callback began
    /// (first render that produced no new frame while a produced
    /// frame was still unpainted). `None` while frames are still
    /// being produced.
    wait_started: Option<Instant>,
}

impl Render for RealDisplay {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        if self.frames == 0 {
            println!(
                "gate6 env DISPLAY={:?} WAYLAND_DISPLAY={:?} XDG_SESSION_TYPE={:?} scale_factor={} bounds={:?}",
                std::env::var("DISPLAY").ok(),
                std::env::var("WAYLAND_DISPLAY").ok(),
                std::env::var("XDG_SESSION_TYPE").ok(),
                window.scale_factor(),
                window.bounds()
            );
            self.rss.push(rss_kb());
        }
        // Glyph errors from the previous paint (missing font or paint
        // failure) abort the run: numbers from a broken paint are not
        // real-display evidence.
        if self.invalid.is_none() && self.sink.borrow().errors > 0 {
            let errors = self.sink.borrow().errors;
            self.session.doc = self.original_doc.clone();
            self.session.sel = self.original_sel.clone();
            self.session.dirty = false;
            self.invalid = Some(format!(
                "glyph_errors={errors}; text/caret restored, run INVALID"
            ));
        }
        let mut produced_frame = false;
        if self.invalid.is_none() && self.frames < self.target {
            produced_frame = true;
            let now = Instant::now();
            if let Some(last) = self.last {
                self.frame_ms
                    .push(now.duration_since(last).as_secs_f64() * 1e3);
            }
            self.last = Some(now);
            // One typing step per frame, alternating insert/backspace so
            // the document (and layout cost) stays at fixture size.
            let (cmd, params) = if self.frames.is_multiple_of(2) {
                ("text.insert", serde_json::json!({"text": "x"}))
            } else {
                ("text.backspace", serde_json::json!({}))
            };
            if let Err(e) = gate6_run_step(
                &mut self.session,
                cmd,
                &params,
                &self.original_doc,
                &self.original_sel,
            ) {
                self.invalid = Some(e);
            }
            let lay = self.session.layout();
            let draws = page_display(
                &self.session.doc,
                &lay.pages[self.caret_page],
                &DisplayOptions::default(),
            );
            let mut items = Vec::new();
            extract(&draws, &mut items);
            self.items = std::sync::Arc::new(items);
            self.frames += 1;
            if self.frames.is_multiple_of(50) {
                self.rss.push(rss_kb());
            }
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        // Finalize only once the last produced frame's paint callback
        // has landed (paint_samples == frames, == target for DONE):
        // reporting in the render that produced the final frame would
        // miss its sample and any glyph error it hits. The wait is
        // bounded: if no new frame is being produced (target reached
        // or run already invalid) and the callback still has not
        // landed within the paint timeout, finalize INVALID with a
        // nonzero exit instead of polling forever.
        let paint_samples = self.sink.borrow().paint_ms.len();
        let waiting_for_paint = !produced_frame
            && paint_samples < self.frames
            && (self.invalid.is_some() || self.frames >= self.target);
        if waiting_for_paint {
            self.wait_started.get_or_insert_with(Instant::now);
        } else {
            self.wait_started = None;
        }
        let paint_wait_expired =
            gate6_paint_wait_expired(self.wait_started, Instant::now(), self.paint_timeout);
        if paint_wait_expired && self.invalid.is_none() {
            self.invalid = Some(format!(
                "paint callback timeout after {}ms: paint_samples={paint_samples} frames={} target={}; run INVALID",
                self.paint_timeout.as_millis(),
                self.frames,
                self.target
            ));
        }
        let final_state = {
            let sink = self.sink.borrow();
            gate6_final(
                self.frames,
                self.target,
                sink.paint_ms.len(),
                sink.errors,
                self.invalid.is_some(),
                paint_wait_expired,
            )
        };
        if final_state != Gate6Final::Waiting && !self.reported {
            self.reported = true;
            self.rss.push(rss_kb());
            let sink = self.sink.borrow();
            for line in gate6_summary_lines(
                self.frames,
                &sink.paint_ms,
                &self.frame_ms,
                &self.rss,
                sink.glyphs,
                sink.errors,
                self.invalid.as_deref(),
            ) {
                println!("{line}");
            }
            drop(sink);
            let exit_code = gate6_exit_code(&final_state);
            if final_state == Gate6Final::Invalid {
                println!("gate6 ABORTED invalid run; numbers above are not evidence");
            } else {
                println!(
                    "gate6 DONE (display proof depends on where this ran; see docs/GATE6-REAL-DISPLAY.md)"
                );
            }
            cx.spawn(async move |_this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                use std::io::Write;
                let _ = std::io::stdout().flush();
                std::process::exit(exit_code);
            })
            .detach();
            // No canvas: an extra paint after the summary would be an
            // uncounted sample whose errors nobody sees.
            return div().size_full().bg(rgb(0x3a3a3a));
        }
        if !produced_frame
            && (self.invalid.is_some() || self.frames >= self.target)
            && !self.reported
        {
            // Waiting for the last paint callback; poll again shortly
            // without painting an extra, uncounted frame.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
            return div().size_full().bg(rgb(0x3a3a3a));
        }
        let items = self.items.clone();
        let font_ids = self.font_ids.clone();
        let sink = self.sink.clone();
        div().size_full().bg(rgb(0x3a3a3a)).child(
            gpui::canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let t0 = Instant::now();
                    let ox = bounds.origin.x + px(20.0);
                    let oy = bounds.origin.y + px(20.0);
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(ox, oy),
                            size: size(px(612.0), px(792.0)),
                        },
                        rgb(0xffffff),
                    ));
                    let mut glyphs = 0usize;
                    let mut errors = 0usize;
                    for it in items.iter() {
                        match it {
                            Item::Fill { x, y, w, h, color } => window.paint_quad(fill(
                                Bounds {
                                    origin: point(ox + px(*x), oy + px(*y)),
                                    size: size(px(*w), px(*h)),
                                },
                                *color,
                            )),
                            Item::Line {
                                x0,
                                y0,
                                x1,
                                y1,
                                width,
                                color,
                            } => {
                                let (x, y, w, h) = if (y1 - y0).abs() < (x1 - x0).abs() {
                                    (x0.min(*x1), *y0, (x1 - x0).abs(), width.max(0.75))
                                } else {
                                    (*x0, y0.min(*y1), width.max(0.75), (y1 - y0).abs())
                                };
                                window.paint_quad(fill(
                                    Bounds {
                                        origin: point(ox + px(x), oy + px(y)),
                                        size: size(px(w), px(h)),
                                    },
                                    *color,
                                ));
                            }
                            Item::Glyph {
                                face_id,
                                gid,
                                x,
                                y,
                                size: fs,
                                color,
                            } => {
                                let painted = font_ids.get(face_id).map(|fid| {
                                    window
                                        .paint_glyph(
                                            point(ox + px(*x), oy + px(*y)),
                                            *fid,
                                            GlyphId(*gid),
                                            px(*fs),
                                            *color,
                                        )
                                        .map_err(|_| ())
                                });
                                let (p, e) = glyph_outcome(painted);
                                glyphs += p;
                                errors += e;
                            }
                        }
                    }
                    let mut sink = sink.borrow_mut();
                    sink.paint_ms.push(t0.elapsed().as_secs_f64() * 1e3);
                    sink.glyphs += glyphs;
                    sink.errors += errors;
                },
            )
            .size_full(),
        )
    }
}

fn real_display() {
    // Reject a zero/unparseable frame target (and paint timeout)
    // before opening any window: exit nonzero with an INVALID
    // verdict instead of running a configuration nobody asked for.
    let target = match gate6_parse_frames(std::env::var("WC_GATE6_FRAMES").ok().as_deref()) {
        Ok(n) => n,
        Err(e) => {
            println!("gate6 INVALID {e}");
            std::process::exit(1);
        }
    };
    let paint_timeout_ms = match gate6_parse_paint_timeout_ms(
        std::env::var("WC_GATE6_PAINT_TIMEOUT_MS").ok().as_deref(),
    ) {
        Ok(n) => n,
        Err(e) => {
            println!("gate6 INVALID {e}");
            std::process::exit(1);
        }
    };
    let mut session = Session::new(fixture(25, true));
    let lay = session.layout();
    let pages = lay.pages.len();
    session.sel = Selection::caret(Pos::body(1 + 25 * 7 / 2, 100));
    let lay = session.layout();
    let caret_page = lay
        .caret_on(&session.sel.focus, 0)
        .map(|c| c.page)
        .unwrap_or(0);
    println!(
        "gate6 fixture pages={pages} words={} caret_page={caret_page} target_frames={target}",
        session.word_count()
    );
    // Faces on the caret page for GPUI registration.
    let draws = page_display(
        &session.doc,
        &lay.pages[caret_page],
        &DisplayOptions::default(),
    );
    let mut face_bytes: Vec<(u32, String, f32, bool, Vec<u8>)> = Vec::new();
    fn collect(draws: &[Draw], out: &mut Vec<(u32, String, f32, bool, Vec<u8>)>) {
        for d in draws {
            match d {
                Draw::Glyphs { face, .. } => {
                    if !out.iter().any(|(id, ..)| *id == face.id()) {
                        out.push((
                            face.id(),
                            face.family.clone(),
                            face.weight,
                            face.italic,
                            face.data().to_vec(),
                        ));
                    }
                }
                Draw::Figure { draws, .. }
                | Draw::Turned { items: draws, .. }
                | Draw::Rotated { items: draws, .. }
                | Draw::Clip { items: draws, .. } => collect(draws, out),
                _ => {}
            }
        }
    }
    collect(&draws, &mut face_bytes);
    application().run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = face_bytes
            .iter()
            .map(|(_, _, _, _, b)| Cow::Owned(b.clone()))
            .collect();
        let added = cx
            .text_system()
            .add_fonts(fonts)
            .map_err(|e| format!("{e:?}"));
        if let Err(e) = &added {
            println!("gate6 INVALID add_fonts failed: {e}");
            std::process::exit(1);
        }
        println!("gate6 add_fonts=OK faces={}", face_bytes.len());
        let mut font_ids = HashMap::new();
        for (id, family, weight, italic, _) in &face_bytes {
            let font = Font {
                family: family.clone().into(),
                features: Default::default(),
                fallbacks: None,
                weight: FontWeight(*weight),
                style: if *italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
            };
            let fid = cx.text_system().resolve_font(&font);
            let resolved = cx.text_system().get_font_for_id(fid);
            if let Err(e) = font_registration_check(
                family,
                Ok(()),
                resolved.as_ref().map(|f| f.family.as_ref()),
            ) {
                println!("gate6 INVALID {e}");
                std::process::exit(1);
            }
            font_ids.insert(*id, fid);
        }
        let bounds = Bounds::centered(None, size(px(680.0), px(860.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| {
                let original_doc = session.doc.clone();
                let original_sel = session.sel.clone();
                cx.new(|_| RealDisplay {
                    session,
                    original_doc,
                    original_sel,
                    invalid: None,
                    caret_page,
                    font_ids,
                    items: std::sync::Arc::new(Vec::new()),
                    sink: Default::default(),
                    frames: 0,
                    target,
                    frame_ms: Vec::new(),
                    rss: Vec::new(),
                    last: None,
                    reported: false,
                    paint_timeout: std::time::Duration::from_millis(paint_timeout_ms),
                    wait_started: None,
                })
            },
        )
        .detach_and_log_err(cx);
    });
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("font-smoke") => {
            font_smoke();
            return;
        }
        Some("bench") => {
            bench("both");
            return;
        }
        Some("bench-native") => {
            bench("native");
            return;
        }
        Some("bench-raster") => {
            bench("raster");
            return;
        }
        Some("real-display") => {
            real_display();
            return;
        }
        _ => {}
    }
    // Audit + window: sample document page 0, same page as Gate D raster.
    let mut s = Session::new(sample::sample_document());
    let lay = s.layout();
    let draws = page_display(&s.doc, &lay.pages[0], &DisplayOptions::default());
    let mut c = Census::default();
    let mut faces = HashMap::new();
    census(&draws, &mut c, &mut faces);
    println!(
        "census glyph_runs={} glyphs={} fills={} lines={} images={} shapes={} other={} synth_bold={} synth_italic={} x_scaled={} color_face_runs={}",
        c.glyph_runs,
        c.glyphs,
        c.fills,
        c.lines,
        c.images,
        c.shapes,
        c.other,
        c.synth_bold,
        c.synth_italic,
        c.x_scaled,
        c.color_faces
    );
    for (id, desc) in &faces {
        println!("face id={id} {desc}");
    }
    let mut items = Vec::new();
    extract(&draws, &mut items);
    println!("extracted_items={}", items.len());
    let caret = lay
        .caret_on(&Pos::body(2, 10), 0)
        .map(|c| (c.x, c.top, c.height));
    let sel: Vec<_> = lay
        .selection_rects(&s.doc, &Pos::body(2, 0), &Pos::body(3, 20), 0)
        .into_iter()
        .filter(|(p, _)| *p == 0)
        .map(|(_, r)| (r.x, r.y, r.w, r.h))
        .collect();
    println!("caret={caret:?} sel_rects={}", sel.len());

    // Face bytes + descriptors for GPUI registration, keyed by engine face id.
    let mut face_bytes: Vec<(u32, String, f32, bool, Vec<u8>)> = Vec::new();
    fn collect(draws: &[Draw], out: &mut Vec<(u32, String, f32, bool, Vec<u8>)>) {
        for d in draws {
            match d {
                Draw::Glyphs { face, .. } => {
                    if !out.iter().any(|(id, ..)| *id == face.id()) {
                        out.push((
                            face.id(),
                            face.family.clone(),
                            face.weight,
                            face.italic,
                            face.data().to_vec(),
                        ));
                    }
                }
                Draw::Figure { draws, .. }
                | Draw::Turned { items: draws, .. }
                | Draw::Rotated { items: draws, .. }
                | Draw::Clip { items: draws, .. } => collect(draws, out),
                _ => {}
            }
        }
    }
    collect(&draws, &mut face_bytes);

    application().run(move |cx: &mut App| {
        // Register engine faces into GPUI text system, resolve FontIds.
        let fonts: Vec<Cow<'static, [u8]>> = face_bytes.iter()
            .map(|(_, _, _, _, b)| Cow::Owned(b.clone())).collect();
        match cx.text_system().add_fonts(fonts) {
            Ok(()) => println!("add_fonts=OK faces={}", face_bytes.len()),
            Err(e) => println!("add_fonts=ERR {e:?}"),
        }
        let mut font_ids = HashMap::new();
        for (id, family, weight, italic, _) in &face_bytes {
            let font = Font {
                family: family.clone().into(),
                features: Default::default(),
                fallbacks: None,
                weight: FontWeight(*weight),
                style: if *italic { FontStyle::Italic } else { FontStyle::Normal },
            };
            let fid = cx.text_system().resolve_font(&font);
            let resolved = cx.text_system().get_font_for_id(fid);
            println!("resolve face_id={id} family={family} weight={weight} italic={italic} -> font_id={fid:?} resolved={resolved:?}");
            font_ids.insert(*id, fid);
        }
        let bounds = Bounds::centered(None, size(px(680.0), px(860.0)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            move |_, cx| cx.new(|_| Native { items: std::sync::Arc::new(items), font_ids, caret, sel, painted: false }),
        ).detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Gate6Final, bench_csv_lines, font_registration_check, gate6_exit_code, gate6_final,
        gate6_paint_wait_expired, gate6_parse_frames, gate6_parse_paint_timeout_ms, gate6_run_step,
        gate6_summary_lines, glyph_outcome,
    };
    use wordcraft_engine::doc::Pos;
    use wordcraft_engine::{Selection, Session, sample};

    fn names(lines: &[String]) -> Vec<&str> {
        lines.iter().map(|l| l.split(',').nth(1).unwrap()).collect()
    }

    #[test]
    fn csv_rows_only_for_measured_paths() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(
            names(&bench_csv_lines("both", 46, &v, &v, &v, &v)),
            [
                "native_loop_cpu",
                "raster_loop_cpu",
                "page_display_extract",
                "layout"
            ]
        );
        // bench-native never renders raster: no raster row.
        assert_eq!(
            names(&bench_csv_lines("native", 46, &v, &v, &v, &v)),
            ["native_loop_cpu", "page_display_extract", "layout"]
        );
        // gate6 summary: rows only for measured series, rss line present.
        let g = gate6_summary_lines(
            300,
            &[1.0, 2.0, 3.0],
            &[16.0, 17.0],
            &[100, 120, 110],
            42,
            0,
            None,
        );
        assert_eq!(g.len(), 4);
        assert!(g[0].contains("frames=300"));
        assert!(g[1].starts_with("CSV,real_display_paint_ms,300"));
        assert!(g[3].contains("start=100 end=110 max=120"));
        assert_eq!(gate6_summary_lines(0, &[], &[], &[], 0, 0, None).len(), 1);
        let inv = gate6_summary_lines(3, &[], &[], &[], 0, 2, Some("glyph_errors=2"));
        assert!(inv.iter().any(|l| l.contains("INVALID")));
        // bench-raster never extracts: no native/extract rows.
        assert_eq!(
            names(&bench_csv_lines("raster", 46, &v, &v, &v, &v)),
            ["raster_loop_cpu", "layout"]
        );
    }

    #[test]
    fn failed_typing_step_restores_text_and_caret() {
        let mut s = Session::new(sample::sample_document());
        s.sel = Selection::caret(Pos::body(2, 10));
        let original_doc = s.doc.clone();
        let original_sel = s.sel.clone();
        let original_text = s.doc.para_at(&original_sel.focus).unwrap().plain_text();
        // Successful insert mutates text + caret.
        gate6_run_step(
            &mut s,
            "text.insert",
            &serde_json::json!({"text": "x"}),
            &original_doc,
            &original_sel,
        )
        .unwrap();
        assert_ne!(s.sel, original_sel);
        // Failed backspace (unknown command) invalidates and restores.
        let err = gate6_run_step(
            &mut s,
            "text.no_such_command",
            &serde_json::json!({}),
            &original_doc,
            &original_sel,
        )
        .unwrap_err();
        assert!(err.contains("INVALID"), "{err}");
        assert_eq!(s.doc, original_doc);
        assert_eq!(s.sel, original_sel);
        assert_eq!(
            s.doc.para_at(&s.sel.focus).unwrap().plain_text(),
            original_text
        );
        assert!(!s.dirty);
        // Failed insert from the restored state also restores.
        assert!(
            gate6_run_step(
                &mut s,
                "text.no_such_command",
                &serde_json::json!({"text": "x"}),
                &original_doc,
                &original_sel,
            )
            .is_err()
        );
        assert_eq!(s.doc, original_doc);
        assert_eq!(s.sel, original_sel);
    }

    #[test]
    fn glyph_without_font_or_failed_paint_counts_error() {
        assert_eq!(glyph_outcome(Some(Ok(()))), (1, 0));
        assert_eq!(glyph_outcome(Some(Err(()))), (0, 1));
        assert_eq!(glyph_outcome(None), (0, 1));
    }

    #[test]
    fn gate6_done_waits_for_last_paint_callback() {
        // Target 1: the render that produced the only frame must not
        // finalize before its paint callback lands a sample.
        assert_eq!(gate6_final(1, 1, 0, 0, false, false), Gate6Final::Waiting);
        assert_eq!(gate6_final(1, 1, 1, 0, false, false), Gate6Final::Done);
        // Error on the final (only) frame prevents DONE.
        assert_eq!(gate6_final(1, 1, 1, 1, false, false), Gate6Final::Invalid);
        assert_eq!(gate6_final(1, 1, 1, 0, true, false), Gate6Final::Invalid);
        // Target N: samples must reach N; last-frame error invalidates.
        assert_eq!(
            gate6_final(300, 300, 299, 0, false, false),
            Gate6Final::Waiting
        );
        assert_eq!(
            gate6_final(300, 300, 300, 0, false, false),
            Gate6Final::Done
        );
        assert_eq!(
            gate6_final(300, 300, 300, 2, false, false),
            Gate6Final::Invalid
        );
        // Mid-run invalid also waits for its last produced frame.
        assert_eq!(gate6_final(5, 300, 4, 0, true, false), Gate6Final::Waiting);
        assert_eq!(gate6_final(5, 300, 5, 0, true, false), Gate6Final::Invalid);
        // Exit codes: valid 0, invalid nonzero.
        assert_eq!(gate6_exit_code(&Gate6Final::Done), 0);
        assert_ne!(gate6_exit_code(&Gate6Final::Invalid), 0);
    }

    #[test]
    fn gate6_frames_zero_and_garbage_rejected() {
        // Unset keeps the documented default; positive values pass.
        assert_eq!(gate6_parse_frames(None), Ok(300));
        assert_eq!(gate6_parse_frames(Some("1")), Ok(1));
        assert_eq!(gate6_parse_frames(Some("600")), Ok(600));
        // Zero frames paints nothing and must never be a valid run;
        // garbage must not silently fall back to the default.
        for bad in ["0", "-1", "abc", "", "  ", "3.5", "99999999999999999999999"] {
            let err = gate6_parse_frames(Some(bad)).unwrap_err();
            assert!(err.contains("INVALID"), "{bad:?}: {err}");
        }
        // Defense in depth: even if a zero target reached the
        // finalizer, it is Invalid, never Done.
        assert_eq!(gate6_final(0, 0, 0, 0, false, false), Gate6Final::Invalid);
        assert_ne!(gate6_exit_code(&gate6_final(0, 0, 0, 0, false, false)), 0);
    }

    #[test]
    fn gate6_paint_wait_is_bounded_and_times_out_invalid() {
        use std::time::{Duration, Instant};
        // Timeout parsing mirrors the frame-count discipline.
        assert_eq!(gate6_parse_paint_timeout_ms(None), Ok(10_000));
        assert_eq!(gate6_parse_paint_timeout_ms(Some("250")), Ok(250));
        for bad in ["0", "-5", "soon", ""] {
            assert!(gate6_parse_paint_timeout_ms(Some(bad)).is_err(), "{bad:?}");
        }
        // Not waiting yet, or still inside the bound: not expired.
        let t0 = Instant::now();
        assert!(!gate6_paint_wait_expired(
            None,
            t0 + Duration::from_secs(60),
            Duration::from_millis(10_000)
        ));
        assert!(!gate6_paint_wait_expired(
            Some(t0),
            t0 + Duration::from_millis(9_999),
            Duration::from_millis(10_000)
        ));
        // At/past the bound: expired.
        assert!(gate6_paint_wait_expired(
            Some(t0),
            t0 + Duration::from_millis(10_000),
            Duration::from_millis(10_000)
        ));
        // Expired wait with the last paint still missing finalizes
        // INVALID (nonzero exit), for both a completed target and
        // a mid-run invalid run — never an unbounded Waiting.
        assert_eq!(
            gate6_final(300, 300, 299, 0, false, true),
            Gate6Final::Invalid
        );
        assert_eq!(gate6_final(5, 300, 4, 0, true, true), Gate6Final::Invalid);
        assert_ne!(
            gate6_exit_code(&gate6_final(300, 300, 299, 0, false, true)),
            0
        );
        // If the paint did land, expiry is moot: normal verdicts.
        assert_eq!(gate6_final(300, 300, 300, 0, false, true), Gate6Final::Done);
    }

    #[test]
    fn gate6_sh_propagates_real_display_exit_status() {
        // Fake cargo: bench-native passes, real-display exits with the
        // status under test. gate6.sh must forward it verbatim so an
        // INVALID run fails the script and a valid run passes.
        let dir = std::env::temp_dir().join(format!("wc-gate6-sh-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("cargo");
        std::fs::write(
            &fake,
            "#!/usr/bin/env bash\ncase \"$*\" in *bench-native*) exit 0;; *real-display*) exit \"${FAKE_REAL_STATUS:-0}\";; *) exit 0;; esac\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/gate6.sh");
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        for (fake_status, want_success) in [("0", true), ("1", false), ("7", false)] {
            let out = std::process::Command::new("bash")
                .arg(script)
                .env("PATH", &path)
                .env("FAKE_REAL_STATUS", fake_status)
                .output()
                .unwrap();
            assert_eq!(
                out.status.success(),
                want_success,
                "fake real-display status {fake_status}: script status {:?}",
                out.status.code()
            );
            if !want_success {
                assert_eq!(out.status.code(), fake_status.parse::<i32>().ok());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn font_registration_failure_invalidates() {
        assert!(font_registration_check("Inter", Ok(()), Some("Inter")).is_ok());
        assert!(font_registration_check("Inter", Ok(()), Some("inter")).is_ok());
        assert!(font_registration_check("Inter", Err("bad bytes".into()), Some("Inter")).is_err());
        assert!(font_registration_check("Inter", Ok(()), Some("Fallback")).is_err());
        assert!(font_registration_check("Inter", Ok(()), None).is_err());
    }
}

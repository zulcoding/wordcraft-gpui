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
                                if let Some(fid) = font_ids.get(face_id) {
                                    match window.paint_glyph(
                                        point(ox + px(*x), oy + px(*y)),
                                        *fid,
                                        GlyphId(*gid),
                                        px(*fs),
                                        *color,
                                    ) {
                                        Ok(()) => glyphs_painted += 1,
                                        Err(_) => glyph_errors += 1,
                                    }
                                }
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
    for _ in 0..5 {
        let _ = s.run("text.insert", &serde_json::json!({"text": "x"}));
        let l = s.layout();
        let _ = page_display(&s.doc, &l.pages[caret_page], &dopts);
        let _ = s.run("text.backspace", &serde_json::json!({}));
        let _ = s.layout();
    }
    let n = 60;
    let (mut nat, mut ras, mut disp, mut lay_t) = (vec![], vec![], vec![], vec![]);
    for iter in 0..n {
        let raster_first = false;
        let _ = iter;
        // native path
        let t0 = Instant::now();
        let _ = s.run("text.insert", &serde_json::json!({"text": "x"}));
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
        let _ = s.run("text.backspace", &serde_json::json!({}));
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
    use super::bench_csv_lines;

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
        // bench-raster never extracts: no native/extract rows.
        assert_eq!(
            names(&bench_csv_lines("raster", 46, &v, &v, &v, &v)),
            ["raster_loop_cpu", "layout"]
        );
    }
}

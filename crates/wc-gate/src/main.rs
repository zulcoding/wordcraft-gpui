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
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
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

/// Batch 15 headless shell-path bench: a selected set of
/// bridge calls (the per-keystroke / scroll-step / repaint
/// reads timed below — not every call a real shell frame
/// makes), on the same 46-page fixture as `bench-native`,
/// through `DocumentView` (scene cache, incremental
/// unsupported scan, cached word count) instead of raw
/// engine calls. CPU only —
/// no window, no GPU paint, no input-to-photon claim; the
/// shared-VM load average is printed so numbers are never
/// read as clean-machine results.
fn bench_bridge() {
    use wc_bridge::doc_view::DocumentView;
    let load = std::fs::read_to_string("/proc/loadavg")
        .map(|t| t.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|_| "unknown".into());
    let mut view = DocumentView::from_document(fixture(25, true), "bench-46pp".into());
    let pages = view.page_count();
    // Caret near the middle, like bench-native's caret_page.
    view.nav("caret.docStart", false).expect("docStart");
    for _ in 0..20 {
        view.nav("caret.pageDown", false).expect("pageDown");
    }
    let caret_page = view.caret_rect().map(|(p, _)| p).unwrap_or(0);
    println!(
        "bench-bridge fixture pages={pages} words={} caret_page={caret_page} loadavg={load}",
        view.word_count()
    );
    println!("bench-bridge scope=selected-bridge-calls headless-cpu-only no-gpu-paint shared-vm");
    let row = |name: &str, v: &[f64]| {
        println!(
            "CSV,{name},{pages},2,p50_p95,{:.3},{:.3}",
            pct(v, 0.5),
            pct(v, 0.95)
        );
    };
    let visible = |view: &mut DocumentView, center: usize| {
        for page in center.saturating_sub(1)..=(center + 1).min(pages - 1) {
            std::hint::black_box(view.scene(page).map(|s| s.stats.native_glyphs));
        }
    };
    // Warm: first paint of the caret window + scan progress.
    visible(&mut view, caret_page);
    let _ = view.unsupported_elements();

    // Typing: insert + the shell's per-render bridge reads.
    let mut typing = Vec::new();
    for _ in 0..60 {
        let t0 = Instant::now();
        view.insert_text("x").expect("insert");
        visible(&mut view, caret_page);
        // Shell passes budget 0 mid-typing-burst; the scan
        // resumes on idle repaints (measured below).
        let _ = view.unsupported_elements_with_budget(0);
        // Shell defers the word recount to idle too, showing
        // the last count stale-marked meanwhile.
        std::hint::black_box(view.word_count_if_cached().or(view.last_word_count()));
        std::hint::black_box(view.toolbar_state());
        std::hint::black_box(view.caret_rect());
        std::hint::black_box(view.selection_rects().len());
        typing.push(t0.elapsed().as_secs_f64() * 1e3);
        view.backspace().expect("backspace");
        visible(&mut view, caret_page);
    }
    row("bridge_typing_render_cpu", &typing);

    // Component rows: where the typing millisecond goes.
    // Each loop edits (revision bump) outside the timed
    // segment, then times exactly one shell read.
    let mut insert_only = Vec::new();
    let mut visible_only = Vec::new();
    let mut words_only = Vec::new();
    let mut toolbar_only = Vec::new();
    for _ in 0..60 {
        let t0 = Instant::now();
        view.insert_text("x").expect("insert");
        insert_only.push(t0.elapsed().as_secs_f64() * 1e3);
        let t0 = Instant::now();
        visible(&mut view, caret_page);
        visible_only.push(t0.elapsed().as_secs_f64() * 1e3);
        let t0 = Instant::now();
        std::hint::black_box(view.word_count());
        words_only.push(t0.elapsed().as_secs_f64() * 1e3);
        let t0 = Instant::now();
        std::hint::black_box(view.toolbar_state());
        toolbar_only.push(t0.elapsed().as_secs_f64() * 1e3);
        view.backspace().expect("backspace");
        visible(&mut view, caret_page);
        let _ = view.word_count();
    }
    row("bridge_insert_layout_cpu", &insert_only);
    row("bridge_visible_scenes_cpu", &visible_only);
    row("bridge_word_recount_cpu", &words_only);
    row("bridge_toolbar_state_cpu", &toolbar_only);
    let stats = view.scene_cache_stats();
    println!(
        "bench-bridge after-typing cache hits={} misses={} entries={}",
        stats.hits, stats.misses, stats.entries
    );

    // Repaint with no edit (caret blink / hover): everything
    // must be a cache hit or a completed-scan no-op.
    let mut repaint = Vec::new();
    for _ in 0..60 {
        let t0 = Instant::now();
        visible(&mut view, caret_page);
        let _ = view.unsupported_elements();
        std::hint::black_box(view.word_count());
        std::hint::black_box(view.caret_rect());
        repaint.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    row("bridge_repaint_cpu", &repaint);
    // Idle scan completion: how many budgeted steps (one per
    // idle repaint, caret blink included) until the banner
    // counts are exact document-wide.
    let t0 = Instant::now();
    let mut scan = view.unsupported_elements();
    let mut scan_calls = 1;
    while !scan.complete {
        scan = view.unsupported_elements();
        scan_calls += 1;
    }
    println!(
        "bench-bridge unsupported scan complete calls={scan_calls} total_ms={:.3} counts={:?}",
        t0.elapsed().as_secs_f64() * 1e3,
        scan.counts
    );

    // Scene-cache hit alone.
    let mut hit = Vec::new();
    for _ in 0..200 {
        let t0 = Instant::now();
        std::hint::black_box(view.scene(caret_page).map(|s| s.stats.native_glyphs));
        hit.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    row("bridge_scene_hit_cpu", &hit);

    // Pure navigation: caret move + geometry + visible scenes.
    // Must never relayout (asserted in bridge perf tests);
    // here its CPU cost is measured.
    let mut nav = Vec::new();
    for i in 0..120 {
        let id = if i % 2 == 0 {
            "caret.right"
        } else {
            "caret.left"
        };
        let t0 = Instant::now();
        view.nav(id, false).expect("nav");
        std::hint::black_box(view.caret_rect());
        std::hint::black_box(view.selection_rects().len());
        visible(&mut view, caret_page);
        nav.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    row("bridge_nav_cpu", &nav);

    // Scroll: step the ±1 window one page at a time through
    // the whole document and back; new pages extract, pages
    // inside the LRU window hit.
    let before = view.scene_cache_stats();
    let mut scroll = Vec::new();
    let centers: Vec<usize> = (0..pages).chain((0..pages).rev()).collect();
    for center in centers {
        let t0 = Instant::now();
        visible(&mut view, center);
        scroll.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    row("bridge_scroll_step_cpu", &scroll);
    let after = view.scene_cache_stats();
    println!(
        "bench-bridge scroll cache hits={} misses={} entries={} (delta hits={} misses={})",
        after.hits,
        after.misses,
        after.entries,
        after.hits - before.hits,
        after.misses - before.misses
    );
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
/// One submitted frame: its paint deadline (armed at submission,
/// in `render`, before the canvas element is returned) and how
/// many glyph items that frame must successfully draw.
struct SubmittedFrame {
    deadline: Instant,
    expected_glyphs: usize,
}

/// One completed paint callback, keyed by submitted frame id.
struct PaintRecord {
    glyphs: usize,
    errors: usize,
    paint_ms: f64,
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

/// Default per-frame bound: submission -> paint callback, plus
/// start/paint -> next submission (see `Gate6Ledger`). A callback
/// or render that never lands (occluded window, compositor stall,
/// renderer wedge) must fail the run, not hang it forever: an
/// unbounded wait produces no verdict at all, and a harness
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

/// Env config discipline: unset (`None`) means "use the default";
/// set-but-not-Unicode is malformed config and must be INVALID,
/// never silently treated as unset (which would run a default
/// configuration nobody asked for and could fake a pass).
fn gate6_env_string(name: &str, raw: Option<std::ffi::OsString>) -> Result<Option<String>, String> {
    match raw {
        None => Ok(None),
        Some(v) => v
            .into_string()
            .map(Some)
            .map_err(|_| format!("{name} is set but not valid Unicode; run INVALID")),
    }
}

/// Per-frame paint ledger: the evidence DONE is judged on.
///
/// Every produced frame is submitted under a unique, monotonically
/// increasing id (`1..=target`) with a deadline armed at submission
/// time and the exact glyph-item count it must draw. A paint
/// callback records its frame id, successful glyph draws, errors,
/// and completion instant. DONE therefore requires, for *every*
/// frame id in `1..=target`: exactly one callback, completed by
/// its deadline, with `glyphs == expected_glyphs > 0` and zero
/// errors. Aggregate sample/glyph counts prove none of that (a
/// duplicate callback for one frame plus a missing callback for
/// another has the same aggregate), so they are not used.
///
/// The ledger lives behind `Arc<Mutex<_>>` and is supervised by a
/// watchdog thread independent of GPUI (see
/// `gate6_spawn_watchdog`): deadlines are enforced even if no
/// subsequent render ever happens and even if the GPUI executor /
/// renderer is wedged. The bound also covers progress between
/// frames: first submission after start, and each next submission
/// after the previous paint completes, must land within the same
/// timeout, so a stall anywhere finalizes INVALID instead of
/// hanging with no verdict.
struct Gate6Ledger {
    target: usize,
    timeout: std::time::Duration,
    submitted: BTreeMap<u64, SubmittedFrame>,
    painted: BTreeMap<u64, PaintRecord>,
    /// First terminal paint defect (duplicate/unknown/late/zero/
    /// short/error callback, duplicate or out-of-range submission).
    defect: Option<String>,
    /// Non-paint invalid reason (e.g. typing step failure). Waits
    /// for already-submitted frames to paint (or expire) before
    /// finalizing, mirroring the previous last-paint semantics.
    invalid: Option<String>,
    /// Deadline for the next frame submission, armed at start and
    /// re-armed when a paint completion leaves nothing pending.
    progress_deadline: Option<Instant>,
    progress_what: &'static str,
    claimed: bool,
    frame_ms: Vec<f64>,
    rss: Vec<u64>,
}

/// Snapshot taken by whoever claims finalization (render or
/// watchdog); claiming is exactly-once so the summary and exit
/// happen once even if both race.
struct Gate6Finalize {
    final_state: Gate6Final,
    reason: Option<String>,
    frames: usize,
    paint_ms: Vec<f64>,
    frame_ms: Vec<f64>,
    rss: Vec<u64>,
    glyphs: usize,
    errors: usize,
}

impl Gate6Ledger {
    fn new(target: usize, timeout: std::time::Duration, started: Instant) -> Self {
        Self {
            target,
            timeout,
            submitted: BTreeMap::new(),
            painted: BTreeMap::new(),
            defect: None,
            invalid: None,
            progress_deadline: Some(started + timeout),
            progress_what: "first frame submission",
            claimed: false,
            frame_ms: Vec::new(),
            rss: Vec::new(),
        }
    }

    fn set_defect(&mut self, reason: String) {
        if self.defect.is_none() {
            self.defect = Some(reason);
        }
    }

    fn set_invalid(&mut self, reason: String) {
        if self.invalid.is_none() {
            self.invalid = Some(reason);
        }
    }

    /// Arm a frame's paint deadline at submission. Ids must be
    /// unique and within `1..=target`; a frame with zero glyph
    /// items can never prove glyph paint and is a defect at once.
    ///
    /// A submission landing after the armed progress deadline
    /// latches that expiry as a defect *before* the deadline is
    /// cleared below: late work must not erase an already-expired
    /// progress bound and grant itself a fresh paint deadline
    /// (the watchdog may not have won the mutex yet). Exactly at
    /// the deadline is on time, mirroring paint completion.
    fn submit(&mut self, frame_id: u64, expected_glyphs: usize, now: Instant) {
        if let Some(deadline) = self.progress_deadline
            && now > deadline
        {
            self.set_defect(format!(
                "progress timeout: no {} within {:?} (submission {:?} late), painted={} submitted={} target={}; run INVALID",
                self.progress_what,
                self.timeout,
                now.duration_since(deadline),
                self.painted.len(),
                self.submitted.len(),
                self.target
            ));
        }
        if frame_id == 0 || frame_id > self.target as u64 {
            self.set_defect(format!(
                "submitted frame id {frame_id} outside 1..={}; run INVALID",
                self.target
            ));
            return;
        }
        if self.submitted.contains_key(&frame_id) {
            self.set_defect(format!(
                "duplicate submitted frame id {frame_id}; run INVALID"
            ));
            return;
        }
        if expected_glyphs == 0 {
            self.set_defect(format!(
                "frame {frame_id} submitted with zero glyph items; run INVALID"
            ));
        }
        self.submitted.insert(
            frame_id,
            SubmittedFrame {
                deadline: now + self.timeout,
                expected_glyphs,
            },
        );
        self.progress_deadline = None;
    }

    /// Record one paint callback's completion against its frame's
    /// deadline and expected glyph count.
    fn record_paint(
        &mut self,
        frame_id: u64,
        glyphs: usize,
        errors: usize,
        paint_ms: f64,
        completed_at: Instant,
    ) {
        if self.painted.contains_key(&frame_id) {
            self.set_defect(format!(
                "duplicate paint callback for frame {frame_id}; run INVALID"
            ));
            return;
        }
        let Some(submitted) = self.submitted.get(&frame_id) else {
            self.set_defect(format!(
                "paint callback for unsubmitted frame {frame_id}; run INVALID"
            ));
            return;
        };
        let (deadline, expected_glyphs) = (submitted.deadline, submitted.expected_glyphs);
        if completed_at > deadline {
            self.set_defect(format!(
                "paint callback for frame {frame_id} completed {:?} after its deadline; run INVALID",
                completed_at.duration_since(deadline)
            ));
        } else if glyphs == 0 {
            self.set_defect(format!(
                "frame {frame_id} painted zero glyphs (expected {expected_glyphs}); run INVALID"
            ));
        } else if errors > 0 || glyphs != expected_glyphs {
            self.set_defect(format!(
                "frame {frame_id} glyphs={glyphs} expected={expected_glyphs} glyph_errors={errors}; run INVALID"
            ));
        }
        self.painted.insert(
            frame_id,
            PaintRecord {
                glyphs,
                errors,
                paint_ms,
            },
        );
        // Nothing pending and more frames to produce: bound the
        // wait for the next submission (i.e. the next render), so
        // a renderer that wedges between frames still finalizes.
        if self.defect.is_none()
            && self.invalid.is_none()
            && self.submitted.len() < self.target
            && self.painted.len() == self.submitted.len()
        {
            self.progress_deadline = Some(completed_at + self.timeout);
            self.progress_what = "next frame submission";
        }
    }

    fn pending(&self) -> Vec<u64> {
        self.submitted
            .keys()
            .filter(|id| !self.painted.contains_key(id))
            .copied()
            .collect()
    }

    /// Current verdict at `now`. Pure: the watchdog calls this via
    /// `claim` on its own thread, so expiry needs no render.
    fn verdict(&self, now: Instant) -> (Gate6Final, Option<String>) {
        if self.target == 0 {
            return (
                Gate6Final::Invalid,
                Some("zero frame target; run INVALID".into()),
            );
        }
        if let Some(defect) = &self.defect {
            return (Gate6Final::Invalid, Some(defect.clone()));
        }
        let pending = self.pending();
        if let Some(id) = pending.iter().find(|id| now > self.submitted[id].deadline) {
            return (
                Gate6Final::Invalid,
                Some(format!(
                    "paint callback timeout frame {id}: deadline exceeded by {:?}, painted={} submitted={} target={}; run INVALID",
                    now.duration_since(self.submitted[id].deadline),
                    self.painted.len(),
                    self.submitted.len(),
                    self.target
                )),
            );
        }
        if let Some(invalid) = &self.invalid {
            if pending.is_empty() {
                return (Gate6Final::Invalid, Some(invalid.clone()));
            }
            return (Gate6Final::Waiting, None);
        }
        // Unique ids in 1..=target, painted subset of submitted,
        // no defect: target submitted + target painted is exactly
        // one on-time, full-glyph, error-free callback per frame.
        if self.submitted.len() == self.target && self.painted.len() == self.target {
            return (Gate6Final::Done, None);
        }
        if pending.is_empty()
            && let Some(deadline) = self.progress_deadline
            && now > deadline
        {
            return (
                Gate6Final::Invalid,
                Some(format!(
                    "progress timeout: no {} within {:?}, painted={} submitted={} target={}; run INVALID",
                    self.progress_what,
                    self.timeout,
                    self.painted.len(),
                    self.submitted.len(),
                    self.target
                )),
            );
        }
        (Gate6Final::Waiting, None)
    }

    /// Claim finalization exactly once, if the verdict at `now`
    /// is terminal. `rss_kb_now` is appended to the RSS series.
    fn claim(&mut self, now: Instant, rss_kb_now: u64) -> Option<Gate6Finalize> {
        if self.claimed {
            return None;
        }
        let (final_state, reason) = self.verdict(now);
        if final_state == Gate6Final::Waiting {
            return None;
        }
        self.claimed = true;
        self.rss.push(rss_kb_now);
        Some(Gate6Finalize {
            final_state,
            reason,
            frames: self.submitted.len(),
            // BTreeMap order = frame id order, regardless of the
            // order callbacks landed in.
            paint_ms: self.painted.values().map(|r| r.paint_ms).collect(),
            frame_ms: self.frame_ms.clone(),
            rss: self.rss.clone(),
            glyphs: self.painted.values().map(|r| r.glyphs).sum(),
            errors: self.painted.values().map(|r| r.errors).sum(),
        })
    }
}

fn gate6_lock(shared: &Arc<Mutex<Gate6Ledger>>) -> std::sync::MutexGuard<'_, Gate6Ledger> {
    // Recover from poisoning: a panicked holder must not kill the
    // watchdog and with it the bounded-exit guarantee.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// Finalize (print summary, exit) iff the ledger verdict is
/// terminal; returns `false` while still waiting. Whoever claims
/// — a render or the watchdog thread — prints and exits itself,
/// so finalization never depends on a later GPUI task running.
fn gate6_try_finalize(shared: &Arc<Mutex<Gate6Ledger>>) -> bool {
    let Some(fin) = gate6_lock(shared).claim(Instant::now(), rss_kb()) else {
        return false;
    };
    for line in gate6_summary_lines(
        fin.frames,
        &fin.paint_ms,
        &fin.frame_ms,
        &fin.rss,
        fin.glyphs,
        fin.errors,
        fin.reason.as_deref(),
    ) {
        println!("{line}");
    }
    if fin.final_state == Gate6Final::Invalid {
        println!("gate6 ABORTED invalid run; numbers above are not evidence");
    } else {
        println!(
            "gate6 DONE (display proof depends on where this ran; see docs/GATE6-REAL-DISPLAY.md)"
        );
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    std::process::exit(gate6_exit_code(&fin.final_state));
}

/// Independent supervisor: a plain OS thread, not a GPUI executor
/// task and not driven by renders. Polls the ledger and finalizes
/// (INVALID on any expired deadline/defect, DONE when every frame
/// has painted) even if the renderer never renders again or the
/// GPUI executor is wedged. Exit is bounded by the relevant
/// deadline plus one poll interval.
const GATE6_WATCHDOG_POLL_MS: u64 = 10;
fn gate6_spawn_watchdog(shared: Arc<Mutex<Gate6Ledger>>) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(GATE6_WATCHDOG_POLL_MS));
            gate6_try_finalize(&shared);
        }
    });
}

/// The one entry point that arms a gate6 run: ledger with its
/// first-submission deadline already running, plus the watchdog
/// thread that enforces it. `real_display` and the headless
/// watchdog selftest both go through here, so dropping the
/// watchdog spawn breaks the child-process test, not just a
/// ledger unit test that calls `claim` directly.
fn gate6_start(target: usize, timeout: std::time::Duration) -> Arc<Mutex<Gate6Ledger>> {
    let shared = Arc::new(Mutex::new(Gate6Ledger::new(
        target,
        timeout,
        Instant::now(),
    )));
    gate6_spawn_watchdog(shared.clone());
    shared
}

/// Headless watchdog proof (`gate6-watchdog-selftest`): arm a run
/// through the same `gate6_start` path as `real_display`, then
/// stall progress forever — no submission, no render, no GPUI.
/// Only the real watchdog thread can finalize this process
/// (INVALID progress timeout, nonzero exit); without it the
/// process hangs and the parent test's timeout kills it.
fn gate6_watchdog_selftest() {
    let _shared = gate6_start(1, std::time::Duration::from_millis(100));
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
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
    /// Shared per-frame ledger, also held by the watchdog thread.
    shared: Arc<Mutex<Gate6Ledger>>,
    frames: usize,
    target: usize,
    last: Option<Instant>,
    original_doc: Document,
    original_sel: Selection,
    invalid: Option<String>,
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
            gate6_lock(&self.shared).rss.push(rss_kb());
        }
        // A terminal verdict from earlier paints (defect, or every
        // frame painted) finalizes here if the watchdog has not
        // already claimed it; exits the process when terminal.
        gate6_try_finalize(&self.shared);
        let mut produced_frame = false;
        let mut frame_id = 0u64;
        if self.invalid.is_none() && self.frames < self.target {
            produced_frame = true;
            frame_id = self.frames as u64 + 1;
            let now = Instant::now();
            if let Some(last) = self.last {
                gate6_lock(&self.shared)
                    .frame_ms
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
                gate6_lock(&self.shared).set_invalid(e.clone());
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
            let expected_glyphs = items
                .iter()
                .filter(|it| matches!(it, Item::Glyph { .. }))
                .count();
            self.items = std::sync::Arc::new(items);
            self.frames += 1;
            if self.frames.is_multiple_of(50) {
                gate6_lock(&self.shared).rss.push(rss_kb());
            }
            // Arm this frame's deadline at submission, before the
            // canvas element below is returned to GPUI: the bound
            // starts now, not at some subsequent render, and the
            // watchdog enforces it even if no render follows.
            gate6_lock(&self.shared).submit(frame_id, expected_glyphs, Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        if !produced_frame {
            // Target reached or run invalid: no extra canvas (an
            // uncounted paint could hide errors). Finalize if the
            // last paint already landed; otherwise poll — and if
            // this poll never runs again, the watchdog finalizes
            // INVALID at the pending frame's deadline.
            gate6_try_finalize(&self.shared);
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
        let shared = self.shared.clone();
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
                    // Completion is recorded against this frame's
                    // id and deadline, with its own glyph counts.
                    gate6_lock(&shared).record_paint(
                        frame_id,
                        glyphs,
                        errors,
                        t0.elapsed().as_secs_f64() * 1e3,
                        Instant::now(),
                    );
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
    // `var_os`, not `var().ok()`: a set-but-non-Unicode value is
    // malformed config (INVALID), distinct from unset (default).
    let frames_raw = match gate6_env_string("WC_GATE6_FRAMES", std::env::var_os("WC_GATE6_FRAMES"))
    {
        Ok(v) => v,
        Err(e) => {
            println!("gate6 INVALID {e}");
            std::process::exit(1);
        }
    };
    let target = match gate6_parse_frames(frames_raw.as_deref()) {
        Ok(n) => n,
        Err(e) => {
            println!("gate6 INVALID {e}");
            std::process::exit(1);
        }
    };
    let timeout_raw = match gate6_env_string(
        "WC_GATE6_PAINT_TIMEOUT_MS",
        std::env::var_os("WC_GATE6_PAINT_TIMEOUT_MS"),
    ) {
        Ok(v) => v,
        Err(e) => {
            println!("gate6 INVALID {e}");
            std::process::exit(1);
        }
    };
    let paint_timeout_ms = match gate6_parse_paint_timeout_ms(timeout_raw.as_deref()) {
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
    // Ledger + independent watchdog before GPUI starts: the first
    // submission deadline is already armed, and expiry/finalize
    // never depend on GPUI rendering or its executor again.
    let shared = gate6_start(target, std::time::Duration::from_millis(paint_timeout_ms));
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
                    shared,
                    frames: 0,
                    target,
                    last: None,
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
        Some("bench-bridge") => {
            bench_bridge();
            return;
        }
        Some("real-display") => {
            real_display();
            return;
        }
        Some("gate6-watchdog-selftest") => {
            gate6_watchdog_selftest();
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
        Gate6Final, Gate6Ledger, bench_csv_lines, font_registration_check, gate6_env_string,
        gate6_exit_code, gate6_parse_frames, gate6_parse_paint_timeout_ms, gate6_run_step,
        gate6_summary_lines, glyph_outcome,
    };
    use std::time::{Duration, Instant};
    use wordcraft_engine::doc::Pos;
    use wordcraft_engine::{Selection, Session, sample};

    use std::path::{Path, PathBuf};

    /// Batch 259: the last inline PID-derived temp dir in
    /// the workspace tests (the gate6.sh fake-cargo dir)
    /// moves to the bridge `test_support` / shell
    /// `FixtureTempDir` guard standard (batches 244-258):
    /// exclusively created (collision retries the next
    /// name, never adopts or deletes what stands there),
    /// mode 0700 in the Unix mkdir call itself, held
    /// handle + recorded identity on Unix so drop removes
    /// the pathname only while it still names the created
    /// directory, and Drop cleanup including unwind. The
    /// old site adopted whatever stood at the predictable
    /// `wc-gate6-sh-test-{pid}` pathname via
    /// `create_dir_all` — a stale fake `cargo` from a
    /// reused PID would be the one on PATH — and deleted
    /// by pathname only after every assertion passed.
    struct FixtureTempDir {
        path: PathBuf,
        identity: Option<(u64, u64)>,
        #[allow(dead_code)]
        handle: Option<std::fs::File>,
    }

    fn fixture_temp_identity(path: &Path) -> Option<(u64, u64)> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            std::fs::metadata(path)
                .ok()
                .map(|metadata| (metadata.dev(), metadata.ino()))
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }

    impl std::ops::Deref for FixtureTempDir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for FixtureTempDir {
        fn drop(&mut self) {
            // A known identity that no longer matches means
            // the owned directory is gone or replaced;
            // deleting by pathname would destroy the
            // replacement. The held handle pins the inode,
            // so a replacement can never alias the identity.
            if self
                .identity
                .is_some_and(|identity| fixture_temp_identity(&self.path) != Some(identity))
            {
                return;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ =
                    std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o700));
            }
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn fixture_candidate(base: &Path, prefix: &str, unique: u64) -> PathBuf {
        base.join(format!(
            "wc-gate-test-{prefix}-{}-{unique}",
            std::process::id()
        ))
    }

    /// Batch 264 (Dot PR #277 P3): base + first candidate
    /// are injectable so a test can plant a controlled
    /// collision on the first candidate name and prove the
    /// guard retries the next name instead of adopting or
    /// deleting what stands there — the two empty-name
    /// calls in the batch 259 test could not tell an
    /// adopting implementation from an exclusive one.
    fn create_fixture_temp_dir(
        base: &Path,
        prefix: &str,
        first: u64,
    ) -> std::io::Result<FixtureTempDir> {
        assert!(
            !prefix.is_empty()
                && prefix
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "temp dir prefix must be a plain name: {prefix:?}"
        );
        for offset in 0..128u64 {
            let dir = fixture_candidate(base, prefix, first.wrapping_add(offset));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                builder.mode(0o700);
            }
            match builder.create(&dir) {
                Ok(()) => {
                    // Pin the inode before anything can remove
                    // and recreate this pathname; without the
                    // held handle + recorded identity the guard
                    // could not tell its directory from a
                    // replacement, so fail creation (removing
                    // the still-empty dir) instead of arming a
                    // pathname-only delete.
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt as _;
                        let handle = match std::fs::File::open(&dir) {
                            Ok(handle) => handle,
                            Err(error) => {
                                let _ = std::fs::remove_dir(&dir);
                                return Err(error);
                            }
                        };
                        return match handle.metadata() {
                            Ok(metadata) => Ok(FixtureTempDir {
                                path: dir,
                                identity: Some((metadata.dev(), metadata.ino())),
                                handle: Some(handle),
                            }),
                            Err(error) => {
                                drop(handle);
                                let _ = std::fs::remove_dir(&dir);
                                Err(error)
                            }
                        };
                    }
                    #[cfg(not(unix))]
                    return Ok(FixtureTempDir {
                        path: dir,
                        identity: None,
                        handle: None,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("128 temp dir candidates for {prefix:?} already exist"),
        ))
    }

    fn fixture_temp_dir(prefix: &str) -> FixtureTempDir {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let first = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        create_fixture_temp_dir(&std::env::temp_dir(), prefix, first)
            .unwrap_or_else(|error| panic!("create temp dir {prefix:?}: {error}"))
    }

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

    fn ledger(target: usize, t0: Instant) -> Gate6Ledger {
        Gate6Ledger::new(target, Duration::from_millis(100), t0)
    }

    #[test]
    fn gate6_done_requires_one_full_glyph_paint_per_frame_id() {
        let t0 = Instant::now();
        // Happy path: unique ids 1..=target, each painting exactly
        // its expected glyphs, on time. Callbacks may land out of
        // order; paint_ms in the claim is still frame-id order.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(5));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(6)).0,
            Gate6Final::Waiting
        );
        l.submit(2, 12, t0 + Duration::from_millis(6));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(7)).0,
            Gate6Final::Waiting
        );
        l.record_paint(2, 12, 0, 2.0, t0 + Duration::from_millis(9));
        assert_eq!(l.verdict(t0 + Duration::from_millis(9)).0, Gate6Final::Done);
        let fin = l.claim(t0 + Duration::from_millis(9), 123).unwrap();
        assert_eq!(fin.final_state, Gate6Final::Done);
        assert_eq!(fin.frames, 2);
        assert_eq!(fin.paint_ms, [1.0, 2.0]);
        assert_eq!(fin.glyphs, 22);
        assert_eq!(fin.errors, 0);
        assert_eq!(gate6_exit_code(&fin.final_state), 0);
        // Claiming is exactly once (render vs watchdog race).
        assert!(l.claim(t0 + Duration::from_millis(10), 124).is_none());

        // Duplicate callback + missing frame: aggregate samples
        // would read 2/2, but frame 2 never painted -> INVALID.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.submit(2, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(1));
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(2));
        let (state, reason) = l.verdict(t0 + Duration::from_millis(3));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(
            reason
                .unwrap()
                .contains("duplicate paint callback for frame 1")
        );

        // Zero glyph draws in a frame (errors=0) is not paint proof.
        let mut l = ledger(1, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 0, 0, 1.0, t0 + Duration::from_millis(1));
        let (state, reason) = l.verdict(t0 + Duration::from_millis(2));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(reason.unwrap().contains("zero glyphs"));

        // Short glyph count and glyph errors invalidate, as does a
        // callback for a frame that was never submitted.
        for (glyphs, errors, frame) in [(9, 0, 1), (9, 1, 1), (10, 0, 7)] {
            let mut l = ledger(1, t0);
            l.submit(1, 10, t0);
            l.record_paint(frame, glyphs, errors, 1.0, t0 + Duration::from_millis(1));
            assert_eq!(
                l.verdict(t0 + Duration::from_millis(2)).0,
                Gate6Final::Invalid,
                "glyphs={glyphs} errors={errors} frame={frame}"
            );
        }

        // Duplicate / out-of-range submission and a zero-glyph
        // submission are defects before any callback.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.submit(1, 10, t0);
        assert_eq!(l.verdict(t0).0, Gate6Final::Invalid);
        let mut l = ledger(2, t0);
        l.submit(3, 10, t0);
        assert_eq!(l.verdict(t0).0, Gate6Final::Invalid);
        let mut l = ledger(1, t0);
        l.submit(1, 0, t0);
        assert_eq!(l.verdict(t0).0, Gate6Final::Invalid);
    }

    #[test]
    fn gate6_deadline_armed_on_submission_expires_without_render() {
        let t0 = Instant::now();
        // No subsequent render: the watchdog's claim at/after the
        // deadline is what finalizes. Inside the bound: waiting;
        // past it with the callback still missing: INVALID claim.
        let mut l = ledger(1, t0);
        l.submit(1, 10, t0);
        assert!(l.claim(t0 + Duration::from_millis(100), 1).is_none());
        let fin = l.claim(t0 + Duration::from_millis(101), 1).unwrap();
        assert_eq!(fin.final_state, Gate6Final::Invalid);
        assert!(
            fin.reason
                .unwrap()
                .contains("paint callback timeout frame 1")
        );
        assert_ne!(gate6_exit_code(&fin.final_state), 0);

        // Callback completing after its deadline is INVALID even
        // though it eventually landed; exactly at it is on time.
        let mut l = ledger(1, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(101));
        let (state, reason) = l.verdict(t0 + Duration::from_millis(101));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(reason.unwrap().contains("after its deadline"));
        let mut l = ledger(1, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(100));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(100)).0,
            Gate6Final::Done
        );

        // Missing middle frame expires by its own deadline even
        // when a later frame painted.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.submit(2, 10, t0);
        l.record_paint(2, 10, 0, 1.0, t0 + Duration::from_millis(1));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(50)).0,
            Gate6Final::Waiting
        );
        let (state, reason) = l.verdict(t0 + Duration::from_millis(101));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(reason.unwrap().contains("timeout frame 1"));
    }

    #[test]
    fn gate6_progress_between_frames_is_bounded() {
        let t0 = Instant::now();
        // Wedged before the first render/submission.
        let l = ledger(2, t0);
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(100)).0,
            Gate6Final::Waiting
        );
        let (state, reason) = l.verdict(t0 + Duration::from_millis(101));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(reason.unwrap().contains("first frame submission"));

        // Painted frame 1, then no next render/submission.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(10));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(110)).0,
            Gate6Final::Waiting
        );
        let (state, reason) = l.verdict(t0 + Duration::from_millis(111));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(reason.unwrap().contains("next frame submission"));

        // Non-paint invalid waits for its pending frame, then
        // finalizes; if that frame expires instead, timeout wins.
        let mut l = ledger(3, t0);
        l.submit(1, 10, t0);
        l.set_invalid("typing step failed; run INVALID".into());
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(50)).0,
            Gate6Final::Waiting
        );
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(60));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(60)).0,
            Gate6Final::Invalid
        );
        let mut l = ledger(3, t0);
        l.submit(1, 10, t0);
        l.set_invalid("typing step failed; run INVALID".into());
        let (state, reason) = l.verdict(t0 + Duration::from_millis(101));
        assert_eq!(state, Gate6Final::Invalid);
        assert!(reason.unwrap().contains("paint callback timeout"));
    }

    #[test]
    fn gate6_late_submission_cannot_erase_progress_deadline() {
        let t0 = Instant::now();
        // First submission 1ms past the 100ms progress budget,
        // before the watchdog claims: submit must latch the
        // expiry, so the following valid paint (well inside the
        // fresh deadline the late submission would have granted
        // itself) still finalizes INVALID, never DONE.
        let mut l = ledger(1, t0);
        l.submit(1, 10, t0 + Duration::from_millis(101));
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(102));
        let (state, reason) = l.verdict(t0 + Duration::from_millis(102));
        assert_eq!(state, Gate6Final::Invalid);
        let reason = reason.unwrap();
        assert!(
            reason.contains("progress timeout") && reason.contains("first frame submission"),
            "{reason}"
        );
        let fin = l.claim(t0 + Duration::from_millis(102), 1).unwrap();
        assert_eq!(fin.final_state, Gate6Final::Invalid);
        assert_ne!(gate6_exit_code(&fin.final_state), 0);

        // Control: submission exactly at the deadline is on time.
        let mut l = ledger(1, t0);
        l.submit(1, 10, t0 + Duration::from_millis(100));
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(101));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(101)).0,
            Gate6Final::Done
        );

        // Same erasure after a painted frame: frame 1 paints at
        // +10ms (next-submission deadline +110ms), frame 2 is
        // submitted at +111ms and paints validly — still INVALID.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(10));
        l.submit(2, 10, t0 + Duration::from_millis(111));
        l.record_paint(2, 10, 0, 1.0, t0 + Duration::from_millis(112));
        let (state, reason) = l.verdict(t0 + Duration::from_millis(112));
        assert_eq!(state, Gate6Final::Invalid);
        let reason = reason.unwrap();
        assert!(
            reason.contains("progress timeout") && reason.contains("next frame submission"),
            "{reason}"
        );
        let fin = l.claim(t0 + Duration::from_millis(112), 1).unwrap();
        assert_eq!(fin.final_state, Gate6Final::Invalid);
        assert_ne!(gate6_exit_code(&fin.final_state), 0);

        // Control: next submission exactly at its deadline, then
        // a valid paint, is DONE.
        let mut l = ledger(2, t0);
        l.submit(1, 10, t0);
        l.record_paint(1, 10, 0, 1.0, t0 + Duration::from_millis(10));
        l.submit(2, 10, t0 + Duration::from_millis(110));
        l.record_paint(2, 10, 0, 1.0, t0 + Duration::from_millis(111));
        assert_eq!(
            l.verdict(t0 + Duration::from_millis(111)).0,
            Gate6Final::Done
        );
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
        // Defense in depth: even a zero-target ledger is Invalid.
        let l = ledger(0, Instant::now());
        assert_eq!(l.verdict(Instant::now()).0, Gate6Final::Invalid);
    }

    #[test]
    fn gate6_env_unset_vs_malformed_distinguished() {
        // Unset -> None -> documented defaults.
        assert_eq!(gate6_env_string("WC_GATE6_FRAMES", None), Ok(None));
        assert_eq!(
            gate6_parse_frames(
                gate6_env_string("WC_GATE6_FRAMES", None)
                    .unwrap()
                    .as_deref()
            ),
            Ok(300)
        );
        // Set to valid Unicode -> parsed (and still validated).
        assert_eq!(
            gate6_env_string("WC_GATE6_FRAMES", Some("42".into())),
            Ok(Some("42".to_string()))
        );
        assert!(
            gate6_parse_frames(
                gate6_env_string("WC_GATE6_FRAMES", Some("0".into()))
                    .unwrap()
                    .as_deref()
            )
            .is_err()
        );
        // Set but not valid Unicode -> malformed INVALID, never
        // the silent default `var().ok()` used to produce.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let raw = std::ffi::OsString::from_vec(vec![0xff, 0xfe]);
            for name in ["WC_GATE6_FRAMES", "WC_GATE6_PAINT_TIMEOUT_MS"] {
                let err = gate6_env_string(name, Some(raw.clone())).unwrap_err();
                assert!(err.contains(name) && err.contains("INVALID"), "{err}");
            }
        }
        // Timeout parsing mirrors the frame-count discipline.
        assert_eq!(gate6_parse_paint_timeout_ms(None), Ok(10_000));
        assert_eq!(gate6_parse_paint_timeout_ms(Some("250")), Ok(250));
        for bad in ["0", "-5", "soon", ""] {
            assert!(gate6_parse_paint_timeout_ms(Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn gate6_sh_propagates_real_display_exit_status() {
        // Fake cargo: bench-native passes, real-display exits with the
        // status under test. gate6.sh must forward it verbatim so an
        // INVALID run fails the script and a valid run passes.
        let dir = fixture_temp_dir("gate6-sh");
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
    }

    /// Batch 259: the wc-gate fixture guard itself —
    /// unique dirs, private from creation, drop cleanup
    /// with the sibling untouched, and a replacement
    /// directory at the owned pathname surviving drop
    /// byte-exact.
    #[test]
    fn fixture_temp_dir_unique_private_and_identity_checked() {
        // Batch 279 (Dot PR #296 P3): a setgid TMPDIR
        // makes the kernel add the setgid bit to every
        // new subdirectory (02700) even though mkdir
        // asked for 0700 and group/other still have no
        // access, so the exact-mode oracle below stands
        // under a controlled non-setgid parent instead
        // of the ambient temp dir.
        let base = fixture_temp_dir("batch279-base");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&*base, std::fs::Permissions::from_mode(0o700))
                .expect("clear inherited setgid on controlled parent");
            let mode = std::fs::metadata(&*base)
                .expect("controlled parent metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o7777, 0o700, "controlled parent is not setgid");
        }
        let first = create_fixture_temp_dir(&base, "batch259-guard", 0)
            .expect("first guard under controlled parent");
        let second = create_fixture_temp_dir(&base, "batch259-guard", 1)
            .expect("second guard under controlled parent");
        assert_ne!(&*first, &*second, "each call owns its own directory");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&*first)
                .expect("temp dir metadata")
                .permissions()
                .mode();
            // Mode observed when the helper returns; the
            // 0700-in-mkdir timing itself is the builder
            // call above, not something this read can prove.
            assert_eq!(mode & 0o7777, 0o700, "temp dir is private on return");
        }
        std::fs::write(first.join("cargo"), b"fake").expect("write fixture file");
        let first_path = first.to_path_buf();
        drop(first);
        assert!(!first_path.exists(), "drop removes contents and dir");
        assert!(second.exists(), "sibling guard untouched");
        #[cfg(unix)]
        {
            // Replace the owned directory with a sentinel
            // tree; drop must not delete the replacement.
            let owned = fixture_temp_dir("batch259-replace");
            let owned_path = owned.to_path_buf();
            std::fs::remove_dir_all(&owned_path).expect("remove owned dir");
            std::fs::create_dir_all(&owned_path).expect("create replacement");
            std::fs::write(owned_path.join("sentinel"), b"keep").expect("write sentinel");
            drop(owned);
            assert_eq!(
                std::fs::read(owned_path.join("sentinel")).expect("sentinel survives"),
                b"keep",
                "replacement directory survives guard drop"
            );
            std::fs::remove_dir_all(&owned_path).ok();
        }
        // Batch 279: the inherited-setgid branch itself,
        // explicit — under a setgid parent the child
        // stands 02700 with group/other still shut out.
        // Batch 280 (Dot PR #297 P3): this leg must not
        // skip silently. The controlled parent is
        // process-owned, so on Linux the setgid setup
        // must read back exactly 02700 and the leg must
        // run — a setup regression asking for 0700
        // instead fails here rather than passing with
        // every child assertion skipped. Only non-Linux
        // Unix may skip, and then explicitly by name,
        // where the kernel refuses the setgid bit
        // itself (parent group is not one of this
        // process's groups).
        // Batch 281 (Dot PR #298 P3): process-owned is
        // not process-group-owned. A setgid TMPDIR whose
        // group is outside this process's groups makes
        // the base inherit that foreign group; clearing
        // setgid does not change the group, so re-applying
        // 02700 is silently stripped to 0700 and the
        // Linux assert below false-reds though the guard
        // is correct. Chgrp the controlled parent to this
        // process's egid first and verify the group
        // stands there — the fixture's group membership
        // is then proven independent of the ambient
        // TMPDIR, and a 0700 read-back afterwards is a
        // real setup regression, not ambient noise.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
            let egid = unsafe { libc::getegid() };
            let c_base = std::ffi::CString::new((*base).as_os_str().as_bytes())
                .expect("controlled parent path has no NUL");
            assert_eq!(
                unsafe { libc::chown(c_base.as_ptr(), libc::uid_t::MAX, egid) },
                0,
                "chgrp controlled parent to process egid: {}",
                std::io::Error::last_os_error()
            );
            assert_eq!(
                std::fs::metadata(&*base)
                    .expect("controlled parent metadata")
                    .gid(),
                egid,
                "controlled parent group is the process egid"
            );
            std::fs::set_permissions(&*base, std::fs::Permissions::from_mode(0o2700))
                .expect("make controlled parent setgid");
            let parent_mode = std::fs::metadata(&*base)
                .expect("setgid parent metadata")
                .permissions()
                .mode();
            #[cfg(target_os = "linux")]
            assert_eq!(
                parent_mode & 0o7777,
                0o2700,
                "setgid setup must stand exactly 02700 on the process-owned parent"
            );
            let mut leg_ran = false;
            if parent_mode & 0o2000 != 0 {
                leg_ran = true;
                let child = create_fixture_temp_dir(&base, "batch279-setgid", 0)
                    .expect("guard under setgid parent");
                let mode = std::fs::metadata(&*child)
                    .expect("setgid child metadata")
                    .permissions()
                    .mode();
                assert_eq!(
                    mode & 0o7777,
                    0o2700,
                    "setgid parent is inherited, nothing else is"
                );
                assert_eq!(mode & 0o077, 0, "group/other have no access");
            }
            #[cfg(target_os = "linux")]
            assert!(leg_ran, "inherited-setgid leg must run on Linux");
            #[cfg(not(target_os = "linux"))]
            if !leg_ran {
                eprintln!(
                    "skipping inherited-setgid leg: kernel refused the setgid bit on the controlled parent (mode {:o})",
                    parent_mode & 0o7777
                );
            }
        }
    }

    /// Batch 264 (Dot PR #277 P3): a controlled collision
    /// on the first candidate name. An implementation that
    /// adopts the planted directory (create_dir_all) or
    /// deletes it to make room passes the empty-name calls
    /// above; here the sentinel must survive byte-exact
    /// and the guard must own exactly the next candidate.
    #[test]
    fn fixture_temp_dir_collision_retries_next_name() {
        let base = fixture_temp_dir("batch264-base");
        let planted = fixture_candidate(&base, "batch264-collision", 41);
        std::fs::create_dir(&planted).expect("plant collision");
        std::fs::write(planted.join("sentinel"), b"keep").expect("write sentinel");
        let created = create_fixture_temp_dir(&base, "batch264-collision", 41)
            .expect("collision retries the next candidate");
        assert_eq!(
            &*created,
            fixture_candidate(&base, "batch264-collision", 42).as_path(),
            "guard owns the next candidate, not the planted directory"
        );
        assert_eq!(
            std::fs::read(planted.join("sentinel")).expect("sentinel survives"),
            b"keep",
            "planted directory untouched byte-exact"
        );
        let created_path = created.to_path_buf();
        drop(created);
        assert!(!created_path.exists(), "drop removes the owned candidate");
        assert_eq!(
            std::fs::read(planted.join("sentinel")).expect("sentinel survives drop"),
            b"keep",
            "drop does not reach the planted directory"
        );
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

//! FontBridge (issue #5): classify glyph runs NativeGlyph vs
//! FallbackRaster, and guard GPUI family-name collisions.
//!
//! GPUI `paint_glyph` is monochrome and takes no synth bold/italic,
//! x_scale, variable-font coords, or TTC index; `resolve_font` matches
//! only family+weight+style. Runs the API cannot represent must go to
//! per-run micro-raster instead of silently rendering wrong (Step 1
//! PARTIAL contract). A second face registering under a family+weight+
//! style already taken by different bytes would silently resolve to the
//! wrong face, so collisions get a synthetic unique family name
//! `__wc_<hash>` (the GPUI layer rewrites the name table of its byte
//! copy to match before `add_fonts`; if that ever fails, the run falls
//! back to raster — never a wrong-face glyph).

use std::collections::HashMap;
use std::sync::Arc;

/// POD description of an engine face, decoupled from engine types so the
/// classifier is unit-testable with synthetic faces.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceKey {
    pub family: String,
    pub style: String,
    pub weight: f32,
    pub italic: bool,
    /// TTC face index; GPUI cannot select index > 0.
    pub index: u32,
    /// Variable-font axis coords; empty = default instance.
    pub coords: Vec<([u8; 4], f32)>,
    pub has_color_glyphs: bool,
    /// Hash of the face bytes (see [`hash_bytes`]); identity for
    /// collision detection.
    pub data_hash: u64,
}

impl FaceKey {
    /// Build from engine face fields (the face type itself is not
    /// re-exported by wordcraft-engine; callers pass fields off the
    /// `Draw::Glyphs` face handle).
    #[allow(clippy::too_many_arguments)]
    pub fn from_fields(
        family: &str,
        style: &str,
        weight: f32,
        italic: bool,
        index: u32,
        coords: Vec<([u8; 4], f32)>,
        has_color_glyphs: bool,
        data: &[u8],
    ) -> Self {
        Self {
            family: family.into(),
            style: style.into(),
            weight,
            italic,
            index,
            coords,
            has_color_glyphs,
            data_hash: hash_bytes(data),
        }
    }

    /// What GPUI `resolve_font` can distinguish.
    fn resolve_key(&self) -> (String, u32, bool) {
        (self.family.clone(), self.weight.round() as u32, self.italic)
    }
}

/// Deterministic FNV-1a; identity only, not cryptographic.
pub fn hash_bytes(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Per-run traits GPUI cannot express.
#[derive(Clone, Copy, Debug, Default)]
pub struct RunTraits {
    pub synth_bold: bool,
    pub synth_italic: bool,
    pub x_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    SynthBold,
    SynthItalic,
    XScale,
    VariableCoords,
    TtcIndex,
    ColorGlyphs,
    /// Twin-family collision whose SFNT name rewrite is impossible:
    /// the face cannot be registered under a synthetic family, so
    /// native paint would resolve to the wrong face.
    RegistrationUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunClass {
    NativeGlyph,
    FallbackRaster(Vec<FallbackReason>),
}

impl RunClass {
    pub fn is_native(&self) -> bool {
        matches!(self, RunClass::NativeGlyph)
    }
}

/// Classify one glyph run. All applicable reasons are reported so the
/// fallback ratio can be broken down in wc-gate stats.
pub fn classify(face: &FaceKey, traits: RunTraits) -> RunClass {
    let mut reasons = Vec::new();
    if traits.synth_bold {
        reasons.push(FallbackReason::SynthBold);
    }
    if traits.synth_italic {
        reasons.push(FallbackReason::SynthItalic);
    }
    if (traits.x_scale - 1.0).abs() > 0.001 {
        reasons.push(FallbackReason::XScale);
    }
    if !face.coords.is_empty() {
        reasons.push(FallbackReason::VariableCoords);
    }
    if face.index > 0 {
        reasons.push(FallbackReason::TtcIndex);
    }
    if face.has_color_glyphs {
        reasons.push(FallbackReason::ColorGlyphs);
    }
    if reasons.is_empty() {
        RunClass::NativeGlyph
    } else {
        RunClass::FallbackRaster(reasons)
    }
}

/// Result of registering a face for GPUI resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    /// Family name the GPUI layer must resolve (and register bytes
    /// under): the real family, or `__wc_<hash>` on collision.
    pub gpui_family: String,
    pub collision: bool,
}

/// Tracks family+weight+style ownership. First face wins the real
/// family name; a later *different* face (different bytes) under the
/// same resolve key is a twin-family collision and gets a synthetic
/// unique family. Re-registering the same bytes is idempotent.
/// A registration settled against the actual font bytes: collision
/// rewrite already proven (or proven impossible) before any scene op
/// commits to native paint. `rewritten_bytes` is `Some` only on
/// collision; otherwise the painter registers the original face bytes.
#[derive(Clone, Debug)]
pub struct SettledRegistration {
    pub registration: Registration,
    /// Exact bytes to pass to GPUI `add_fonts`: original face bytes,
    /// or the SFNT-rewritten copy on twin-family collision. Cached
    /// once per face identity, shared by every run of the face.
    pub bytes: Arc<Vec<u8>>,
    pub rewritten: bool,
}

#[derive(Default)]
pub struct FontBridge {
    owners: HashMap<(String, u32, bool), u64>,
    registrations: HashMap<u64, Registration>,
    /// Settled outcome per face identity (data hash); `None` =
    /// registration unavailable, runs must fall back to raster.
    settled: HashMap<u64, Option<SettledRegistration>>,
    /// Face identity memo per engine face id. Engine face ids are
    /// process-unique, monotonic, and faces are never unloaded, so an
    /// id can never be reused for a different face while this bridge
    /// lives; hashing the whole face per run is avoided.
    identities: HashMap<u32, Arc<FaceKey>>,
}

impl FontBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, face: &FaceKey) -> Registration {
        if let Some(r) = self.registrations.get(&face.data_hash) {
            return r.clone();
        }
        let key = face.resolve_key();
        let collision = matches!(self.owners.get(&key), Some(owner) if *owner != face.data_hash);
        let gpui_family = if collision {
            format!("__wc_{:016x}", face.data_hash)
        } else {
            self.owners.insert(key, face.data_hash);
            face.family.clone()
        };
        let reg = Registration {
            gpui_family,
            collision,
        };
        self.registrations.insert(face.data_hash, reg.clone());
        reg
    }

    pub fn collision_count(&self) -> usize {
        self.registrations.values().filter(|r| r.collision).count()
    }

    /// Register `face` and return the exact bytes the GPUI layer must
    /// pass to `add_fonts`. On twin-family collision the bytes are a
    /// rewritten copy whose SFNT `name` table really carries the
    /// synthetic family (nameID 1/4/6/16, table + font checksums
    /// recomputed) — not just a Rust-side label, which GPUI/font-kit
    /// would ignore and resolve to the first face. Returns `None` if
    /// the rewrite is impossible (TTC, malformed SFNT): caller must
    /// route the run to FallbackRaster, never register wrong bytes.
    pub fn registration_bytes(
        &mut self,
        face: &FaceKey,
        data: &[u8],
    ) -> Option<(Registration, Vec<u8>)> {
        let settled = self.settle_registration(face, data)?;
        let bytes = (*settled.bytes).clone();
        Some((settled.registration, bytes))
    }

    /// Settle registration against the actual bytes, memoized per
    /// face identity: on collision the SFNT rewrite is attempted
    /// once and the outcome (rewritten bytes, or unavailable) is
    /// cached. Scene extraction must call this BEFORE emitting a
    /// native glyph op, so a run can never commit to a family that
    /// cannot be registered. `None` = route to FallbackRaster with
    /// [`FallbackReason::RegistrationUnavailable`].
    pub fn settle_registration(
        &mut self,
        face: &FaceKey,
        data: &[u8],
    ) -> Option<SettledRegistration> {
        if let Some(outcome) = self.settled.get(&face.data_hash) {
            return outcome.clone();
        }
        let reg = self.register(face);
        let outcome = if reg.collision {
            rewrite_family_name(data, &reg.gpui_family).map(|b| SettledRegistration {
                registration: reg,
                bytes: Arc::new(b),
                rewritten: true,
            })
        } else {
            Some(SettledRegistration {
                registration: reg,
                bytes: Arc::new(data.to_vec()),
                rewritten: false,
            })
        };
        self.settled.insert(face.data_hash, outcome.clone());
        outcome
    }

    /// Memoized face identity per engine face id: `build` (which
    /// hashes the whole face bytes) runs only on first sight of the
    /// id. See `identities` for why the id is a sound lifetime key.
    pub fn face_identity(&mut self, face_id: u32, build: impl FnOnce() -> FaceKey) -> Arc<FaceKey> {
        Arc::clone(
            self.identities
                .entry(face_id)
                .or_insert_with(|| Arc::new(build())),
        )
    }

    /// Settled registration for a previously seen face id, if its
    /// registration was settled and available.
    pub fn registration_for_face(&self, face_id: u32) -> Option<SettledRegistration> {
        let key = self.identities.get(&face_id)?;
        self.settled.get(&key.data_hash).cloned().flatten()
    }
}

// --- SFNT name-table rewrite (issue #5 blocking) ---

fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
fn be_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(off)?,
        *b.get(off + 1)?,
        *b.get(off + 2)?,
        *b.get(off + 3)?,
    ]))
}
fn table_checksum(bytes: &[u8]) -> u32 {
    let mut sum = 0u32;
    let (chunks, rem) = bytes.as_chunks::<4>();
    for c in chunks {
        sum = sum.wrapping_add(u32::from_be_bytes(*c));
    }
    if !rem.is_empty() {
        let mut last = [0u8; 4];
        last[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(last));
    }
    sum
}

/// Read (platform, encoding, language, nameID, string) name records;
/// Windows UTF-16BE decoded, Mac ASCII lossy. For tests/audits.
/// (platform, encoding, language, nameID, string)
pub type NameRecord = (u16, u16, u16, u16, String);

pub fn read_name_records(data: &[u8]) -> Option<Vec<NameRecord>> {
    let (_, tables) = sfnt_tables(data)?;
    let name = tables.iter().find(|(tag, _)| tag == b"name")?.1;
    let count = be_u16(name, 2)? as usize;
    let storage = be_u16(name, 4)? as usize;
    let mut out = Vec::new();
    for i in 0..count {
        let r = 6 + i * 12;
        let (platform, encoding, language, id) = (
            be_u16(name, r)?,
            be_u16(name, r + 2)?,
            be_u16(name, r + 4)?,
            be_u16(name, r + 6)?,
        );
        let len = be_u16(name, r + 8)? as usize;
        let off = storage + be_u16(name, r + 10)? as usize;
        let raw = name.get(off..off + len)?;
        let s = if platform == 3 {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            raw.iter().map(|b| *b as char).collect()
        };
        out.push((platform, encoding, language, id, s));
    }
    Some(out)
}

type SfntTables<'a> = (u32, Vec<([u8; 4], &'a [u8])>);

fn sfnt_tables(data: &[u8]) -> Option<SfntTables<'_>> {
    let flavor = be_u32(data, 0)?;
    // TrueType, OpenType/CFF, Apple TrueType. TTC ('ttcf') rejected:
    // index>0 already falls back, and rewriting a collection is unsafe.
    if !matches!(flavor, 0x0001_0000 | 0x4F54_544F | 0x7472_7565) {
        return None;
    }
    let num = be_u16(data, 4)? as usize;
    let mut tables = Vec::with_capacity(num);
    for i in 0..num {
        let r = 12 + i * 16;
        let tag = [
            *data.get(r)?,
            *data.get(r + 1)?,
            *data.get(r + 2)?,
            *data.get(r + 3)?,
        ];
        let off = be_u32(data, r + 8)? as usize;
        let len = be_u32(data, r + 12)? as usize;
        tables.push((tag, data.get(off..off.checked_add(len)?)?));
    }
    Some((flavor, tables))
}

/// Copy of `data` with nameID 1 (family), 4 (full), 6 (PostScript),
/// 16 (typographic family) set to `family` on Windows (3,1,0x409,
/// UTF-16BE) and Mac (1,0,0) records, other records preserved.
/// Whole font rebuilt: table offsets/checksums + head
/// checkSumAdjustment recomputed so font-kit accepts the copy.
pub fn rewrite_family_name(data: &[u8], family: &str) -> Option<Vec<u8>> {
    if family.is_empty() || !family.is_ascii() {
        return None;
    }
    let (flavor, tables) = sfnt_tables(data)?;
    let old_name = tables.iter().find(|(tag, _)| tag == b"name")?.1;

    // Keep non-rewritten records verbatim; drop 1/4/6/16 (re-added).
    let count = be_u16(old_name, 2)? as usize;
    let storage = be_u16(old_name, 4)? as usize;
    let mut records: Vec<(u16, u16, u16, u16, Vec<u8>)> = Vec::new();
    for i in 0..count {
        let r = 6 + i * 12;
        let id = be_u16(old_name, r + 6)?;
        if matches!(id, 1 | 4 | 6 | 16) {
            continue;
        }
        let len = be_u16(old_name, r + 8)? as usize;
        let off = storage + be_u16(old_name, r + 10)? as usize;
        records.push((
            be_u16(old_name, r)?,
            be_u16(old_name, r + 2)?,
            be_u16(old_name, r + 4)?,
            id,
            old_name.get(off..off + len)?.to_vec(),
        ));
    }
    let utf16: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    for id in [1u16, 4, 6, 16] {
        records.push((3, 1, 0x0409, id, utf16.clone()));
        records.push((1, 0, 0, id, family.as_bytes().to_vec()));
    }
    records.sort_by_key(|r| (r.0, r.1, r.2, r.3));

    // Serialize name table v0.
    let mut name = Vec::new();
    name.extend_from_slice(&0u16.to_be_bytes()); // format
    name.extend_from_slice(&(records.len() as u16).to_be_bytes());
    name.extend_from_slice(&((6 + records.len() * 12) as u16).to_be_bytes());
    let mut strings = Vec::new();
    for (platform, encoding, language, id, bytes) in &records {
        for v in [platform, encoding, language, id] {
            name.extend_from_slice(&v.to_be_bytes());
        }
        name.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        name.extend_from_slice(&(strings.len() as u16).to_be_bytes());
        strings.extend_from_slice(bytes);
    }
    name.extend_from_slice(&strings);

    // Rebuild font: header + directory, tables 4-byte aligned.
    let num = tables.len();
    let pow2 = (usize::BITS - num.leading_zeros() - 1) as u16;
    let search_range = 16u16 << pow2;
    let mut out = Vec::new();
    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&(num as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&pow2.to_be_bytes());
    out.extend_from_slice(&((num as u16 * 16 - search_range).to_be_bytes()));
    let dir_start = out.len();
    out.resize(dir_start + num * 16, 0);

    let mut head_off = None;
    for (i, (tag, bytes)) in tables.iter().enumerate() {
        // Owned replacement body for name/head; other tables verbatim.
        let owned: Option<Vec<u8>> = if tag == b"name" {
            Some(name.clone())
        } else if tag == b"head" {
            if bytes.len() < 12 {
                return None;
            }
            let mut h = bytes.to_vec();
            h[8..12].copy_from_slice(&[0, 0, 0, 0]); // checkSumAdjustment
            Some(h)
        } else {
            None
        };
        let body: &[u8] = owned.as_deref().unwrap_or(bytes);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        if tag == b"head" {
            head_off = Some(out.len());
        }
        let entry = dir_start + i * 16;
        let offset = out.len() as u32;
        out[entry..entry + 4].copy_from_slice(tag);
        out[entry + 4..entry + 8].copy_from_slice(&table_checksum(body).to_be_bytes());
        out[entry + 8..entry + 12].copy_from_slice(&offset.to_be_bytes());
        out[entry + 12..entry + 16].copy_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    // checkSumAdjustment = 0xB1B0AFBA - checksum(whole font, adj=0).
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(table_checksum(&out));
    let head = head_off?;
    out[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(family: &str, hash: u64) -> FaceKey {
        FaceKey {
            family: family.into(),
            style: "Regular".into(),
            weight: 400.0,
            italic: false,
            index: 0,
            coords: vec![],
            has_color_glyphs: false,
            data_hash: hash,
        }
    }

    fn traits() -> RunTraits {
        RunTraits {
            synth_bold: false,
            synth_italic: false,
            x_scale: 1.0,
        }
    }

    #[test]
    fn plain_run_is_native() {
        assert_eq!(classify(&face("Inter", 1), traits()), RunClass::NativeGlyph);
    }

    #[test]
    fn each_unrepresentable_trait_falls_back() {
        let f = face("Inter", 1);
        let cases = [
            (
                RunTraits {
                    synth_bold: true,
                    ..traits()
                },
                FallbackReason::SynthBold,
            ),
            (
                RunTraits {
                    synth_italic: true,
                    ..traits()
                },
                FallbackReason::SynthItalic,
            ),
            (
                RunTraits {
                    x_scale: 0.8,
                    ..traits()
                },
                FallbackReason::XScale,
            ),
        ];
        for (t, reason) in cases {
            assert_eq!(classify(&f, t), RunClass::FallbackRaster(vec![reason]));
        }
        let mut var = face("Inter", 1);
        var.coords = vec![(*b"wght", 650.0)];
        assert_eq!(
            classify(&var, traits()),
            RunClass::FallbackRaster(vec![FallbackReason::VariableCoords])
        );
        let mut ttc = face("Inter", 1);
        ttc.index = 2;
        assert_eq!(
            classify(&ttc, traits()),
            RunClass::FallbackRaster(vec![FallbackReason::TtcIndex])
        );
        let mut color = face("Emoji", 1);
        color.has_color_glyphs = true;
        assert_eq!(
            classify(&color, traits()),
            RunClass::FallbackRaster(vec![FallbackReason::ColorGlyphs])
        );
    }

    #[test]
    fn reasons_accumulate() {
        let mut f = face("Inter", 1);
        f.index = 1;
        let t = RunTraits {
            synth_bold: true,
            x_scale: 1.2,
            ..traits()
        };
        match classify(&f, t) {
            RunClass::FallbackRaster(r) => assert_eq!(r.len(), 3),
            other => panic!("expected fallback, got {other:?}"),
        }
    }

    #[test]
    fn twin_family_collision_gets_synthetic_family() {
        let mut bridge = FontBridge::new();
        let a = bridge.register(&face("Inter", 0xaaaa));
        assert_eq!(a.gpui_family, "Inter");
        assert!(!a.collision);
        // Same family+weight+style, different bytes: would silently
        // resolve to face A in GPUI.
        let b = bridge.register(&face("Inter", 0xbbbb));
        assert!(b.collision);
        assert_eq!(b.gpui_family, "__wc_000000000000bbbb");
        assert_eq!(bridge.collision_count(), 1);
        // Idempotent re-register, and bold twin is a different key.
        assert_eq!(bridge.register(&face("Inter", 0xaaaa)), a);
        let mut bold = face("Inter", 0xcccc);
        bold.weight = 700.0;
        assert!(!bridge.register(&bold).collision);
    }

    fn sample_face_bytes() -> (String, Vec<u8>) {
        use wordcraft_engine::layout::display::{DisplayOptions, Draw, page_display};
        use wordcraft_engine::{Session, sample};
        let mut s = Session::new(sample::sample_document());
        let lay = s.layout();
        let draws = page_display(&s.doc, &lay.pages[0], &DisplayOptions::default());
        for d in &draws {
            if let Draw::Glyphs { face, .. } = d {
                return (face.family.clone(), face.data().to_vec());
            }
        }
        panic!("sample page has no glyph run");
    }

    #[test]
    fn rewrite_really_changes_name_table_and_checksums() {
        let (family, bytes) = sample_face_bytes();
        let rewritten = rewrite_family_name(&bytes, "__wc_deadbeef").expect("rewrite");
        assert_ne!(rewritten, bytes);
        let records = read_name_records(&rewritten).expect("parse rewritten");
        for id in [1u16, 4, 6, 16] {
            for platform in [3u16, 1] {
                assert!(
                    records
                        .iter()
                        .any(|(p, _, _, i, s)| *p == platform && *i == id && s == "__wc_deadbeef"),
                    "missing platform={platform} nameID={id}: {records:?}"
                );
            }
        }
        // No stale family record survives under rewritten IDs.
        assert!(
            !records
                .iter()
                .any(|(_, _, _, i, s)| matches!(i, 1 | 4 | 6 | 16) && s == &family),
            "old family {family} still present"
        );
        // Whole-font checksum magic proves checkSumAdjustment correct.
        assert_eq!(table_checksum(&rewritten), 0xB1B0_AFBA);
        // Twin copies of same bytes get distinct identities.
        let other = rewrite_family_name(&bytes, "__wc_cafef00d").unwrap();
        assert_ne!(rewritten, other);
        assert!(
            read_name_records(&other)
                .unwrap()
                .iter()
                .any(|(_, _, _, i, s)| *i == 1 && s == "__wc_cafef00d")
        );
        // TTC / garbage rejected, never silently passed through.
        assert!(rewrite_family_name(b"ttcf....", "__wc_x").is_none());
        assert!(rewrite_family_name(&[], "__wc_x").is_none());
    }

    #[test]
    fn registration_bytes_rewrites_only_on_collision() {
        let (family, bytes) = sample_face_bytes();
        let mut bridge = FontBridge::new();
        let a = FaceKey::from_fields(&family, "Regular", 400.0, false, 0, vec![], false, &bytes);
        let (reg_a, bytes_a) = bridge.registration_bytes(&a, &bytes).unwrap();
        assert!(!reg_a.collision);
        assert_eq!(bytes_a, bytes, "first face bytes untouched");
        // Twin: same family/weight/style, different bytes (append a
        // byte so hash differs; rewrite rebuild drops trailing junk).
        let mut twin = bytes.clone();
        twin.push(0);
        let b = FaceKey::from_fields(&family, "Regular", 400.0, false, 0, vec![], false, &twin);
        let (reg_b, bytes_b) = bridge.registration_bytes(&b, &twin).unwrap();
        assert!(reg_b.collision);
        assert!(reg_b.gpui_family.starts_with("__wc_"));
        assert!(
            read_name_records(&bytes_b)
                .unwrap()
                .iter()
                .any(|(p, _, _, i, s)| *p == 3 && *i == 1 && s == &reg_b.gpui_family)
        );
        assert_eq!(table_checksum(&bytes_b), 0xB1B0_AFBA);
    }

    #[test]
    fn settle_unavailable_collision_is_cached_none() {
        let mut bridge = FontBridge::new();
        bridge.register(&face("Inter", 0xaaaa));
        // Twin whose bytes cannot be rewritten (TTC/garbage): settle
        // must report unavailable, memoized, never a synthetic family
        // GPUI cannot register.
        let twin = face("Inter", 0xbbbb);
        assert!(bridge.settle_registration(&twin, b"ttcf garbage").is_none());
        assert!(bridge.settle_registration(&twin, b"ttcf garbage").is_none());
        assert!(bridge.registration_bytes(&twin, b"ttcf garbage").is_none());
    }

    #[test]
    fn face_identity_memoized_per_face_id() {
        use std::cell::Cell;
        let mut bridge = FontBridge::new();
        let builds = Cell::new(0);
        let build = |hash| {
            builds.set(builds.get() + 1);
            face("Inter", hash)
        };
        let a = bridge.face_identity(7, || build(0xaaaa));
        let b = bridge.face_identity(7, || build(0xbbbb));
        assert_eq!(builds.get(), 1, "whole-face hash once per face id");
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(a.data_hash, 0xaaaa);
        let c = bridge.face_identity(8, || build(0xbbbb));
        assert_eq!(builds.get(), 2);
        assert_eq!(c.data_hash, 0xbbbb);
    }
}

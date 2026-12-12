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
#[derive(Default)]
pub struct FontBridge {
    owners: HashMap<(String, u32, bool), u64>,
    registrations: HashMap<u64, Registration>,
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
}

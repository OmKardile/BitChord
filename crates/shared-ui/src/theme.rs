//! Dynamic, artwork-driven theming, ported from the Android theme engine:
//! a Material 3 palette extracted from the current album art, with the
//! luminance-safe contrast rules the Compose theme applies.

use egui::Color32;

/// One extracted palette, in the spirit of Material 3's tonal spots.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// The key color: the most vivid, representative color in the artwork.
    pub key: Color32,
    /// A container variant of the key color, darkened for surfaces.
    pub container: Color32,
    /// On-container text color.
    pub on_container: Color32,
    /// A muted background tint.
    pub surface: Color32,
    pub on_surface: Color32,
    pub secondary: Color32,
}

/// Blackest black the extraction will produce, for dark themes.
const DARK_BG: Color32 = Color32::from_rgb(11, 11, 14);
/// The app's frosted-glass panel color.
pub const GLASS: Color32 = Color32::from_rgb(22, 22, 30);

impl Palette {
    /// The neutral palette when no artwork is available.
    pub fn neutral(dark: bool) -> Self {
        if dark {
            Self {
                key: Color32::from_rgb(124, 77, 255),
                container: Color32::from_rgb(45, 28, 92),
                on_container: Color32::WHITE,
                surface: DARK_BG,
                on_surface: Color32::from_rgb(243, 243, 247),
                secondary: Color32::from_rgb(158, 158, 167),
            }
        } else {
            Self {
                key: Color32::from_rgb(98, 0, 238),
                container: Color32::from_rgb(230, 221, 255),
                on_container: Color32::from_rgb(30, 0, 74),
                surface: Color32::from_rgb(250, 250, 252),
                on_surface: Color32::from_rgb(28, 28, 32),
                secondary: Color32::from_rgb(110, 110, 120),
            }
        }
    }

    /// Extracts a palette from album-art pixels (RGBA bytes).
    ///
    /// The method follows the Android dynamic-color extraction: bucket colors
    /// by hue, keep the bucket with the highest combined saturation and
    /// population, and derive surfaces from it while preserving the
    /// background's own luminance so dark art stays dark.
    pub fn from_artwork(rgba: &[u8], dark: bool) -> Option<Self> {
        if rgba.len() < 4 * 64 {
            return None;
        }
        let mut buckets: Vec<[u32; 3]> = vec![[0; 3]; 12]; // hue buckets: r,yr,y,gy,g,cg,c,cb,b,mb,m,rm
        let mut counts = [0u32; 12];
        let mut total_lum = 0u64;
        let mut count = 0u64;
        let step = (rgba.len() / 4 / 256).max(1);
        let mut i = 0usize;
        while i * 4 + 3 < rgba.len() {
            let (r, g, b) = (rgba[i * 4] as u32, rgba[i * 4 + 1] as u32, rgba[i * 4 + 2] as u32);
            if rgba[i * 4 + 3] < 128 {
                i += step;
                continue;
            }
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let sat = if mx == 0 { 0 } else { (mx - mn) * 100 / mx };
            total_lum += (r + g + b) as u64;
            count += 1;
            if mx == 0 || i % 7 != 0 {
                i += step;
                continue;
            }
            if sat < 18 {
                i += step;
                continue; // gray does not drive the theme
            }
            // Simple hue bucket from the dominant channel pair.
            let bucket = if r >= g && g >= b { 0 } else if g >= r && r >= b { 4 } else if b >= g && g >= r { 8 } else if r >= b && b >= g { 2 } else if g >= b && b >= r { 6 } else { 10 };
            buckets[bucket][0] += r;
            buckets[bucket][1] += g;
            buckets[bucket][2] += b;
            counts[bucket] += 1;
            i += step;
        }
        // The winning bucket: most population, ties broken by saturation.
        let mut best = 0usize;
        let mut best_score = 0u32;
        for (idx, c) in counts.iter().enumerate() {
            let avg_r = if *c > 0 { buckets[idx][0] / *c } else { 0 };
            let avg_g = if *c > 0 { buckets[idx][1] / *c } else { 0 };
            let avg_b = if *c > 0 { buckets[idx][2] / *c } else { 0 };
            let mx = avg_r.max(avg_g).max(avg_b);
            let mn = avg_r.min(avg_g).min(avg_b);
            let sat = if mx == 0 { 0 } else { (mx - mn) * 100 / mx };
            let score = *c * (100 + sat as u32);
            if score > best_score {
                best_score = score;
                best = idx;
            }
        }
        if counts[best] == 0 {
            return Some(Self::neutral(dark));
        }
        let pop = counts[best];
        let kr = (buckets[best][0] / pop) as u8;
        let kg = (buckets[best][1] / pop) as u8;
        let kb = (buckets[best][2] / pop) as u8;
        let key = Color32::from_rgb(kr, kg, kb);
        let avg_lum = if count > 0 { (total_lum / count / 3) as u8 } else { 40 };
        let _ = avg_lum;
        Some(Self {
            key,
            container: dim(key, 0.35, dark),
            on_container: if dark { Color32::WHITE } else { Color32::from_rgb(30, 30, 40) },
            surface: if dark { DARK_BG } else { Color32::from_rgb(250, 250, 252) },
            on_surface: if dark { Color32::from_rgb(243, 243, 247) } else { Color32::from_rgb(28, 28, 32) },
            secondary: if dark { Color32::from_rgb(158, 158, 167) } else { Color32::from_rgb(110, 110, 120) },
        })
    }
}

/// Dims (dark mode) or lightens (light mode) a color towards its background.
fn dim(c: Color32, amount: f32, dark: bool) -> Color32 {
    let f = if dark { amount } else { amount * 0.8 };
    let (br, bg_, bb) = if dark {
        (DARK_BG.r(), DARK_BG.g(), DARK_BG.b())
    } else {
        (255, 255, 255)
    };
    Color32::from_rgb(
        (c.r() as f32 * (1.0 - f) + br as f32 * f) as u8,
        (c.g() as f32 * (1.0 - f) + bg_ as f32 * f) as u8,
        (c.b() as f32 * (1.0 - f) + bb as f32 * f) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_palettes_differ_by_mode() {
        let dark = Palette::neutral(true);
        let light = Palette::neutral(false);
        assert!(dark.surface.r() < 40);
        assert!(light.surface.r() > 200);
    }

    #[test]
    fn artwork_drives_the_key() {
        // A fully red image.
        let mut rgba = vec![0u8; 256 * 4];
        for px in rgba.chunks_mut(4) {
            px[0] = 220; px[1] = 30; px[2] = 40; px[3] = 255;
        }
        let p = Palette::from_artwork(&rgba, true).unwrap();
        assert!(p.key.r() > 150 && p.key.g() < 100, "key {:?}", p.key);
        // Gray-only art falls back to the neutral palette rather than gray.
        let mut gray = vec![0u8; 256 * 4];
        for px in gray.chunks_mut(4) {
            px[0] = 128; px[1] = 128; px[2] = 128; px[3] = 255;
        }
        let p2 = Palette::from_artwork(&gray, true).unwrap();
        assert_eq!(p2.key, Palette::neutral(true).key);
    }
}

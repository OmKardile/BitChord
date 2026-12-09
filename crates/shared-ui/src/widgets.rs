//! Frosted-glass widgets, ported from the Compose/Haze surfaces: translucent
//! panels with soft borders, the pill player bar background, and rounded
//! cards.

use crate::theme::{Palette, GLASS};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// A frosted-glass panel: translucent dark fill, hairline border, rounded.
pub fn glass_panel(ui: &mut Ui, palette: &Palette, rounding: f32) -> Rect {
    let rect = ui.available_rect_before_wrap();
    let bg = blend(GLASS, palette.surface, 0.35);
    ui.painter().rect_filled(rect, egui::CornerRadius::from(rounding as u8), bg);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::from(rounding as u8),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
        egui::StrokeKind::Middle,
    );
    rect
}

/// The "key color" hairline the Android app draws under active sections.
pub fn key_underline(ui: &Ui, rect: Rect, palette: &Palette) {
    let bar = Rect::from_min_size(
        rect.min + Vec2::new(0.0, rect.height() - 2.0),
        Vec2::new(rect.width(), 2.0),
    );
    ui.painter().rect_filled(bar, egui::CornerRadius::from(1), palette.key);
}

/// A circular progress ring, as the now-playing scrubber draws around the
/// sleeve.
pub fn progress_ring(ui: &Ui, center: Pos2, radius: f32, fraction: f32, palette: &Palette) {
    let fraction = fraction.clamp(0.0, 1.0);
    // Track.
    ui.painter().circle_stroke(
        center,
        radius,
        Stroke::new(3.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
    );
    // Progress: an arc approximated by segments.
    let segments = 48;
    let drawn = (segments as f32 * fraction).round() as usize;
    for i in 0..drawn {
        let t0 = i as f32 / segments as f32;
        let t1 = (i + 1) as f32 / segments as f32;
        let a0 = -std::f32::consts::FRAC_PI_2 + t0 * std::f32::consts::TAU;
        let a1 = -std::f32::consts::FRAC_PI_2 + t1 * std::f32::consts::TAU;
        let p0 = center + Vec2::new(a0.cos(), a0.sin()) * radius;
        let p1 = center + Vec2::new(a1.cos(), a1.sin()) * radius;
        ui.painter().line_segment([p0, p1], Stroke::new(3.0, palette.key));
    }
}

/// A transport button (unicode glyphs stand in for the vector icon set).
pub fn transport_button(ui: &mut Ui, glyph: &str, size: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hovered = response.hovered();
    let bg = if hovered {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, egui::CornerRadius::from((size * 0.3) as u8), bg);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(size * 0.62),
        Color32::WHITE,
    );
    response.clicked()
}

/// Blend two colors.
pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let (ar, ag, ab) = (a.r(), a.g(), a.b());
    let (br, bg, bb) = (b.r(), b.g(), b.b());
    Color32::from_rgb(
        (ar as f32 * (1.0 - t) + br as f32 * t) as u8,
        (ag as f32 * (1.0 - t) + bg as f32 * t) as u8,
        (ab as f32 * (1.0 - t) + bb as f32 * t) as u8,
    )
}

/// A waveform strip with three bands, as the Automix popup draws.
pub fn waveform(ui: &Ui, rect: Rect, low: &[f32], mid: &[f32], high: &[f32], palette: &Palette) {
    let bands = [(low, palette.key), (mid, palette.container), (high, palette.secondary)];
    let band_h = rect.height() / 3.0;
    for (samples, color) in bands {
        let band_rect = Rect::from_min_size(rect.min + Vec2::new(0.0, band_h * 0.0), Vec2::new(rect.width(), band_h));
        let _ = band_rect;
        if samples.is_empty() {
            continue;
        }
        let step = rect.width() / samples.len() as f32;
        for (i, s) in samples.iter().enumerate() {
            let x = rect.min.x + i as f32 * step;
            let idx = ((i * 4) / samples.len().max(1)).min(samples.len().max(1) - 1);
            let _ = idx;
            let h = (s * (band_h * 0.9)).clamp(1.0, band_h);
            let y = rect.min.y + (band_h - h) / 2.0;
            let bar = Rect::from_min_size(Pos2::new(x, y), Vec2::new((step * 0.7).max(1.0), h));
            ui.painter().rect_filled(bar, egui::CornerRadius::from(1), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_midpoint() {
        let a = Color32::from_rgb(0, 0, 0);
        let b = Color32::from_rgb(200, 200, 200);
        let m = blend(a, b, 0.5);
        assert!((m.r() as i32 - 100).abs() <= 2, "r {}", m.r());
    }
}

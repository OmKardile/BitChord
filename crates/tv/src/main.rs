//! BitChord for TV, ported from the `tv/` module: the 10-foot UI. Big focus
//! cards, remote-friendly navigation (arrows + OK), no hover states, and the
//! same queue underneath.

use egui::{Align2, Color32, FontId, Layout, Sense, Vec2};

struct TvApp {
    focus: usize,
    items: Vec<(String, String)>,
    playing: bool,
}

impl Default for TvApp {
    fn default() -> Self {
        Self {
            focus: 0,
            items: [
                ("Never Gonna Give You Up", "Rick Astley"),
                ("One More Time", "Daft Punk"),
                ("Dreams", "Fleetwood Mac"),
                ("Money Trees", "Kendrick Lamar"),
                ("Let It Happen", "Tame Impala"),
                ("Cirrus", "Bonobo"),
            ]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect(),
            playing: false,
        }
    }
}

impl eframe::App for TvApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Remote navigation.
        ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowRight) {
                self.focus = (self.focus + 1).min(self.items.len() - 1);
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.focus = self.focus.saturating_sub(1);
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                self.focus = (self.focus + 3).min(self.items.len() - 1);
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                self.focus = self.focus.saturating_sub(3);
            }
            if i.key_pressed(egui::Key::Enter) {
                self.playing = !self.playing;
            }
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::from_rgb(8, 8, 12)).inner_margin(40.0))
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("BitChord").size(42.0).strong());
                ui.label(egui::RichText::new("Listen Together \u{2022} Your library").size(20.0).weak());
                ui.add_space(30.0);
                ui.horizontal(|ui| {
                    for (idx, (title, artist)) in self.items.iter().enumerate() {
                        let focused = idx == self.focus;
                        let size = if focused { 240.0 } else { 190.0 };
                        let (rect, response) = ui.allocate_exact_size(Vec2::new(size, size + 40.0), Sense::click());
                        let bg = if focused { Color32::from_rgb(124, 77, 255) } else { Color32::from_rgb(30, 30, 44) };
                        ui.painter().rect_filled(rect, egui::CornerRadius::from(16), bg);
                        ui.painter().text(rect.center() - Vec2::new(0.0, 20.0), Align2::CENTER_CENTER, "\u{1F3B5}", FontId::proportional(64.0), Color32::WHITE);
                        ui.painter().text(rect.left_bottom() + Vec2::new(12.0, -44.0), Align2::LEFT_BOTTOM, title, FontId::proportional(if focused { 18.0 } else { 14.0 }), Color32::WHITE);
                        ui.painter().text(rect.left_bottom() + Vec2::new(12.0, -24.0), Align2::LEFT_BOTTOM, artist, FontId::proportional(12.0), Color32::from_gray(180));
                        if response.clicked() {
                            self.focus = idx;
                            self.playing = true;
                        }
                    }
                });
                ui.with_layout(Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let glyph = if self.playing { "PAUSED" } else { "NOW PLAYING" };
                    if let Some((title, artist)) = self.items.get(self.focus) {
                        ui.label(egui::RichText::new(format!("{glyph}: {title} \u{2014} {artist}")).size(20.0).strong());
                    }
                    ui.label(egui::RichText::new("Use \u{2190}\u{2192}\u{2191}\u{2193} and OK").weak());
                });
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 720.0]).with_title("BitChord TV"),
        ..Default::default()
    };
    eframe::run_native("BitChord TV", options, Box::new(|_cc| Ok(Box::<TvApp>::default())))
}

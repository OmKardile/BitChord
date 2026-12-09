//! BitChord for Wear OS, ported from the `wearos/` module: a round,
//! one-glance remote over the phone's playback. Volume, play/pause, next,
//! and the current title \u{2014} sized for a wrist.

use egui::{Align2, Color32, FontId, Sense, Vec2};

struct WearApp {
    playing: bool,
    title: String,
    volume: f32,
}

impl Default for WearApp {
    fn default() -> Self {
        Self {
            playing: true,
            title: "Never Gonna Give You Up".into(),
            volume: 0.6,
        }
    }
}

impl eframe::App for WearApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::BLACK))
            .show(ctx, |ui| {
                let screen = ui.min_rect();
                let center = screen.center();
                // The watch face: a filled circle.
                ui.painter().circle_filled(center, screen.height() / 2.0 - 4.0, Color32::from_rgb(16, 16, 22));
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);
                    ui.label(egui::RichText::new(&self.title).size(15.0).strong().color(Color32::WHITE));
                    ui.label(egui::RichText::new("Rick Astley").size(11.0).color(Color32::from_gray(150)));
                    ui.add_space(8.0);
                    ui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let (rect, response) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::click());
                        ui.painter().circle_filled(rect.center(), 23.0, Color32::from_rgb(60, 60, 80));
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "\u{23ED}", FontId::proportional(20.0), Color32::WHITE);
                        if response.clicked() {
                            // next()
                        }
                        let (rect, response) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::click());
                        ui.painter().circle_filled(rect.center(), 28.0, Color32::from_rgb(124, 77, 255));
                        let glyph = if self.playing { "\u{23F8}" } else { "\u{25B6}" };
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(24.0), Color32::WHITE);
                        if response.clicked() {
                            self.playing = !self.playing;
                        }
                    });
                });
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([350.0, 350.0]).with_title("BitChord Wear"),
        ..Default::default()
    };
    eframe::run_native("BitChord Wear", options, Box::new(|_cc| Ok(Box::<WearApp>::default())))
}

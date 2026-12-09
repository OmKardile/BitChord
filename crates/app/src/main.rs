//! The BitChord desktop app, ported from the Android `app/` module: sidebar
//! navigation (Search, Home, New, Library, Playlists), the frosted-glass
//! player bar, the full-screen player with word-synced lyrics, the queue with
//! its tiered sections, Listen Together, and the settings screens.

use bitchord_media::{QueueCoordinator, RepeatMode, SleepTimer};
use bitchord_shared::model::*;
use bitchord_shared::model::QueueTier;
use bitchord_shared::playback::settings::Settings;
use bitchord_shared_ui::lyrics::{LyricsDoc, LyricsSettings, LyricLine};
use bitchord_shared_ui::theme::Palette;
use bitchord_shared_ui::widgets;
use egui::{Align2, Color32, FontId, Layout, Rect, Sense, Vec2};
use std::time::Instant;

/// The screens the sidebar reaches, as the web player's routes lay them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Search,
    New,
    Library(LibrarySection),
    Settings(SettingsTab),
    ListenTogether,
    Downloads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibrarySection {
    Recent,
    Artists,
    Albums,
    Songs,
    MadeForYou,
}

impl LibrarySection {
    fn title(&self) -> &'static str {
        match self {
            LibrarySection::Recent => "Recently Added",
            LibrarySection::Artists => "Artists",
            LibrarySection::Albums => "Albums",
            LibrarySection::Songs => "Songs",
            LibrarySection::MadeForYou => "Made for You",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Playback,
    Content,
    Quality,
    Integrations,
    Discord,
    Downloads,
    Desktop,
}

impl SettingsTab {
    fn title(&self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Playback => "Playback",
            SettingsTab::Content => "Content",
            SettingsTab::Quality => "Audio Quality",
            SettingsTab::Integrations => "Integrations",
            SettingsTab::Discord => "Discord Rich Presence",
            SettingsTab::Downloads => "Downloads",
            SettingsTab::Desktop => "Desktop",
        }
    }
}

/// The player's full-screen state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayerView {
    Closed,
    Sleeve,
    Lyrics,
}

struct Track {
    song: Song,
    /// A synthesized placeholder waveform for the mixer popup.
    wave: [Vec<f32>; 3],
}

fn demo_library() -> Vec<Track> {
    let artists = [
        ("Rick Astley", "Whenever You Need Somebody"),
        ("Daft Punk", "Discovery"),
        ("Fleetwood Mac", "Rumours"),
        ("Kendrick Lamar", "good kid, m.A.A.d city"),
        ("Tame Impala", "Currents"),
        ("Billie Eilish", "WHEN WE ALL FALL ASLEEP..."),
        ("Daughter", "If You Leave"),
        ("Bonobo", "The North Borders"),
    ];
    artists
        .iter()
        .enumerate()
        .map(|(i, (artist, album))| Track {
            song: Song {
                video_id: format!("vid{i}"),
                title: match i {
                    0 => "Never Gonna Give You Up".into(),
                    1 => "One More Time".into(),
                    2 => "Dreams".into(),
                    3 => "Money Trees".into(),
                    4 => "Let It Happen".into(),
                    5 => "bad guy".into(),
                    6 => "Youth".into(),
                    _ => "Cirrus".into(),
                },
                artist: artist.to_string(),
                album_name: Some(album.to_string()),
                album_id: Some(format!("alb{i}")),
                duration_text: Some(format!("{}:{:02}", 3 + i / 3, 15 + i * 7 % 45)),
                is_explicit: Some(i == 3),
                ..Default::default()
            },
            wave: [
                (0..48).map(|j| ((j as f32 * 0.9).sin() * 0.5 + 0.5) * 0.8).collect(),
                (0..48).map(|j| ((j as f32 * 0.35).cos() * 0.5 + 0.5) * 0.6).collect(),
                (0..48).map(|j| ((j as f32 * 0.13).sin() * 0.5 + 0.5) * 0.4).collect(),
            ],
        })
    .collect()
}

fn demo_shelves() -> Vec<HomeShelf> {
    let library = demo_library();
    let card = |t: &Track| ShelfItem {
        title: t.song.title.clone(),
        subtitle: t.song.artist.clone(),
        thumbnail_url: None,
        video_id: Some(t.song.video_id.clone()),
        browse_id: None,
        is_video: false,
    };
    vec![
        HomeShelf {
            title: "Quick picks".into(),
            subtitle: "Start radio from a song".into(),
            items: library.iter().take(4).map(|t| card(t)).collect(),
            layout: ShelfLayout::List,
            ..Default::default()
        },
        HomeShelf {
            title: "Listen again".into(),
            items: library.iter().skip(2).take(4).map(|t| card(t)).collect(),
            layout: ShelfLayout::List,
            ..Default::default()
        },
        HomeShelf {
            title: "New releases".into(),
            items: library.iter().skip(1).take(6).map(|t| card(t)).collect(),
            ..Default::default()
        },
        HomeShelf {
            title: "Mixed for you".into(),
            items: library.iter().rev().take(5).map(|t| card(t)).collect(),
            ..Default::default()
        },
    ]
}

fn demo_lyrics() -> LyricsDoc {
    use bitchord_shared_ui::lyrics::parse_lrc;
    LyricsDoc {
        source: "LRCLIB".into(),
        lines: parse_lrc(
            "[00:00.00]Never gonna give you up\n[00:04.00]Never gonna let you down\n\
             [00:08.00]Never gonna run around and desert you\n[00:12.00]\u{266b}\n\
             [00:16.00]Never gonna make you cry\n[00:20.00]Never gonna say goodbye\n\
             [00:24.00]Never gonna tell a lie and hurt you\n",
        ),
    }
}

/// Which demo state to boot into (used by the screenshot suite).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DemoMode {
    #[default]
    Idle,
    Playing,
}

pub struct BitChordApp {
    demo: DemoMode,
    screen: Screen,
    player_view: PlayerView,
    queue: QueueCoordinator,
    library: Vec<Track>,
    shelves: Vec<HomeShelf>,
    search: String,
    search_filter: SearchFilter,
    settings: Settings,
    lyrics: LyricsDoc,
    lyrics_settings: LyricsSettings,
    sleep_timer: SleepTimer,
    palette: Palette,
    /// Simulated playback clock.
    started: Instant,
    position_ms: f32,
    playing: bool,
    volume: f32,
    party_code: String,
    toast: Option<String>,
    /// The Up-Next drawer.
    queue_open: bool,
    /// Screenshot tour mode.
    tour: bool,
}

impl Default for BitChordApp {
    fn default() -> Self {
        let library = demo_library();
        let mut queue = QueueCoordinator::new();
        queue.set_context(library.iter().map(|t| t.song.clone()).collect(), 0);
        let palette = Palette::neutral(true);
        let demo = if std::env::var("BITCHORD_DEMO").as_deref() == Ok("playing") {
            DemoMode::Playing
        } else {
            DemoMode::Idle
        };
        let playing = demo == DemoMode::Playing;
        let position_ms = if playing { 78_000.0 } else { 0.0 };
        Self {
            demo,
            screen: Screen::Home,
            player_view: PlayerView::Closed,
            queue,
            library,
            shelves: demo_shelves(),
            search: String::new(),
            search_filter: SearchFilter::Songs,
            settings: Settings::default(),
            lyrics: demo_lyrics(),
            lyrics_settings: LyricsSettings::default(),
            sleep_timer: SleepTimer::new(),
            palette,
            started: Instant::now(),
            position_ms,
            playing,
            volume: 0.8,
            party_code: String::new(),
            toast: None,
            queue_open: false,
            tour: std::env::var("BITCHORD_TOUR").as_deref() == Ok("1"),
        }
    }
}

impl BitChordApp {
    fn set_toast(&mut self, text: &str) {
        self.toast = Some(text.to_string());
        self.started = Instant::now();
    }

    fn current_track(&self) -> Option<&Track> {
        let id = self.queue.current_song()?.video_id.clone();
        self.library.iter().find(|t| t.song.video_id == id)
    }

    fn duration_ms(&self) -> f32 {
        self.queue
            .current_song()
            .and_then(|s| s.duration_text.as_deref())
            .map(|d| duration_millis(Some(d)) as f32)
            .unwrap_or(200_000.0)
    }
}

impl BitChordApp {
    /// Screenshot tour: BITCHORD_TOUR=1 drives the UI through its states on a
    /// timer so the capture script never has to synthesize input.
    fn tour_step(&mut self) {
        let t = self.started.elapsed().as_secs();
        match t {
            0..=4 => { /* home */ }
            5..=9 => self.player_view = PlayerView::Sleeve,
            10..=14 => self.player_view = PlayerView::Lyrics,
            15..=19 => {
                self.player_view = PlayerView::Closed;
                self.queue_open = true;
            }
            20..=24 => {
                self.queue_open = false;
                self.screen = Screen::Search;
                self.search = "daft".into();
            }
            25..=29 => self.screen = Screen::Settings(SettingsTab::Playback),
            30..=34 => self.screen = Screen::ListenTogether,
            35..=39 => self.screen = Screen::Downloads,
            _ => {}
        }
        // Keep the clock moving in tour mode.
        if self.playing {
            self.position_ms = (t as f32 % 200.0) * 1000.0;
        }
    }
}

impl eframe::App for BitChordApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.tour {
            self.tour_step();
        }
        // Advance the simulated clock while playing.
        if self.playing {
            self.position_ms += ctx.input(|i| i.stable_dt) * 1000.0;
            if self.position_ms >= self.duration_ms() {
                if self.queue.next().is_none() {
                    self.playing = false;
                }
                self.position_ms = 0.0;
            }
        }
        // Sleep timer.
        if self.sleep_timer.should_pause_now() {
            self.playing = false;
            self.sleep_timer.cancel();
            self.set_toast("Sleep timer: paused");
        }

        // Artwork-driven theming: in a real run this would sample the loaded
        // cover; the demo palette stands in.
        let bg = self.palette.surface;
        ctx.style_mut(|s| {
            s.visuals = egui::Visuals::dark();
            s.visuals.panel_fill = bg;
            s.visuals.window_fill = bg;
        });

        egui::TopBottomPanel::bottom("player_bar")
            .frame(egui::Frame::none().fill(Color32::from_rgb(18, 18, 26)).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ctx, |ui| self.player_bar(ui));

        egui::SidePanel::left("sidebar")
            .frame(egui::Frame::none().fill(Color32::from_rgb(14, 14, 20)).inner_margin(egui::Margin::symmetric(10, 14)))
            .width_range(180.0..=220.0)
            .show(ctx, |ui| self.sidebar(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(bg).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| match self.screen {
                Screen::Home => self.home(ui),
                Screen::Search => self.search(ui),
                Screen::New => self.new_page(ui),
                Screen::Library(section) => self.library_page(ui, section),
                Screen::Settings(tab) => self.settings_page(ui, tab),
                Screen::ListenTogether => self.listen_together(ui),
                Screen::Downloads => self.downloads_page(ui),
            });

        if self.player_view != PlayerView::Closed {
            self.full_screen_player(ctx);
        }

        if let Some(toast) = &self.toast {
            let toast = toast.clone();
            egui::Window::new("toast")
                .title_bar(false)
                .fixed_pos(egui::pos2(20.0, 20.0))
                .show(ctx, |ui| {
                    ui.label(toast);
                });
            if self.started.elapsed().as_secs() > 3 {
                self.toast = None;
            }
        }

        if self.playing {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

impl BitChordApp {
    fn nav_row(ui: &mut Ui, label: &str, glyph: &str, selected: bool) -> bool {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
        if selected {
            ui.painter().rect_filled(rect, egui::CornerRadius::from(11), Color32::from_rgba_unmultiplied(124, 77, 255, 26));
        }
        ui.painter().text(
            rect.left_center() + Vec2::new(14.0, 0.0),
            Align2::LEFT_CENTER,
            glyph,
            FontId::proportional(16.0),
            Color32::WHITE,
        );
        ui.painter().text(
            rect.left_center() + Vec2::new(40.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            Color32::WHITE,
        );
        response.clicked()
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.heading("BitChord");
        ui.add_space(10.0);
        if Self::nav_row(ui, "Search", "\u{1F50D}", self.screen == Screen::Search) {
            self.screen = Screen::Search;
        }
        if Self::nav_row(ui, "Home", "\u{2302}", self.screen == Screen::Home) {
            self.screen = Screen::Home;
        }
        if Self::nav_row(ui, "New", "\u{2726}", self.screen == Screen::New) {
            self.screen = Screen::New;
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Library").size(12.0).weak());
        for (section, glyph) in [
            (LibrarySection::Recent, "\u{1F552}"),
            (LibrarySection::Artists, "\u{1F3A4}"),
            (LibrarySection::Albums, "\u{1F4BC}"),
            (LibrarySection::Songs, "\u{266B}"),
            (LibrarySection::MadeForYou, "\u{2728}"),
        ] {
            if Self::nav_row(ui, section.title(), glyph, self.screen == Screen::Library(section)) {
                self.screen = Screen::Library(section);
            }
        }
        ui.add_space(8.0);
        if Self::nav_row(ui, "Listen Together", "\u{1F91D}", self.screen == Screen::ListenTogether) {
            self.screen = Screen::ListenTogether;
        }
        if Self::nav_row(ui, "Downloads", "\u{2B07}", self.screen == Screen::Downloads) {
            self.screen = Screen::Downloads;
        }
        if Self::nav_row(ui, "Settings", "\u{2699}", matches!(self.screen, Screen::Settings(_))) {
            self.screen = Screen::Settings(SettingsTab::Appearance);
        }
    }

    fn player_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // Artwork: click to open the full player.
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
            if response.clicked() {
                self.open_player(PlayerView::Sleeve);
            }
            ui.painter().rect_filled(rect, egui::CornerRadius::from(8), self.palette.container);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "\u{266B}", FontId::proportional(20.0), self.palette.key);
            ui.vertical(|ui| {
                if let Some(song) = self.queue.current_song() {
                    ui.label(egui::RichText::new(&song.title).strong());
                let subtitle = format!("{} \u{2022} {}", song.artist, song.album_name.as_deref().unwrap_or(""));
                ui.label(egui::RichText::new(subtitle).size(12.0).weak());
                } else {
                    ui.label("Nothing playing");
                }
            });
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                // Right cluster: volume, up next, repeat, shuffle.
                ui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false));
                if widgets::transport_button(ui, "\u{1F53E}", 26.0) {
                    self.queue_open = !self.queue_open;
                }
                let repeat_glyph = match self.queue.repeat_mode() {
                    RepeatMode::Off => "\u{21BB}",
                    RepeatMode::All => "\u{21BB}!",
                    RepeatMode::One => "\u{21BB}1",
                };
                if widgets::transport_button(ui, repeat_glyph, 26.0) {
                    self.queue.cycle_repeat();
                }
                if widgets::transport_button(ui, "\u{1F500}", 26.0) {
                    self.queue.toggle_shuffle();
                }
                // Transport.
                if widgets::transport_button(ui, "\u{23ED}", 34.0) {
                    self.queue.next();
                    self.position_ms = 0.0;
                }
                let play_glyph = if self.playing { "\u{23F8}" } else { "\u{25B6}" };
                if widgets::transport_button(ui, play_glyph, 40.0) {
                    self.playing = !self.playing;
                }
                if widgets::transport_button(ui, "\u{23EE}", 34.0) {
                    self.queue.previous(self.position_ms as f64 / 1000.0);
                    self.position_ms = 0.0;
                }
            });
        });
        // Scrubber.
        let total = self.duration_ms().max(1.0);
        let frac = (self.position_ms / total).clamp(0.0, 1.0);
        ui.add_space(2.0);
        let rect = ui.available_rect_before_wrap();
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 6.0));
        ui.painter().rect_filled(bar, egui::CornerRadius::from(3), Color32::from_gray(60));
        let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, 6.0));
        ui.painter().rect_filled(fill, egui::CornerRadius::from(3), self.palette.key);
        let response = ui.allocate_rect(bar, Sense::click_and_drag());
        if response.clicked() || response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.position_ms = ((pos.x - bar.min.x) / bar.width()).clamp(0.0, 1.0) * total;
            }
        }
        // Open the full player on artwork click.
    }

    fn open_player(&mut self, view: PlayerView) {
        self.player_view = view;
    }

    fn full_screen_player(&mut self, ctx: &egui::Context) {
        egui::Area::new(egui::Id::new("full_player"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let screen = ui.ctx().screen_rect();
                ui.allocate_new_ui(egui::UiBuilder::default().max_rect(screen), |ui| {
                    // Full-bleed background from the palette.
                    let bg = widgets::blend(self.palette.surface, self.palette.container, 0.35);
                    ui.painter().rect_filled(screen, egui::CornerRadius::from(0), bg);
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        if ui.button("\u{2715} Close").clicked() {
                            self.player_view = PlayerView::Closed;
                        }
                        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                            let lyrics_glyph = if self.player_view == PlayerView::Lyrics { "\u{1F39B}!" } else { "\u{1F39B}" };
                            if ui.button(lyrics_glyph).clicked() {
                                self.player_view = if self.player_view == PlayerView::Lyrics { PlayerView::Sleeve } else { PlayerView::Lyrics };
                            }
                        });
                    });
                    ui.add_space(16.0);
                    if self.player_view == PlayerView::Lyrics {
                        self.lyrics_screen(ui);
                    } else {
                        self.sleeve_screen(ui);
                    }
                });
            });
    }

    fn sleeve_screen(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            let size = 260.0;
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
            ui.painter().rect_filled(rect, egui::CornerRadius::from(20), self.palette.container);
            widgets::progress_ring(ui, rect.center(), size / 2.0 + 8.0, (self.position_ms / self.duration_ms().max(1.0)).clamp(0.0, 1.0), &self.palette);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "\u{1F3B5}", FontId::proportional(80.0), self.palette.key);
            if response.clicked() {
                self.playing = !self.playing;
            }
            ui.add_space(20.0);
            if let Some(song) = self.queue.current_song() {
                ui.label(egui::RichText::new(&song.title).size(24.0).strong());
                let subtitle = format!("{} \u{2022} {}", song.artist, song.album_name.as_deref().unwrap_or(""));
                ui.label(egui::RichText::new(subtitle).size(12.0).weak());
            }
            // The "stats for nerds" block.
            if self.settings.show_nerd_stats {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("opu 139 kbps \u{2022} 48 kHz \u{2022} not normalized").size(11.0).weak());
            }
            // Sleep timer countdown.
            if let Some(left) = self.sleep_timer.remaining_ms() {
                ui.label(egui::RichText::new(format!("Sleep: {}:{:02}", left / 60000, left / 1000 % 60)).size(12.0).weak());
            }
            let total = self.duration_ms().max(1.0);
            ui.add(egui::Slider::new(&mut self.position_ms, 0.0..=total).show_value(false));
        });
    }

    fn lyrics_screen(&mut self, ui: &mut Ui) {
        let pos = self.position_ms as i64;
        let active = self.lyrics.active_line(pos, &self.lyrics_settings);
        let lines = self.lyrics.window_around(active, 4);
        ui.add_space(30.0);
        for (idx, alpha) in lines {
            let line: &LyricLine = &self.lyrics.lines[idx];
            let text = if line.blank { "\u{266B}".to_string() } else { line.text() };
            let color = if alpha >= 1.0 { Color32::WHITE } else { Color32::from_gray(120) };
            let size = if alpha >= 1.0 { 22.0 } else { 16.0 };
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(&text).size(size).color(color).strong());
            });
            ui.add_space(8.0);
        }
        ui.with_layout(Layout::bottom_up(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("Lyrics by {}", self.lyrics.source)).size(11.0).weak());
        });
    }

    fn track_row(&mut self, ui: &mut Ui, idx: usize, playing_now: bool) {
        let track = &self.library[idx];
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
        if playing_now {
            ui.painter().rect_filled(rect, egui::CornerRadius::from(8), Color32::from_rgba_unmultiplied(124, 77, 255, 20));
        } else if response.hovered() {
            ui.painter().rect_filled(rect, egui::CornerRadius::from(8), Color32::from_rgba_unmultiplied(255, 255, 255, 10));
        }
        let playing_glyph = if playing_now && self.playing { "\u{266A}" } else { "\u{25B6}" };
        ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, playing_glyph, FontId::proportional(13.0), self.palette.key);
        let explicit = track.song.is_explicit.unwrap_or(false);
        let title = format!("{}{}", track.song.title, if explicit { " \u{1F5F1}" } else { "" });
        ui.painter().text(rect.left_center() + Vec2::new(34.0, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(14.0), Color32::WHITE);
        ui.painter().text(rect.right_center() + Vec2::new(-60.0, 0.0), Align2::RIGHT_CENTER, &track.song.artist, FontId::proportional(12.0), Color32::from_gray(150));
        ui.painter().text(rect.right_center() + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, track.song.duration_text.clone().unwrap_or_default(), FontId::proportional(12.0), Color32::from_gray(120));
        if response.clicked() {
            let songs: Vec<Song> = self.library.iter().map(|t| t.song.clone()).collect();
            self.queue.set_context(songs, idx);
            self.position_ms = 0.0;
            self.playing = true;
            self.demo = DemoMode::Playing;
        }
    }

    fn up_next_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Up Next");
            if ui.button("\u{2715}").clicked() {
                self.queue_open = false;
            }
        });
        ui.add_space(4.0);
        ui.label(egui::RichText::new(format!(
            "{} songs \u{2022} {}",
            self.queue.len(),
            if self.queue.is_shuffled() { "shuffled" } else { "in order" }
        )).size(12.0).weak());
        ui.add_space(8.0);
        egui::ScrollArea::vertical().show_rows(ui, 44.0, self.queue.len(), |ui, range| {
            for i in range {
                let entry = &self.queue.entries()[i];
                let is_current = self.queue.index() == i as i64;
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
                if is_current {
                    ui.painter().rect_filled(rect, egui::CornerRadius::from(10), Color32::from_rgba_unmultiplied(124, 77, 255, 36));
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, egui::CornerRadius::from(10), Color32::from_rgba_unmultiplied(255, 255, 255, 10));
                }
                let glyph = match entry.tier {
                    QueueTier::UserQueue => "\u{2605}",
                    QueueTier::Context => "\u{25B6}",
                    QueueTier::Autoplay => "\u{221E}",
                };
                ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, glyph, FontId::proportional(13.0), self.palette.key);
                ui.painter().text(rect.left_center() + Vec2::new(30.0, -7.0), Align2::LEFT_CENTER, &entry.song.title, FontId::proportional(13.0), Color32::WHITE);
                ui.painter().text(rect.left_center() + Vec2::new(30.0, 9.0), Align2::LEFT_CENTER, &entry.song.artist, FontId::proportional(11.0), Color32::from_gray(150));
                if is_current {
                    ui.painter().text(rect.right_center() + Vec2::new(-8.0, 0.0), Align2::RIGHT_CENTER, if self.playing { "\u{266A}" } else { "\u{2016}" }, FontId::proportional(12.0), self.palette.key);
                }
                if response.clicked() {
                    let id = entry.entry_id.clone();
                    self.queue.skip_to(&id);
                    self.position_ms = 0.0;
                    self.playing = true;
                }
            }
        });
    }

    fn home(&mut self, ui: &mut Ui) {
        ui.heading("Home");
        ui.label(egui::RichText::new("Good evening").weak());
        ui.add_space(10.0);
        let mut clicked: Option<String> = None;
        for shelf in &self.shelves {
            ui.label(egui::RichText::new(&shelf.title).size(18.0).strong());
            if !shelf.subtitle.is_empty() {
                ui.label(egui::RichText::new(&shelf.subtitle).size(12.0).weak());
            }
            ui.add_space(6.0);
            let row_width = if shelf.layout == ShelfLayout::List { 420.0 } else { 640.0 };
            egui::ScrollArea::horizontal().id_source(&shelf.title).max_width(row_width).show_rows(ui, 34.0, shelf.items.len(), |ui, range| {
                for i in range {
                    let item = &shelf.items[i];
                    let label = format!("\u{25B6} {} \u{2014} {}", item.title, item.subtitle);
                    if ui.selectable_label(false, label).clicked() {
                        clicked = item.video_id.clone();
                    }
                }
            });
            ui.add_space(14.0);
        }
        if let Some(vid) = clicked.take() {
            if let Some(idx) = self.library.iter().position(|t| t.song.video_id == vid) {
                let songs: Vec<Song> = self.library.iter().map(|t| t.song.clone()).collect();
                self.queue.set_context(songs, idx);
                self.playing = true;
                self.position_ms = 0.0;
                self.demo = DemoMode::Playing;
                self.open_player(PlayerView::Sleeve);
            }
        }
    }

    fn search(&mut self, ui: &mut Ui) {
        ui.heading("Search");
        ui.text_edit_singleline(&mut self.search);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for filter in SearchFilter::ALL {
                let label = filter.label();
                if ui.selectable_label(self.search_filter == filter, label).clicked() {
                    self.search_filter = filter;
                }
            }
        });
        ui.add_space(10.0);
        let query = self.search.to_lowercase();
        let hits: Vec<usize> = (0..self.library.len())
            .filter(|&i| {
                let s = &self.library[i].song;
                query.is_empty() || s.title.to_lowercase().contains(&query) || s.artist.to_lowercase().contains(&query)
            })
            .collect();
        egui::ScrollArea::vertical().show_rows(ui, 34.0, hits.len(), |ui, range| {
            for &i in &hits[range] {
                let playing_now = self.queue.current_song().map(|s| s.video_id == self.library[i].song.video_id).unwrap_or(false);
                self.track_row(ui, i, playing_now);
            }
        });
    }

    fn new_page(&mut self, ui: &mut Ui) {
        ui.heading("New");
        self.home(ui); // The New page is the home feed's new-music shelves.
    }

    fn library_page(&mut self, ui: &mut Ui, section: LibrarySection) {
        ui.heading(section.title());
        egui::ScrollArea::vertical().show_rows(ui, 34.0, self.library.len(), |ui, range| {
            for i in range {
                let playing_now = self.queue.current_song().map(|s| s.video_id == self.library[i].song.video_id).unwrap_or(false);
                self.track_row(ui, i, playing_now);
            }
        });
    }

    fn downloads_page(&mut self, ui: &mut Ui) {
        ui.heading("Downloads");
        ui.label(egui::RichText::new(format!(
            "Quality: {} \u{2022} Wi-Fi only: {}",
            self.settings.audio_quality_download.label(),
            if self.settings.wifi_only_downloads { "on" } else { "off" },
        )).weak());
        ui.add_space(6.0);
        ui.label("No downloads yet. Downloaded tracks appear here with their formats.");
    }

    fn listen_together(&mut self, ui: &mut Ui) {
        ui.heading("Listen Together");
        ui.label("Create a party and share the code \u{2014} up to five devices listen in sync.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Start a party").clicked() {
                self.party_code = "New code pending".into();
            }
            ui.text_edit_singleline(&mut self.party_code);
            if ui.button("Join").clicked() {
                let _ = &self.party_code;
            }
        });
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Invite link: https://bitchord.kushagrasingh.in/invite/XXXXXX").weak());
    }

    fn settings_page(&mut self, ui: &mut Ui, tab: SettingsTab) {
        ui.heading("Settings");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for t in [SettingsTab::Appearance, SettingsTab::Playback, SettingsTab::Content, SettingsTab::Quality, SettingsTab::Integrations, SettingsTab::Discord, SettingsTab::Downloads, SettingsTab::Desktop] {
                if ui.selectable_label(t == tab, t.title()).clicked() {
                    self.screen = Screen::Settings(t);
                }
            }
        });
        ui.add_space(10.0);
        egui::ScrollArea::vertical().show(ui, |ui| match tab {
            SettingsTab::Appearance => {
                ui.checkbox(&mut self.settings.liquid_glass, "Liquid glass effects");
                ui.checkbox(&mut self.settings.progressive_blur, "Progressive blur");
                ui.checkbox(&mut self.settings.reduce_animation, "Reduce animation");
                ui.checkbox(&mut self.settings.animated_canvas, "Animated album canvas");
                ui.checkbox(&mut self.settings.full_bleed_artwork, "Full-bleed artwork");
            }
            SettingsTab::Playback => {
                ui.checkbox(&mut self.settings.skip_silence, "Skip silence");
                ui.checkbox(&mut self.settings.loudness_normalization, "Loudness normalization");
                ui.checkbox(&mut self.settings.smart_fade_enabled, "Smart fade (Automix)");
                ui.add(egui::Slider::new(&mut self.settings.crossfade_seconds, 0..=12).text("Crossfade (s)"));
                ui.add(egui::Slider::new(&mut self.settings.playback_speed, 0.5..=2.0).text("Playback speed"));
                ui.checkbox(&mut self.settings.show_nerd_stats, "Stats for nerds");
                ui.add_space(8.0);
                ui.label("Sleep timer");
                ui.horizontal(|ui| {
                    for m in bitchord_media::sleep_timer::PRESETS {
                        if ui.button(format!("{m} min")).clicked() {
                            self.sleep_timer.start(m);
                        }
                    }
                    if ui.button("End of track").clicked() {
                        self.sleep_timer.start_after_track();
                        self.set_toast("Pausing at the end of this track");
                    }
                    if ui.button("Off").clicked() {
                        self.sleep_timer.cancel();
                        self.set_toast("Sleep timer off");
                    }
                });
            }
            SettingsTab::Content => {
                ui.checkbox(&mut self.settings.hide_home_videos, "Hide videos on Home");
                ui.checkbox(&mut self.settings.hide_top_picks, "Hide Top Picks");
                ui.checkbox(&mut self.settings.hide_home_moods, "Hide moods");
                ui.checkbox(&mut self.settings.dont_repeat_suggestions, "Don't repeat suggestions");
            }
            SettingsTab::Quality => {
                ui.label(format!("Wi-Fi ceiling: {}", self.settings.audio_quality_wifi.label()));
                ui.label(format!("Mobile ceiling: {}", self.settings.audio_quality_cellular.label()));
                ui.label(format!("Download quality: {}", self.settings.audio_quality_download.detail()));
            }
            SettingsTab::Integrations => {
                ui.checkbox(&mut self.settings.lastfm_enabled, "Scrobble to Last.fm");
                ui.checkbox(&mut self.settings.listenbrainz_enabled, "Scrobble to ListenBrainz");
                ui.label(egui::RichText::new("Spotify: connect your account to play its playlists").weak());
            }
            SettingsTab::Discord => {
                ui.checkbox(&mut self.settings.discord_rpc_enabled, "Rich Presence");
                ui.checkbox(&mut self.settings.discord_use_details, "Show track in details");
                ui.checkbox(&mut self.settings.discord_show_audio_quality, "Show audio quality");
                ui.label(format!("Status: {}", self.settings.discord_status));
            }
            SettingsTab::Downloads => {
                ui.checkbox(&mut self.settings.wifi_only_downloads, "Download over Wi-Fi only");
                ui.checkbox(&mut self.settings.export_downloads, "Export downloads");
                ui.checkbox(&mut self.settings.sync_downloaded_playlists, "Sync downloaded playlists");
            }
            SettingsTab::Desktop => {
                ui.checkbox(&mut self.settings.high_performance_mode, "High performance mode");
                ui.label(format!("Refresh rate: {} Hz", self.settings.performance_refresh_rate));
            }
        });
    }
}

use eframe::egui;
use egui::Ui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 780.0])
            .with_title("BitChord"),
        ..Default::default()
    };
    eframe::run_native(
        "BitChord",
        options,
        Box::new(|_cc| Ok(Box::<BitChordApp>::default())),
    )
}

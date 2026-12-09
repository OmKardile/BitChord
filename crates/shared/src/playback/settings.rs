//! App settings, ported from `AppSettings.kt`: every persisted key, the
//! enums behind them, and the defaults. Stored as a single JSON document on
//! disk (the desktop/web player's equivalent of SharedPreferences).

use serde::{Deserialize, Serialize};

/// Audio quality ceiling for a stream. Priced per hour because the same bytes
/// are spent again on every replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AudioQuality {
    #[serde(rename = "LOW")]
    Low,
    #[serde(rename = "HIGH")]
    High,
    #[default]
    #[serde(rename = "LOSSLESS")]
    Lossless,
}

impl AudioQuality {
    pub fn label(&self) -> &'static str {
        match self {
            AudioQuality::Low => "Low",
            AudioQuality::High => "High",
            AudioQuality::Lossless => "Lossless",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputPcmMode {
    #[serde(rename = "PCM_16")]
    Pcm16,
    #[serde(rename = "FLOAT_32")]
    Float32,
}

impl OutputPcmMode {
    pub fn label(&self) -> &'static str {
        match self {
            OutputPcmMode::Pcm16 => "16-bit PCM",
            OutputPcmMode::Float32 => "32-bit float",
        }
    }
}

/// Which exclusive output, if any, a track is sent to unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BitPerfectMode {
    #[default]
    #[serde(rename = "OFF")]
    Off,
    /// BitChord's own USB Audio Class driver: any OS version, volume set on
    /// the DAC itself.
    #[serde(rename = "USB_DIRECT")]
    UsbDirect,
    /// An exclusive stream to a built-in DAC, for digital audio players.
    #[serde(rename = "DAP_EXCLUSIVE")]
    DapExclusive,
    /// The OS's bit-perfect mixer for a USB DAC.
    #[serde(rename = "USB_ANDROID")]
    UsbAndroid,
}

/// What to keep when a track is saved to the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DownloadQuality {
    #[serde(rename = "STANDARD")]
    Standard,
    #[serde(rename = "HIGH")]
    High,
    #[default]
    #[serde(rename = "LOSSLESS")]
    Lossless,
}

impl DownloadQuality {
    /// Ceiling for the YouTube Opus ladder. `i32::MAX` means "whichever rung
    /// is best".
    pub fn max_kbps(&self) -> i32 {
        match self {
            DownloadQuality::Standard => 128,
            _ => i32::MAX,
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            DownloadQuality::Standard => "Standard",
            DownloadQuality::High => "High",
            DownloadQuality::Lossless => "Lossless",
        }
    }
    pub fn detail(&self) -> &'static str {
        match self {
            DownloadQuality::Standard => "~128 kbps Opus · fits more on the device",
            DownloadQuality::High => "Best audio on offer; source quality first",
            DownloadQuality::Lossless => "Bit-exact if a source has it, best Opus if not",
        }
    }
    pub fn per_track(&self) -> &'static str {
        match self {
            DownloadQuality::Standard => "~4 MB",
            DownloadQuality::High => "~8 MB",
            DownloadQuality::Lossless => "~35 MB",
        }
    }
    pub fn keeps_lossless(&self) -> bool {
        matches!(self, DownloadQuality::Lossless)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    #[serde(rename = "SYSTEM")]
    System,
    #[serde(rename = "LIGHT")]
    Light,
    #[serde(rename = "DARK")]
    Dark,
}

impl ThemeMode {
    pub fn label(&self) -> &'static str {
        match self {
            ThemeMode::System => "System",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        }
    }
}

/// How the app's SF Pro Display is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppFont {
    #[default]
    #[serde(rename = "DEFAULT")]
    Default,
    #[serde(rename = "LEGACY")]
    Legacy,
}

/// Which of the equalizer's two tabs is driving the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EqualizerMode {
    /// The tone pad: tilt, contour, and how wide each is.
    #[default]
    #[serde(rename = "DYNAMIC")]
    Dynamic,
    /// Seven sliders and a preset list.
    #[serde(rename = "MANUAL")]
    Manual,
}

/// Stable persisted ordering for each on-device music library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LocalMusicSort {
    #[default]
    #[serde(rename = "TITLE_ASC")]
    TitleAsc,
    #[serde(rename = "TITLE_DESC")]
    TitleDesc,
    #[serde(rename = "DATE_ADDED")]
    DateAdded,
    #[serde(rename = "DATE_MODIFIED")]
    DateModified,
}

/// Ordering for the track list on an album or playlist page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SongSort {
    #[default]
    #[serde(rename = "DEFAULT")]
    Default,
    #[serde(rename = "TRACK_NUMBER")]
    TrackNumber,
    #[serde(rename = "TITLE_ASC")]
    TitleAsc,
    #[serde(rename = "TITLE_DESC")]
    TitleDesc,
    #[serde(rename = "DATE_ADDED_ASC")]
    DateAddedAsc,
    #[serde(rename = "DATE_ADDED_DESC")]
    DateAddedDesc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RepeatMode {
    #[default]
    #[serde(rename = "OFF")]
    Off,
    #[serde(rename = "ALL")]
    All,
    #[serde(rename = "ONE")]
    One,
}

/// Crossfade lengths offered, in seconds; 0 is off.
pub const CROSSFADE_CHOICES: [u32; 5] = [0, 3, 6, 9, 12];

pub const DEFAULT_UPGRADE_LENGTH_SLACK_SECONDS: u32 = 3;

/// The whole settings document. Field names mirror the SharedPreferences keys
/// of the Android app one-for-one, so a backup from one loads in the other.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // --- Audio quality ---
    pub audio_quality_wifi: AudioQuality,
    pub audio_quality_cellular: AudioQuality,
    pub upgrade_length_slack_seconds: u32,
    pub audio_quality_download: DownloadQuality,
    pub wifi_only_downloads: bool,
    pub export_downloads: bool,
    pub sync_downloaded_playlists: bool,
    pub download_liked_songs: bool,

    // --- Playback ---
    pub crossfade_seconds: u32,
    pub smart_fade_enabled: bool,
    pub automix_art_transition: bool,
    pub automix_mini_art_transition: bool,
    pub sleep_timer_fade_out: bool,
    pub automix_performance_mode: crate::playback::automix_visual::AutomixPerformanceMode,
    pub skip_silence: bool,
    pub output_pcm_mode: OutputPcmMode,
    pub prefer_usb_dac: bool,
    pub bit_perfect_mode: BitPerfectMode,
    pub usb_allow_fixed_volume: bool,
    pub convert_for_limited_dac: bool,
    pub loudness_normalization: bool,
    pub loudness_off_on_speaker: bool,
    pub dolby_atmos: bool,
    pub direct_source_stream: bool,
    pub youtube_premium_audio: bool,
    pub spatial_audio: bool,

    // --- Equalizer ---
    pub equalizer_enabled: bool,
    pub equalizer_mode: EqualizerMode,
    pub equalizer_tone_x: i32,
    pub equalizer_tone_y: i32,
    pub equalizer_focused: bool,
    pub equalizer_balance: f32,
    pub equalizer_bands: Vec<f32>,
    pub playback_speed: f32,

    // --- Appearance / behavior ---
    pub theme_mode: ThemeMode,
    pub app_font: AppFont,
    pub autoplay: bool,
    pub shuffle_enabled: bool,
    pub repeat_mode: RepeatMode,
    pub show_nerd_stats: bool,
    pub show_best_part: bool,
    pub show_listen_together_button: bool,
    pub audio_cache_limit_bytes: u64,
    pub reduce_animation: bool,
    pub onboarding_complete: bool,
    pub high_performance_mode: bool,
    pub performance_refresh_rate: u32,
    pub stop_on_task_removed: bool,
    pub hide_volume_bar: bool,
    pub hide_status_bar_in_player: bool,
    pub hide_song_status: bool,
    pub hide_lyrics_preview: bool,
    pub lyrics_card_logo: bool,
    pub show_queue_history: bool,
    pub swipe_to_play_next: bool,
    pub dont_repeat_suggestions: bool,
    pub prefer_music_only: bool,
    pub hide_recents: bool,
    pub hide_home_videos: bool,
    pub hide_top_picks: bool,
    pub hide_home_moods: bool,
    pub square_video_thumbnails: bool,
    pub smart_version_alignment: bool,
    pub reduce_dynamic_blur: bool,
    pub disable_blend_effects: bool,
    pub liquid_glass: bool,
    pub glass_performance: String,
    pub progressive_blur: bool,
    pub lyrics_blur: bool,
    pub lyrics_offset_ms: i32,
    pub translation_language: String,
    pub animated_canvas: bool,
    pub canvas_over_cellular: bool,
    pub disable_spotify_canvas: bool,
    pub spotify_canvas_auto_hide: bool,
    pub prioritize_spotify_canvas: bool,
    pub signature_api_enabled: bool,
    pub signature_api_url: String,
    pub full_bleed_artwork: bool,
    pub full_bleed_detail_artwork: bool,
    pub show_total_duration: bool,
    pub player_theme: String,
    pub legacy_mesh_gradient: bool,
    pub last_player_screen: String,

    // --- Lyrics ---
    pub synced_lyrics: bool,
    pub lyrics_sources: Vec<String>,
    pub lyrics_sources_seen: Vec<String>,
    pub lyrics_source_order: Vec<String>,
    pub prioritize_syllable_sync: bool,

    // --- Library / sorting ---
    pub replay_genres: bool,
    pub filter_non_music_audio: bool,
    pub show_cache_folder: bool,
    pub local_music_sort: LocalMusicSort,
    pub downloaded_music_sort: LocalMusicSort,
    pub library_sort: SongSort,
    pub detail_song_sorts: std::collections::HashMap<String, SongSort>,
    pub local_music_view_type: String,
    pub downloaded_music_view_type: String,
    pub local_music_folder_uri: String,

    // --- Storage / connectivity ---
    pub webdav_url: String,
    pub webdav_username: String,
    pub smb_host: String,
    pub smb_share: String,
    pub smb_base_path: String,
    pub smb_username: String,
    pub pinned_playlists: Vec<String>,

    // --- Scrobbling ---
    pub lastfm_enabled: bool,
    pub lastfm_username: String,
    pub lastfm_session_key: String,
    pub lastfm_api_key: String,
    pub lastfm_secret: String,
    pub lastfm_endpoint: String,
    pub lastfm_scrobble_enabled: bool,
    pub lastfm_now_playing: bool,
    pub lastfm_primary_artist_only: bool,
    pub scrobble_min_duration: u32,
    pub scrobble_delay_percent: u32,
    pub scrobble_delay_seconds: u32,
    pub listenbrainz_enabled: bool,
    pub listenbrainz_token: String,
    pub listenbrainz_primary_artist_only: bool,

    // --- Spotify / Discord ---
    pub spotify_spdc_token: String,
    pub discord_username: String,
    pub discord_name: String,
    pub discord_avatar: String,
    pub discord_rpc_enabled: bool,
    pub discord_use_details: bool,
    pub discord_show_audio_quality: bool,
    pub discord_advanced_mode: bool,
    pub discord_status: String,
    pub discord_activity_type: String,
    pub discord_activity_name: String,
    pub discord_button_1_text: String,
    pub discord_button_1_visible: bool,
    pub discord_button_2_text: String,
    pub discord_button_2_visible: bool,
    pub discord_info_dismissed: bool,

    // --- Housekeeping ---
    pub last_version_code: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio_quality_wifi: AudioQuality::Lossless,
            audio_quality_cellular: AudioQuality::Lossless,
            upgrade_length_slack_seconds: DEFAULT_UPGRADE_LENGTH_SLACK_SECONDS,
            audio_quality_download: DownloadQuality::Lossless,
            wifi_only_downloads: true,
            export_downloads: false,
            sync_downloaded_playlists: false,
            download_liked_songs: false,

            crossfade_seconds: 0,
            smart_fade_enabled: false,
            automix_art_transition: true,
            automix_mini_art_transition: true,
            sleep_timer_fade_out: true,
            automix_performance_mode: crate::playback::automix_visual::AutomixPerformanceMode::Balanced,
            skip_silence: false,
            output_pcm_mode: OutputPcmMode::Float32,
            prefer_usb_dac: false,
            bit_perfect_mode: BitPerfectMode::Off,
            usb_allow_fixed_volume: false,
            convert_for_limited_dac: true,
            loudness_normalization: true,
            loudness_off_on_speaker: false,
            dolby_atmos: false,
            direct_source_stream: false,
            youtube_premium_audio: false,
            spatial_audio: false,

            equalizer_enabled: false,
            equalizer_mode: EqualizerMode::Dynamic,
            equalizer_tone_x: 0,
            equalizer_tone_y: 0,
            equalizer_focused: false,
            equalizer_balance: 0.0,
            equalizer_bands: vec![0.0; 7],
            playback_speed: 1.0,

            theme_mode: ThemeMode::System,
            app_font: AppFont::Default,
            autoplay: true,
            shuffle_enabled: false,
            repeat_mode: RepeatMode::Off,
            show_nerd_stats: false,
            show_best_part: false,
            show_listen_together_button: true,
            audio_cache_limit_bytes: 2 * 1024 * 1024 * 1024,
            reduce_animation: false,
            onboarding_complete: false,
            high_performance_mode: false,
            performance_refresh_rate: 120,
            stop_on_task_removed: false,
            hide_volume_bar: false,
            hide_status_bar_in_player: true,
            hide_song_status: false,
            hide_lyrics_preview: false,
            lyrics_card_logo: true,
            show_queue_history: false,
            swipe_to_play_next: true,
            dont_repeat_suggestions: true,
            prefer_music_only: false,
            hide_recents: false,
            hide_home_videos: false,
            hide_top_picks: false,
            hide_home_moods: false,
            square_video_thumbnails: false,
            smart_version_alignment: true,
            reduce_dynamic_blur: false,
            disable_blend_effects: false,
            liquid_glass: true,
            glass_performance: "balanced".into(),
            progressive_blur: true,
            lyrics_blur: true,
            lyrics_offset_ms: 0,
            translation_language: String::new(),
            animated_canvas: true,
            canvas_over_cellular: true,
            disable_spotify_canvas: false,
            spotify_canvas_auto_hide: true,
            prioritize_spotify_canvas: false,
            signature_api_enabled: false,
            signature_api_url: String::new(),
            full_bleed_artwork: true,
            full_bleed_detail_artwork: true,
            show_total_duration: true,
            player_theme: "default".into(),
            legacy_mesh_gradient: false,
            last_player_screen: "sleeve".into(),

            synced_lyrics: true,
            lyrics_sources: vec![
                "lrclib".into(),
                "youtube".into(),
            ],
            lyrics_sources_seen: Vec::new(),
            lyrics_source_order: Vec::new(),
            prioritize_syllable_sync: true,

            replay_genres: true,
            filter_non_music_audio: false,
            show_cache_folder: false,
            local_music_sort: LocalMusicSort::TitleAsc,
            downloaded_music_sort: LocalMusicSort::DateAdded,
            library_sort: SongSort::Default,
            detail_song_sorts: std::collections::HashMap::new(),
            local_music_view_type: "list".into(),
            downloaded_music_view_type: "list".into(),
            local_music_folder_uri: String::new(),

            webdav_url: String::new(),
            webdav_username: String::new(),
            smb_host: String::new(),
            smb_share: String::new(),
            smb_base_path: String::new(),
            smb_username: String::new(),
            pinned_playlists: Vec::new(),

            lastfm_enabled: false,
            lastfm_username: String::new(),
            lastfm_session_key: String::new(),
            lastfm_api_key: String::new(),
            lastfm_secret: String::new(),
            lastfm_endpoint: String::new(),
            lastfm_scrobble_enabled: true,
            lastfm_now_playing: true,
            lastfm_primary_artist_only: false,
            scrobble_min_duration: 30,
            scrobble_delay_percent: 50,
            scrobble_delay_seconds: 0,
            listenbrainz_enabled: false,
            listenbrainz_token: String::new(),
            listenbrainz_primary_artist_only: false,

            spotify_spdc_token: String::new(),
            discord_username: String::new(),
            discord_name: String::new(),
            discord_avatar: String::new(),
            discord_rpc_enabled: false,
            discord_use_details: false,
            discord_show_audio_quality: false,
            discord_advanced_mode: false,
            discord_status: "online".into(),
            discord_activity_type: "LISTENING".into(),
            discord_activity_name: "BitChord".into(),
            discord_button_1_text: "Listen on BitChord".into(),
            discord_button_1_visible: true,
            discord_button_2_text: String::new(),
            discord_button_2_visible: false,
            discord_info_dismissed: false,

            last_version_code: 0,
        }
    }
}

impl Settings {
    /// Loads settings from a JSON file, falling back to defaults.
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Persists settings to a JSON file.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).unwrap())
    }

    /// The quality ceiling in force right now, given whether the current
    /// network charges for data. Metered rather than literally-Wi-Fi: a
    /// tethered hotspot is Wi-Fi that costs money.
    pub fn effective_audio_quality(&self, metered: bool) -> AudioQuality {
        if metered {
            self.audio_quality_cellular
        } else {
            self.audio_quality_wifi
        }
    }

    /// Whether a download may start on the current network.
    pub fn downloads_allowed_now(&self, metered: bool) -> bool {
        !(self.wifi_only_downloads && metered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.audio_quality_wifi, AudioQuality::Lossless);
        assert_eq!(back.crossfade_seconds, 0);
        assert_eq!(back.playback_speed, 1.0);
        assert_eq!(back.equalizer_bands.len(), 7);
    }

    #[test]
    fn per_network_quality() {
        let mut s = Settings::default();
        s.audio_quality_cellular = AudioQuality::Low;
        assert_eq!(s.effective_audio_quality(true), AudioQuality::Low);
        assert_eq!(s.effective_audio_quality(false), AudioQuality::Lossless);
        assert!(!s.downloads_allowed_now(true)); // wifi_only_downloads defaults true
        s.wifi_only_downloads = false;
        assert!(s.downloads_allowed_now(true));
        assert!(s.downloads_allowed_now(false));
    }
}

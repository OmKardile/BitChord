//! The data model shared by every BitChord surface, ported from
//! `shared/src/commonMain/kotlin/com/music/bitchord/data/model/Models.kt`.

use serde::{Deserialize, Serialize};

/// Tier of an item in the playback queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum QueueTier {
    /// Explicitly queued by user ("Play Next", "Add to Queue", or preserved user queue).
    UserQueue,
    /// Part of the active Album, Playlist, or Artist collection context.
    #[default]
    Context,
    /// Dynamically generated radio recommendations appended when context/user queue ends.
    Autoplay,
}

/// Identity of one occurrence in a live queue, independent of its timeline index.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QueueEntryIdentity {
    pub media_id: String,
    pub queue_entry_id: Option<String>,
    /// Zero-based occurrence among entries with the same media and queue-entry ids.
    pub occurrence: usize,
}

/// One credited artist, as YouTube Music itself states them.
///
/// `browse_id` is the artist's own channel, so their page is the one that
/// opens. `None` for the rare run that names an artist without linking one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistRef {
    pub name: String,
    pub browse_id: Option<String>,
}

/// Which rows of one list get the now-playing highlight: the row that was
/// played, not every row that shares its name. See `playing_row_matcher`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaybackSourceType {
    Home,
    Search,
    History,
    Replay,
    Explore,
    Browse,
    SharedLink,
    Queue,
}

/// A playable YouTube Music track.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Song {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail_url: Option<String>,
    pub duration_text: Option<String>,
    /// Browse ids lifted from the row, used by the long-press actions.
    pub artist_id: Option<String>,
    /// Every credited artist, each with their own channel, where the row said so.
    pub artists: Vec<ArtistRef>,
    pub album_id: Option<String>,
    /// Names the album page header, which `album_id` alone can't.
    pub album_name: Option<String>,
    /// A music-video upload rather than the catalogue track.
    pub is_video: bool,
    /// True for a video upload and for its manually selected catalogue match.
    pub is_video_origin: bool,
    /// This track's identity *within one playlist*: the same song added twice is
    /// two entries with two set-video-ids. Present only on rows parsed from a
    /// playlist page.
    pub set_video_id: Option<String>,
    /// Which queue tier this track belongs to in the playback timeline.
    pub queue_tier: QueueTier,
    /// Unique, strictly immutable queue-entry identity assigned when this track
    /// enters the player's queue. Preserved across all stream transformations
    /// and persistence.
    pub queue_entry_id: Option<String>,
    /// The seed title of an explicitly started radio queue.
    pub radio_name: Option<String>,
    /// Explicit content or file URI for local device tracks or downloaded audio.
    pub local_uri: Option<String>,
    /// A premium rendition marker recorded by BitChord for its Downloads list.
    pub download_format: Option<String>,
    /// Real filesystem path backing `local_uri`, when the media store exposes one.
    pub local_path: Option<String>,
    /// Media store timestamps used only to sort device and downloaded libraries.
    pub local_date_added_seconds: Option<i64>,
    pub local_date_modified_seconds: Option<i64>,
    /// Track number within its album, from the file's own tags.
    pub track_number: Option<u32>,
    /// What a non-YouTube source says it can serve this recording at:
    /// `LOSSLESS`, `HIGH` or `LOW`.
    pub source_quality: Option<String>,
    /// Whether a `LOSSLESS` `source_quality` row said it was the hi-res tier. Display only.
    pub source_hi_res: bool,
    /// Explicit-content state from the catalogue; None when that source does not say.
    pub is_explicit: Option<bool>,
    /// The page, collection, or feed section that put this track in the queue.
    pub playback_source: Option<String>,
    pub playback_source_type: Option<PlaybackSourceType>,
    /// Browse id for an album, playlist, or other source page.
    pub playback_source_id: Option<String>,
    /// Feedback token used to remove this entry from the account's listening history.
    pub feedback_token: Option<String>,
}

impl Song {
    /// Legacy derived property: true if and only if `queue_tier` is `Autoplay`.
    pub fn from_autoplay(&self) -> bool {
        self.queue_tier == QueueTier::Autoplay
    }

    /// Title and credit, matched exactly, and nothing else — see Models.kt for
    /// why every id is scoped to where the row came from and so lies when
    /// matched across that boundary.
    pub fn is_same_track_as(&self, other: Option<&Song>) -> bool {
        let Some(other) = other else { return false };
        self.title == other.title && self.artist == other.artist
    }

    /// `duration_text` in milliseconds, or 0 when the row didn't state one.
    pub fn duration_millis(&self) -> i64 {
        duration_millis(self.duration_text.as_deref())
    }
}

/// Parses a `M:SS` or `H:MM:SS` display duration into milliseconds; 0 when it
/// is not a duration.
pub fn duration_millis(text: Option<&str>) -> i64 {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return 0;
    };
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return 0;
    }
    let mut numbers: Vec<i64> = Vec::with_capacity(parts.len());
    for part in parts {
        match part.trim().parse::<i64>() {
            Ok(n) => numbers.push(n),
            Err(_) => return 0,
        }
    }
    let seconds = match numbers.len() {
        2 => numbers[0] * 60 + numbers[1],
        3 => numbers[0] * 3600 + numbers[1] * 60 + numbers[2],
        _ => return 0,
    };
    (seconds * 1000).max(0)
}

/// Artwork at a given pixel size; YouTube serves every size from one URL via a
/// `w<n>-h<n>` hint. Google-hosted avatars use `=s<n>`; YouTube thumbnails are
/// upgraded to a larger rendition.
pub fn artwork_at(url: Option<&str>, px: u32) -> Option<String> {
    let url = url?;
    let sized = replace_size_hint(url, px);
    if is_google_image_host(url) {
        Some(replace_param_size_hint(&sized, px))
    } else if is_youtube_thumbnail_host(url) {
        Some(upgrade_youtube_thumbnail(&sized, px))
    } else {
        Some(sized)
    }
}

impl Song {
    /// See [`artwork_at`].
    pub fn artwork_at(&self, px: u32) -> Option<String> {
        artwork_at(self.thumbnail_url.as_deref(), px)
    }
}

fn replace_size_hint(url: &str, px: u32) -> String {
    // w<digits>-h<digits> -> w{px}-h{px}
    let re = regex_lite(r"w\d+-h\d+");
    re.replace_all(url, &format!("w{px}-h{px}"))
}

fn replace_param_size_hint(url: &str, px: u32) -> String {
    let re = regex_lite(r"=s\d+");
    re.replace_all(url, &format!("=s{px}"))
}

/// A tiny stand-in for a compiled regex: scans for the first match of a simple
/// `\d+`-style pattern. Hand-rolled to keep this crate dependency-free.
fn regex_lite(pattern: &str) -> SizeHintMatcher {
    SizeHintMatcher { pattern: pattern.to_string() }
}

struct SizeHintMatcher {
    pattern: String,
}

impl SizeHintMatcher {
    /// Replaces every occurrence of the simple pattern (literal parts plus
    /// `\d+` runs) with `replacement`.
    fn replace_all<'a>(&self, haystack: &'a str, replacement: &str) -> String {
        // Parse the pattern into literal / digits tokens. A `+` following a
        // token is a quantifier; both of our patterns use it only after
        // `\d`, which is already greedy, so it is dropped.
        let mut tokens: Vec<Token> = Vec::new();
        let mut chars = self.pattern.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c == '\\' {
                chars.next();
                if chars.peek() == Some(&'d') {
                    chars.next();
                    tokens.push(Token::Digits);
                }
            } else if c == '+' {
                // Quantifier: applies to the previous token.
                chars.next();
            } else {
                tokens.push(Token::Literal(c));
                chars.next();
            }
        }
        let chars: Vec<char> = haystack.chars().collect();
        let mut out = String::with_capacity(haystack.len());
        let mut i = 0;
        while i < chars.len() {
            if let Some(len) = match_at(&chars, i, &tokens) {
                out.push_str(replacement);
                i += len;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Token {
    Literal(char),
    Digits,
}

fn match_at(chars: &[char], start: usize, tokens: &[Token]) -> Option<usize> {
    let mut i = start;
    let mut consumed = 0;
    for token in tokens {
        match token {
            Token::Literal(c) => {
                if i < chars.len() && chars[i] == *c {
                    i += 1;
                    consumed += 1;
                } else {
                    return None;
                }
            }
            Token::Digits => {
                let mut any = false;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                    consumed += 1;
                    any = true;
                }
                if !any {
                    return None;
                }
            }
        }
    }
    Some(consumed)
}

fn host_of(url: &str) -> String {
    let rest = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or_else(|| url.split_once("//").map(|(_, r)| r).unwrap_or(url));
    let host = rest
        .split('/')
        .next()
        .unwrap_or(rest)
        .split(':')
        .next()
        .unwrap_or(rest)
        .split('?')
        .next()
        .unwrap_or(rest);
    host.to_ascii_lowercase()
}

fn is_google_image_host(url: &str) -> bool {
    let host = host_of(url);
    host == "ggpht.com"
        || host.ends_with(".ggpht.com")
        || host == "googleusercontent.com"
        || host.ends_with(".googleusercontent.com")
}

fn is_youtube_thumbnail_host(url: &str) -> bool {
    let host = host_of(url);
    host == "i.ytimg.com"
        || host.ends_with(".ytimg.com")
        || host == "img.youtube.com"
        || host.ends_with(".youtube.com")
}

/// YouTube's thumbnail renditions, smallest to largest. Every video has `hqdefault`.
const YT_THUMB_RENDITIONS: &[&str] = &[
    "default", "mqdefault", "hqdefault", "sddefault", "hq720", "maxresdefault",
];

/// The renditions an old or low-resolution upload doesn't have: each answers 404 for it.
const YT_UPGRADED_RENDITIONS: &[&str] = &["sddefault", "hq720", "maxresdefault"];

fn find_yt_thumb_rendition(url: &str) -> Option<(usize, usize, String, String)> {
    // Finds "/<rendition>.<ext>", returning (start, end, rendition, ext).
    let mut search_from = 0;
    while let Some(slash) = url[search_from..].find('/') {
        let start = search_from + slash + 1;
        let rest = &url[start..];
        if let Some(dot) = rest.find('.') {
            let name = &rest[..dot];
            if YT_THUMB_RENDITIONS.contains(&name) {
                let mut end = start + dot;
                // extension runs until a non-alphanumeric
                let bytes = rest.as_bytes();
                let mut j = dot + 1;
                while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                    j += 1;
                }
                end = start + j;
                let ext = rest[dot + 1..j].to_string();
                return Some((start - 1, end, name.to_string(), ext));
            }
        }
        search_from = start;
        if search_from >= url.len() {
            break;
        }
    }
    None
}

fn upgrade_youtube_thumbnail(url: &str, px: u32) -> String {
    let Some((start, end, current, ext)) = find_yt_thumb_rendition(url) else {
        return url.to_string();
    };
    let target = if px >= 480 {
        "maxresdefault"
    } else if px >= 240 {
        "sddefault"
    } else if YT_UPGRADED_RENDITIONS.contains(&current.as_str()) {
        // An upgraded URL read back at a small size comes down to the one
        // every video has, rather than a list row loading a 1280px cover.
        "hqdefault"
    } else {
        return url.to_string();
    };
    if target == current {
        url.to_string()
    } else {
        with_rendition(url, start, end, target, &ext)
    }
}

/// The copy every YouTube video has, for a thumbnail `artwork_at` asked a
/// larger rendition of.
pub fn youtube_thumbnail_fallback(url: &str) -> Option<String> {
    if !is_youtube_thumbnail_host(url) {
        return None;
    }
    let (start, end, current, ext) = find_yt_thumb_rendition(url)?;
    if !YT_UPGRADED_RENDITIONS.contains(&current.as_str()) {
        return None;
    }
    Some(with_rendition(url, start, end, "hqdefault", &ext))
}

/// `url` naming `rendition` instead. The query (`sqp=…&rs=…`) is dropped: it
/// signs the rendition it came with, and the bare path serves any of them.
fn with_rendition(url: &str, start: usize, end: usize, rendition: &str, ext: &str) -> String {
    let replaced = format!(
        "{}{}{}",
        &url[..start],
        format_args!("/{rendition}.{ext}"),
        ""
    );
    let replaced = format!("{replaced}{}", &url[end..]);
    replaced.split('?').next().unwrap_or(&replaced).to_string()
}

/// Artwork for a list row — 52dp at most, so about 140px on a 3x screen.
pub const ROW_ART_PX: u32 = 160;
/// Artwork for a shelf card: 166dp wide, so a little under 450px at 3x.
pub const CARD_ART_PX: u32 = 480;
/// Artwork for a page header, drawn near enough full width.
pub const HEADER_ART_PX: u32 = 720;
/// Artwork handed to the media session — the lock screen, the notification.
pub const NOTIFICATION_ART_PX: u32 = 544;
/// Artwork for the full player — the sleeve and the full-bleed banner both.
pub const PLAYER_ART_PX: u32 = 1200;
/// Memory-cache namespace shared by the player and same-resolution widgets.
pub const PLAYER_ART_MEMORY_CACHE_KEY_EXTRA: &str = "bitchord_player_art_px";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrowseType {
    Album,
    Artist,
    Playlist,
    Other,
}

/// A non-track search result: album, artist or playlist.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseItem {
    pub browse_id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: Option<String>,
    pub r#type: BrowseType,
}

/// Search rows are heterogeneous once filters other than "Songs" are used.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum SearchResult {
    /// The promoted card returned only at the head of an unfiltered search.
    TopTrack { song: Song },
    Track { song: Song },
    Browse { item: BrowseItem },
}

/// YouTube Music's search filters, with the `params` payload each one sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchFilter {
    All,
    Songs,
    Videos,
    Albums,
    Artists,
    Playlists,
    Library,
}

impl SearchFilter {
    pub fn label(&self) -> &'static str {
        match self {
            SearchFilter::All => "All",
            SearchFilter::Songs => "Songs",
            SearchFilter::Videos => "Videos",
            SearchFilter::Albums => "Albums",
            SearchFilter::Artists => "Artists",
            SearchFilter::Playlists => "Playlists",
            SearchFilter::Library => "Library",
        }
    }

    pub fn params(&self) -> Option<&'static str> {
        match self {
            SearchFilter::All => None,
            SearchFilter::Songs => Some("EgWKAQIIAWoKEAkQChAFEAMQBA=="),
            SearchFilter::Videos => Some("EgWKAQIQAWoKEAkQChAFEAMQBA=="),
            SearchFilter::Albums => Some("EgWKAQIYAWoKEAkQChAFEAMQBA=="),
            SearchFilter::Artists => Some("EgWKAQIgAWoKEAkQChAFEAMQBA=="),
            SearchFilter::Playlists => Some("EgWKAQIoAWoKEAkQChAFEAMQBA=="),
            SearchFilter::Library => Some("agIYBA=="),
        }
    }

    pub fn requires_auth(&self) -> bool {
        matches!(self, SearchFilter::Library)
    }

    pub const ALL: [SearchFilter; 7] = [
        SearchFilter::All,
        SearchFilter::Songs,
        SearchFilter::Videos,
        SearchFilter::Albums,
        SearchFilter::Artists,
        SearchFilter::Playlists,
        SearchFilter::Library,
    ];
}

/// A card in a home-feed carousel: either a track (videoId) or an album/playlist (browseId).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShelfItem {
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: Option<String>,
    pub video_id: Option<String>,
    pub browse_id: Option<String>,
    /// A music-video upload rather than a catalogue track: widescreen art.
    pub is_video: bool,
}

/// How a shelf's items are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShelfLayout {
    /// Square cards in one scrolling row.
    #[default]
    Cards,
    /// Track rows, four to a column — Quick picks, Listen again, Recents.
    List,
    /// Widescreen cards for music videos.
    Video,
}

/// The signed-in Google account, as YouTube Music reports it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub email: String,
    pub thumbnail_url: Option<String>,
}

/// One identity the signed-in session can act as: the Google account's own
/// channel, plus any brand channel it owns.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountChannel {
    pub name: String,
    pub subtitle: String,
    pub thumbnail_url: Option<String>,
    /// `X-Goog-PageId`. None for the account's own channel.
    pub page_id: Option<String>,
    /// `context.user.onBehalfOfUser`, from the switcher's `datasyncIdToken`.
    pub data_sync_id: Option<String>,
    /// Whether YouTube's own switcher marks this as the session's active one.
    pub active_on_web: bool,
}

impl AccountChannel {
    /// Identity of the selection, stable across refetches of the list.
    pub fn key(&self) -> &str {
        self.page_id
            .as_deref()
            .or(self.data_sync_id.as_deref())
            .unwrap_or(&self.name)
    }
}

/// One shelf of the home feed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HomeShelf {
    pub title: String,
    pub items: Vec<ShelfItem>,
    /// YouTube's "strapline" — the grey line under a heading.
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub more_browse_id: Option<String>,
    #[serde(default)]
    pub more_params: Option<String>,
    #[serde(default)]
    pub layout: ShelfLayout,
}

impl HomeShelf {
    fn browse_keys(&self) -> std::collections::HashSet<&str> {
        self.items
            .iter()
            .filter_map(|i| i.browse_id.as_deref())
            .collect()
    }
}

/// These shelves without their music videos, and without any shelf that leaves empty.
pub fn without_videos(shelves: &[HomeShelf]) -> Vec<HomeShelf> {
    shelves
        .iter()
        .filter(|shelf| shelf.layout != ShelfLayout::Video)
        .filter_map(|shelf| {
            let items: Vec<ShelfItem> = shelf
                .items
                .iter()
                .filter(|i| !i.is_video)
                .cloned()
                .collect();
            if items.is_empty() {
                None
            } else {
                let mut s = shelf.clone();
                s.items = items;
                Some(s)
            }
        })
        .collect()
}

/// The layout a shelf of items gets, as the web player decides it.
pub fn shelf_layout_for(title: &str, items: &[ShelfItem], from_list: bool) -> ShelfLayout {
    if items.is_empty() {
        return ShelfLayout::Cards;
    }
    let first = &items[0];
    if from_list && first.video_id.is_some() {
        return ShelfLayout::List;
    }
    if title.trim().eq_ignore_ascii_case("Listen again") {
        return ShelfLayout::List;
    }
    if items.iter().filter(|i| i.is_video).count() * 2 > items.len() {
        return ShelfLayout::Video;
    }
    ShelfLayout::Cards
}

/// Share of the smaller shelf's items both must hold for one to count as a repeat of the other.
const REPEAT_SHELF_SHARE: usize = 3; // compared as shared * 5 >= share * 3 (0.6)

/// These shelves minus any that mostly repeat one already on the page.
pub fn without_repeats_of(existing: &[HomeShelf], shelves: &[HomeShelf]) -> Vec<HomeShelf> {
    let mut shown: Vec<HomeShelf> = existing.to_vec();
    let mut out = Vec::new();
    for shelf in shelves {
        let keys = shelf.browse_keys();
        let repeat = !keys.is_empty()
            && shown.iter().any(|other| {
                let other_keys = other.browse_keys();
                let shared = other_keys.intersection(&keys).count();
                let min_len = shelf.items.len().min(other.items.len());
                shared > 0 && shared * 5 >= REPEAT_SHELF_SHARE * min_len
            });
        if !repeat {
            shown.push(shelf.clone());
            out.push(shelf.clone());
        }
    }
    out
}

/// A page of the Home feed, plus the token for the next one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HomeFeed {
    pub shelves: Vec<HomeShelf>,
    pub continuation: Option<String>,
}

/// One server-defined group of the buttons shown on Explore.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoodGenreSection {
    pub title: String,
    pub items: Vec<MoodGenre>,
}

/// A mood or genre button and the exact browse request that it represents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoodGenre {
    pub title: String,
    pub browse_id: String,
    pub params: Option<String>,
    /// First real cover from the category's playlist shelves.
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// YouTube Music's own stripe colour for the button, as RGBA bytes.
    #[serde(default)]
    pub stripe_color: Option<[u8; 4]>,
}

/// The signed-in library, as YouTube Music splits it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryPage {
    pub liked_songs: Vec<Song>,
    pub library_songs: Vec<Song>,
    pub shelves: Vec<HomeShelf>,
    /// Continuation behind `liked_songs`' first page, when there is more.
    #[serde(default)]
    pub liked_continuation: Option<String>,
}

impl LibraryPage {
    pub fn is_empty(&self) -> bool {
        self.liked_songs.is_empty()
            && self.library_songs.is_empty()
            && self.shelves.is_empty()
    }
}

/// A track's thumbs rating on the signed-in account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LikeStatus {
    Like,
    Dislike,
    Indifferent,
}

/// Who can see a playlist. YouTube's own three values, sent verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaylistPrivacy {
    Private,
    Unlisted,
    Public,
}

impl PlaylistPrivacy {
    pub fn label(&self) -> &'static str {
        match self {
            PlaylistPrivacy::Private => "Private",
            PlaylistPrivacy::Unlisted => "Unlisted",
            PlaylistPrivacy::Public => "Public",
        }
    }
    pub fn api_value(&self) -> &'static str {
        match self {
            PlaylistPrivacy::Private => "PRIVATE",
            PlaylistPrivacy::Unlisted => "UNLISTED",
            PlaylistPrivacy::Public => "PUBLIC",
        }
    }
}

/// One of the account's own playlists, as the picker lists them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPlaylist {
    /// The raw id (no `VL`), because that is what the edit endpoint takes.
    pub playlist_id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: Option<String>,
}

impl UserPlaylist {
    /// The same playlist addressed as a page.
    pub fn browse_id(&self) -> String {
        format!("VL{}", self.playlist_id)
    }
}

/// Whether an album or playlist is in the library, and the id that changes that.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryState {
    pub playlist_id: String,
    pub saved: bool,
}

/// Whether an artist's channel is subscribed to, and the channel that changes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionState {
    pub channel_id: String,
    pub subscribed: bool,
}

/// A YouTube Music watch queue to start: what the `next` endpoint is asked for
/// when a station card is tapped.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchTarget {
    pub playlist_id: String,
    #[serde(default)]
    pub video_id: Option<String>,
    #[serde(default)]
    pub params: Option<String>,
}

/// The per-track state that only YouTube can answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongMenu {
    pub like_status: Option<LikeStatus>,
    pub in_library: bool,
    pub add_to_library_token: Option<String>,
    pub remove_from_library_token: Option<String>,
}

/// One step of a playlist reorder: put the entry `set_video_id` directly
/// before `before`, or at the very end of the playlist when `before` is None.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistMove {
    pub set_video_id: String,
    pub before: Option<String>,
}

/// The moves that turn the playlist `current` into `target`, both given as
/// set-video-ids, fewest first. Only the entries outside the longest run
/// already in the right relative order move at all.
pub fn playlist_moves(current: &[String], target: &[String]) -> Vec<PlaylistMove> {
    if current == target {
        return Vec::new();
    }
    if current.len() != target.len() {
        return Vec::new();
    }
    let current_set: std::collections::HashSet<&String> = current.iter().collect();
    let target_set: std::collections::HashSet<&String> = target.iter().collect();
    if current_set != target_set || current_set.len() != current.len() {
        return Vec::new();
    }
    let position: std::collections::HashMap<&String, usize> =
        current.iter().enumerate().map(|(i, id)| (id, i)).collect();
    let indices: Vec<usize> = target.iter().map(|t| position[t]).collect();
    let stay: std::collections::HashSet<usize> =
        longest_increasing_run(&indices).into_iter().collect();
    let mut moves = Vec::new();
    for index in (0..target.len()).rev() {
        if stay.contains(&index) {
            continue;
        }
        moves.push(PlaylistMove {
            set_video_id: target[index].clone(),
            before: target.get(index + 1).cloned(),
        });
    }
    moves
}

/// Indices into `values` of one longest strictly increasing subsequence.
fn longest_increasing_run(values: &[usize]) -> Vec<usize> {
    if values.is_empty() {
        return Vec::new();
    }
    let mut tails: Vec<usize> = vec![0; values.len()];
    let mut previous: Vec<isize> = vec![-1; values.len()];
    let mut length = 0usize;
    for i in 0..values.len() {
        let (mut low, mut high) = (0usize, length);
        while low < high {
            let mid = (low + high) / 2;
            if values[tails[mid]] < values[i] {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        if low > 0 {
            previous[i] = tails[low - 1] as isize;
        }
        tails[low] = i;
        if low == length {
            length += 1;
        }
    }
    // Reconstruct.
    let mut run = Vec::with_capacity(length);
    let mut k = tails[length - 1] as isize;
    while k >= 0 {
        run.push(k as usize);
        k = previous[k as usize];
    }
    run.reverse();
    run
}

/// YouTube Music's own word on how a music video and the song it is a video of
/// line up — the `segmentMap` its Song/Video switch reads.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionTimeMap {
    segments: Vec<Segment>,
}

/// A stretch both cuts share, `duration_ms` long in each.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Segment {
    pub from_start_ms: i64,
    pub to_start_ms: i64,
    pub duration_ms: i64,
}

impl VersionTimeMap {
    pub fn new(mut segments: Vec<Segment>) -> Option<Self> {
        if segments.is_empty() {
            return None; // "a time map needs at least one segment"
        }
        segments.sort_by_key(|s| s.from_start_ms);
        Some(Self { segments })
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Where `position_ms` in the playing cut falls in the other one.
    pub fn map(&self, position_ms: i64) -> i64 {
        for segment in &self.segments {
            if position_ms < segment.from_start_ms {
                return segment.to_start_ms;
            }
            let into = position_ms - segment.from_start_ms;
            if into < segment.duration_ms {
                return segment.to_start_ms + into;
            }
        }
        let last = self.segments.last().unwrap();
        last.to_start_ms + last.duration_ms
    }

    /// The same pairing read from the other side.
    pub fn inverted(&self) -> VersionTimeMap {
        VersionTimeMap {
            segments: self
                .segments
                .iter()
                .map(|s| Segment {
                    from_start_ms: s.to_start_ms,
                    to_start_ms: s.from_start_ms,
                    duration_ms: s.duration_ms,
                })
                .collect(),
        }
    }
}

/// The other version of a track, as YouTube Music pairs it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionPair {
    pub song: Song,
    pub time_map: Option<VersionTimeMap>,
}

/// Still looking for the YouTube Music version of this Spotify track.
pub const SPOTIFY_PENDING_PREFIX: &str = "sp:";
/// Looked, and there is no YouTube Music version to play.
pub const SPOTIFY_MISSING_PREFIX: &str = "sp-miss:";

impl Song {
    pub fn is_match_pending(&self) -> bool {
        self.video_id.starts_with(SPOTIFY_PENDING_PREFIX)
    }
    pub fn is_match_missing(&self) -> bool {
        self.video_id.starts_with(SPOTIFY_MISSING_PREFIX)
    }
    pub fn is_unresolved_spotify(&self) -> bool {
        self.is_match_pending() || self.is_match_missing()
    }
}

/// Which rows of one list get the now-playing highlight. Identity is tried
/// first, list-wide; only when no row *is* the playing track does the name
/// rule apply, and then only the first row it matches.
pub fn playing_row_matcher<'a>(
    rows: &'a [Song],
    current: Option<&Song>,
) -> Box<dyn Fn(usize) -> bool + 'a> {
    let Some(current) = current else {
        return Box::new(|_| false);
    };
    let same_id: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.video_id == current.video_id)
        .map(|(i, _)| i)
        .collect();
    if !same_id.is_empty() {
        // A playlist holding the song twice: its slot says which one.
        if let Some(slot) = &current.set_video_id {
            if same_id
                .iter()
                .any(|&i| rows[i].set_video_id.as_deref() == Some(slot.as_str()))
            {
                let slot = slot.clone();
                let vid = current.video_id.clone();
                return Box::new(move |i: usize| {
                    rows[i].video_id == vid && rows[i].set_video_id.as_deref() == Some(slot.as_str())
                });
            }
        }
        let vid = current.video_id.clone();
        return Box::new(move |i: usize| rows[i].video_id == vid);
    }
    let by_name = rows.iter().position(|r| r.is_same_track_as(Some(current)));
    match by_name {
        Some(idx) => Box::new(move |i: usize| i == idx),
        None => Box::new(|_| false),
    }
}

/// Loadable state of any fetch, mirroring `UiState`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiState<T> {
    Loading,
    Success(T),
    Error(String),
}

impl<T> Default for UiState<T> {
    fn default() -> Self {
        UiState::Loading
    }
}

impl<T> UiState<T> {
    pub fn data(&self) -> Option<&T> {
        match self {
            UiState::Success(data) => Some(data),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_parsing() {
        assert_eq!(duration_millis(Some("3:45")), 225000);
        assert_eq!(duration_millis(Some("1:02:03")), 3723000);
        assert_eq!(duration_millis(Some("bad")), 0);
        assert_eq!(duration_millis(None), 0);
    }

    #[test]
    fn artwork_sizing() {
        // A generic host: the w\d+-h\d+ hint is replaced.
        let url = "https://example.com/a/w544-h544/photo.jpg";
        assert_eq!(
            artwork_at(Some(url), 1200).unwrap(),
            "https://example.com/a/w1200-h1200/photo.jpg"
        );
        // A Google image host: the =s\d+ param hint is replaced.
        let google = "https://lh3.googleusercontent.com/abc=s544";
        assert_eq!(
            artwork_at(Some(google), 1200).unwrap(),
            "https://lh3.googleusercontent.com/abc=s1200"
        );
        // A YouTube thumbnail is upgraded to the rendition for the size.
        let yt = "https://i.ytimg.com/vi/xyz/hqdefault.jpg";
        assert_eq!(
            artwork_at(Some(yt), 1200).unwrap(),
            "https://i.ytimg.com/vi/xyz/maxresdefault.jpg"
        );
        assert_eq!(
            youtube_thumbnail_fallback("https://i.ytimg.com/vi/xyz/maxresdefault.jpg").unwrap(),
            "https://i.ytimg.com/vi/xyz/hqdefault.jpg"
        );
    }

    #[test]
    fn playlist_moves_minimal() {
        let current: Vec<String> = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        // move "d" to front
        let target: Vec<String> = vec!["d".into(), "a".into(), "b".into(), "c".into()];
        let moves = playlist_moves(&current, &target);
        assert!(!moves.is_empty());
        // applying moves conceptually: every entry not in the LIS moves once
        assert!(moves.len() <= 2);
    }

    #[test]
    fn version_time_map_roundtrip() {
        let map = VersionTimeMap::new(vec![Segment {
            from_start_ms: 0,
            to_start_ms: 10_000,
            duration_ms: 30_000,
        }])
        .unwrap();
        assert_eq!(map.map(0), 10_000);
        assert_eq!(map.map(5_000), 15_000);
        assert_eq!(map.map(60_000), 40_000);
        let inverted = map.inverted();
        assert_eq!(inverted.map(10_000), 0);
    }
}

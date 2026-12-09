//! The lyrics view, ported from `PlayerLyrics.kt`'s model: word and syllable
//! timing with the sweep that follows the syllables, per-line highlight, and
//! the offset setting.

use bitchord_shared::model::duration_millis;
use std::time::Duration;

/// One word of a line, with the stretch of the song it is sung over.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricWord {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// Apple's TTML splits long words into syllables; empty when nobody split it.
    pub syllables: Vec<LyricSyllable>,
}

/// One separately timed piece of a word.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricSyllable {
    pub start_ms: i64,
    pub end_ms: i64,
    pub start_char: usize,
    pub end_char: usize,
}

impl LyricWord {
    /// How many of the word's characters have been sung at `position_ms`, as
    /// a fraction. Each syllable fills its own characters over its own time.
    pub fn chars_sung_at(&self, position_ms: i64) -> f32 {
        if position_ms <= self.start_ms {
            return 0.0;
        }
        if position_ms >= self.end_ms {
            return self.text.chars().count() as f32;
        }
        if self.syllables.is_empty() {
            let span = (self.end_ms - self.start_ms).max(1);
            return (position_ms - self.start_ms) as f32 / span as f32 * self.text.chars().count() as f32;
        }
        for syllable in &self.syllables {
            if position_ms < syllable.start_ms {
                return syllable.start_char as f32;
            }
            if position_ms < syllable.end_ms {
                let span = (syllable.end_ms - syllable.start_ms).max(1);
                let through = (position_ms - syllable.start_ms) as f32 / span as f32;
                return syllable.start_char as f32
                    + through * (syllable.end_char - syllable.start_char) as f32;
            }
        }
        self.text.chars().count() as f32
    }
}

/// One line: its words, or a plain unsynced string.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricLine {
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    pub words: Vec<LyricWord>,
    /// Instrumental gap marker (♪).
    pub blank: bool,
}

impl LyricLine {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// Whether this line is active at `position_ms`.
    pub fn active_at(&self, position_ms: i64) -> bool {
        position_ms >= self.start_ms
            && self.end_ms.map(|e| position_ms <= e).unwrap_or(true)
    }

    /// 0..1 of the current word sweep, for the wipe.
    pub fn sweep(&self, position_ms: i64) -> f32 {
        for w in &self.words {
            if position_ms < w.start_ms {
                return 0.0;
            }
            if position_ms <= w.end_ms {
                let total: usize = self.words.iter().map(|w| w.text.chars().count()).sum();
                let _ = total;
                return w.chars_sung_at(position_ms).max(0.0) / (w.text.chars().count().max(1)) as f32;
            }
        }
        1.0
    }
}

/// Parsed `[mm:ss.xx]` LRC into lines.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw in lrc.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        // One or more [time] tags then the text.
        let mut start_ms: Option<i64> = None;
        let mut rest = trimmed;
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some(sec) = parse_lrc_time(tag) {
                start_ms = Some(sec);
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }
        if rest.is_empty() {
            continue;
        }
        let blank = rest == "♪" || rest == "..." || rest.chars().all(|c| c == '♪');
        let words = rest
            .split_whitespace()
            .enumerate()
            .map(|(i, w)| LyricWord {
                start_ms: start_ms.unwrap_or(0) + i as i64 * 400,
                end_ms: start_ms.unwrap_or(0) + i as i64 * 400 + 380,
                text: w.to_string(),
                syllables: Vec::new(),
            })
            .collect();
        lines.push(LyricLine {
            start_ms: start_ms.unwrap_or(0),
            end_ms: None,
            words,
            blank,
        });
    }
    // Give each line an end: the next line's start.
    let mut sorted = lines;
    sorted.sort_by_key(|l| l.start_ms);
    for i in 0..sorted.len() {
        let next_start = sorted.get(i + 1).map(|l| l.start_ms);
        sorted[i].end_ms = next_start;
    }
    sorted
}

fn parse_lrc_time(tag: &str) -> Option<i64> {
    // mm:ss.xx or mm:ss
    let (m, rest) = tag.split_once(':')?;
    let minutes: i64 = m.trim().parse().ok()?;
    let (s, frac) = match rest.split_once('.') {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let seconds: i64 = s.trim().parse().ok()?;
    let hundredths: i64 = if frac.is_empty() {
        0
    } else {
        frac.chars().take(2).collect::<String>().parse().unwrap_or(0)
    };
    Some((((minutes * 60 + seconds) * 100) + hundredths) * 10)
}

/// The offset the user set (their singing runs ahead or behind).
#[derive(Debug, Clone, Default)]
pub struct LyricsSettings {
    pub offset_ms: i32,
    pub blur: bool,
    pub prioritize_syllable_sync: bool,
}

/// A whole lyrics document plus its source, ready to render.
#[derive(Debug, Clone, Default)]
pub struct LyricsDoc {
    pub source: String,
    pub lines: Vec<LyricLine>,
}

impl LyricsDoc {
    /// The active line at a position, honoring the offset.
    pub fn active_line(&self, position_ms: i64, settings: &LyricsSettings) -> Option<usize> {
        let pos = position_ms - settings.offset_ms as i64;
        self.lines.iter().position(|l| l.active_at(pos))
    }

    /// Lines to show around the active one (the Apple-style centered stack).
    pub fn window_around(&self, active: Option<usize>, context: usize) -> Vec<(usize, f32)> {
        match active {
            None => {
                let head = self.lines.len().min(context);
                (0..head).map(|i| (i, 0.35)).collect()
            }
            Some(a) => {
                let from = a.saturating_sub(context);
                let to = (a + context + 1).min(self.lines.len());
                (from..to)
                    .map(|i| {
                        let alpha = if i == a { 1.0 } else { 0.4 };
                        (i, alpha)
                    })
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_sweep_follows_syllables() {
        let word = LyricWord {
            start_ms: 1000,
            end_ms: 2000,
            text: "enough".into(),
            syllables: vec![
                LyricSyllable { start_ms: 1000, end_ms: 1300, start_char: 0, end_char: 1 },
                LyricSyllable { start_ms: 1400, end_ms: 2000, start_char: 1, end_char: 6 },
            ],
        };
        // Before: nothing sung.
        assert_eq!(word.chars_sung_at(500), 0.0);
        assert_eq!(word.chars_sung_at(999), 0.0);
        // First syllable covers chars 0..1 over 1000-1300.
        assert!((word.chars_sung_at(1150) - 0.5).abs() < 0.01);
        // Between syllables: rests on the boundary (char 1).
        assert_eq!(word.chars_sung_at(1350), 1.0);
        // Second syllable 1400-2000 covers chars 1..6.
        assert!((word.chars_sung_at(1700) - 3.5).abs() < 0.01);
        // Done.
        assert_eq!(word.chars_sung_at(2500), 6.0);
    }

    #[test]
    fn lrc_parsing_and_windows() {
        let lrc = "[00:10.00]First line\n[00:14.50]Second line here\n[00:20.00]♪\n";
        let doc = LyricsDoc { source: "lrclib".into(), lines: parse_lrc(lrc) };
        assert_eq!(doc.lines.len(), 3);
        assert_eq!(doc.lines[0].start_ms, 10_000);
        assert_eq!(doc.lines[1].start_ms, 14_500);
        assert!(doc.lines[2].blank);
        // End of line 0 is the start of line 1.
        assert_eq!(doc.lines[0].end_ms, Some(14_500));
        // Active line at 12s.
        let settings = LyricsSettings::default();
        assert_eq!(doc.active_line(12_000, &settings), Some(0));
        // With a -3s offset, 12s reads as 15s: line 1.
        let shifted = LyricsSettings { offset_ms: -3000, ..Default::default() };
        assert_eq!(doc.active_line(12_000, &shifted), Some(1));
    }

    #[test]
    fn duration_from_lrc_time() {
        assert_eq!(parse_lrc_time("01:02.05"), Some(62_050));
        assert_eq!(parse_lrc_time("0:05"), Some(5_000));
        assert_eq!(parse_lrc_time("bad"), None);
    }
}

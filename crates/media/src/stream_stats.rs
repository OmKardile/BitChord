//! Stats for nerds, ported from the now-playing screen's fields: codec, bit
//! depth, sample rate, and the stream-choice summary line.

use serde::{Deserialize, Serialize};

/// Everything the now-playing "stats for nerds" panel shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StreamStats {
    /// e.g. "251 opus 140kbps via ANDROID_MUSIC".
    pub stream_info: String,
    /// e.g. "FLAC 24-bit / 96 kHz", once known.
    pub format: String,
    /// Human name of the codec: "opus", "aac", "flac", "vorbis".
    pub codec: String,
    /// Bit depth, for lossless sources.
    pub bit_depth: Option<u32>,
    /// Sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Source loudness metadata in dB.
    pub loudness_db: Option<f64>,
    /// Whether this stream is a bit-exact lossless copy.
    pub lossless: bool,
}

impl StreamStats {
    /// From Symphonia's own view of the decoded stream.
    pub fn from_symphonia(codec: &str, channels: u32, rate: u32) -> Self {
        let lossless = matches!(codec, "flac" | "alac" | "pcm_s16le" | "pcm_s24le" | "wav");
        Self {
            stream_info: format!("{codec} {channels}ch {rate}Hz"),
            format: format!(
                "{} {}ch / {} kHz",
                codec.to_uppercase(),
                channels,
                rate as f64 / 1000.0
            ),
            codec: codec.to_string(),
            bit_depth: if lossless { Some(16) } else { None },
            sample_rate: Some(rate),
            loudness_db: None,
            lossless,
        }
    }

    /// One line for the debug panel: `"251 opus 140 kbps · 48 kHz · not normalized"`.
    pub fn summary_line(&self) -> String {
        let mut parts = Vec::new();
        if !self.stream_info.is_empty() {
            parts.push(self.stream_info.clone());
        }
        if let Some(rate) = self.sample_rate {
            parts.push(format!("{} kHz", rate as f64 / 1000.0));
        }
        if self.lossless {
            parts.push("lossless".into());
        }
        if let Some(db) = self.loudness_db {
            parts.push(format!("{db:+.1} dB"));
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_shape() {
        let stats = StreamStats {
            stream_info: "251 opus 140 kbps via ANDROID_MUSIC".into(),
            codec: "opus".into(),
            sample_rate: Some(48_000),
            lossless: false,
            loudness_db: Some(-3.2),
            ..Default::default()
        };
        let line = stats.summary_line();
        assert!(line.contains("251 opus"));
        assert!(line.contains("48 kHz"));
        assert!(line.contains("-3.2 dB"));
    }

    #[test]
    fn lossless_detection() {
        let stats = StreamStats::from_symphonia("flac", 2, 96_000);
        assert!(stats.lossless);
        assert_eq!(stats.sample_rate, Some(96_000));
    }
}

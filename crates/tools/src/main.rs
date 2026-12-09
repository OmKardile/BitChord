//! The BitChord tools CLI, porting the `tools/` folder's jobs: run the beat
//! and key analyzer over an audio file and print the analysis the Automix
//! planner would use, plus the party-code helpers.

use bitchord_media::analyzer::analyze;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "bitchord-tools", about = "BitChord command-line tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Analyze a local audio file: tempo, key, structure.
    Analyze { file: PathBuf },
    /// Normalize and validate a party code.
    Code { code: String },
    /// The invite URL for a party code.
    Invite { code: String },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Analyze { file } => {
            let bytes = std::fs::read(&file)?;
            let decoded = bitchord_media::output::decode(&bytes)?;
            // Downmix to mono for the analyzer.
            let mut mono = Vec::with_capacity(decoded.samples.len() / decoded.channels);
            let mut i = 0;
            while i + decoded.channels <= decoded.samples.len() {
                let sum: f32 = decoded.samples[i..i + decoded.channels].iter().sum();
                mono.push(sum / decoded.channels as f32);
                i += decoded.channels;
            }
            let duration = mono.len() as f64 / decoded.sample_rate as f64;
            let analysis = analyze(&mono, decoded.sample_rate, duration, "file");
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "usable": analysis.is_usable(),
                "bpm": analysis.bpm,
                "beatInterval": analysis.beat_interval,
                "beatConfidence": analysis.beat_confidence,
                "key": analysis.key,
                "keyConfidence": analysis.key_confidence,
                "audibleStart": analysis.audible_start_time,
                "contentEnd": analysis.content_end_time,
                "introEnd": analysis.intro_end_time,
                "outroStart": analysis.outro_start_time,
                "vocalProbability": analysis.vocal_probability,
                "codec": decoded.codec,
                "sampleRate": decoded.sample_rate,
                "duration": duration,
            }))?);
        }
        Command::Code { code } => {
            let normalised = normalize_code(&code);
            println!("{normalised}");
        }
        Command::Invite { code } => {
            let normalised = normalize_code(&code);
            println!("https://bitchord.kushagrasingh.in/invite/{normalised}");
        }
    }
    Ok(())
}

fn normalize_code(code: &str) -> String {
    let mut out = String::new();
    for r in code.trim().to_uppercase().chars() {
        if !r.is_alphanumeric() { continue; }
        match r {
            'I' | 'L' => out.push('1'),
            'O' => out.push('0'),
            _ => out.push(r),
        }
    }
    out
}

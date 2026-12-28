//! Makes a karaoke file from a separated voice, for measuring the method:
//! `karaoke_file <voice.f32 (mono, 11 025 Hz)> <lines.json>` prints it as JSON.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use mbl_analysis::{karaoke_file, melody};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).unwrap();
    let voice: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let lines: Vec<karaoke_file::TimedLine> =
        serde_json::from_slice(&std::fs::read(&args[2]).unwrap()).unwrap();
    let notes = melody::melody(&voice, 11_025);
    let made = karaoke_file::make(&lines, &notes);
    println!("{}", serde_json::json!({ "made": made, "notes": notes }));
}

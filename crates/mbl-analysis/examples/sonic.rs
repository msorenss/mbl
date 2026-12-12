//! Prints the sonic features of audio files and the distances between them:
//! `cargo run --release -p mbl-analysis --example sonic -- a.flac b.mp3 …`

#![allow(clippy::print_stdout)]

use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut all = Vec::new();
    for path in std::env::args().skip(1) {
        let started = std::time::Instant::now();
        match mbl_analysis::sonic::analyze_file(Path::new("ffmpeg"), Path::new(&path), None).await {
            Ok(f) => {
                println!(
                    "{path}: {:.1} BPM, energy {:.2}, dynamics {:.2}, brightness {:.2}, pulse {:.2}, key {} {} ({} ms)",
                    f.bpm,
                    f.energy,
                    f.dynamics,
                    f.brightness,
                    f.pulse,
                    ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]
                        [f.key as usize % 12],
                    if f.mode == 1 { "major" } else { "minor" },
                    started.elapsed().as_millis()
                );
                all.push((path, f));
            }
            Err(error) => println!("{path}: {error}"),
        }
    }
    for (i, (a, fa)) in all.iter().enumerate() {
        for (b, fb) in &all[i + 1..] {
            println!("{a} ↔ {b}: {:.3}", fa.distance(fb));
        }
    }
}

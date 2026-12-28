//! The voice of a song with the fast model, for measuring:
//! `ffmpeg -i song -ac 2 -ar 44100 -f f32le - | spleeter_voice <libonnxruntime> <vocals.onnx>
//! <accompaniment.onnx> <threads> > voice.f32` (mono, 11 025 Hz).
#![allow(clippy::unwrap_used, clippy::print_stderr)]

use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).unwrap();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for f in bytes.as_chunks::<8>().0 {
        left.push(f32::from_le_bytes([f[0], f[1], f[2], f[3]]));
        right.push(f32::from_le_bytes([f[4], f[5], f[6], f[7]]));
    }
    drop(bytes);
    let model = mbl_ai::onnx::SpleeterOnnx::open(
        args[1].as_ref(),
        args[2].as_ref(),
        args[3].as_ref(),
        args[4].parse().unwrap(),
    )
    .unwrap();
    let start = std::time::Instant::now();
    let [l, r] = mbl_ai::spleeter::separate_vocals(&model, &left, &right, &mut |_| true).unwrap();
    eprintln!("{:.1}", start.elapsed().as_secs_f32());
    let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| (a + b) / 2.0).collect();
    let mut out = std::io::stdout().lock();
    for c in mono.chunks(4) {
        out.write_all(&(c.iter().sum::<f32>() / c.len() as f32).to_le_bytes()).unwrap();
    }
}

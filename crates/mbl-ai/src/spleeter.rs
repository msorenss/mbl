//! The voice apart from the backing, the fast way: Spleeter's two-stem network (Deezer, MIT) as
//! exported by sherpa-onnx, one network for the voice and one for the backing.
//!
//! Each network gets the sizes of a spectrogram (STFT 4096/1024, Hann, the lowest 1 024 bins, that
//! is up to 11 kHz) in blocks of 512 frames (11.9 s) and guesses its own part. The voice's share
//! of the two is a mask for the song's spectrogram, as in Spleeter. Above 11 kHz, where the
//! network hears nothing, the mask of the highest bins it does hear is used, so hissing sounds
//! leave with the voice.
//!
//! About fourteen times faster than HTDemucs ([`crate::stems`]) on a Raspberry Pi 5, with a sixth
//! of the memory; more of the voice is left behind.

use crate::stems::{Fft, SAMPLE_RATE, hann};

const NFFT: usize = 4096;
const HOP: usize = NFFT / 4;
const HALF: usize = NFFT / 2;
/// Bins the network hears.
pub const BINS: usize = 1024;
/// Frames per block, fixed by the export.
pub const FRAMES: usize = 512;
/// Two channels as `[2, 1, 512, 1024]`.
pub const LEN: usize = 2 * FRAMES * BINS;
pub const SHAPE: [usize; 4] = [2, 1, FRAMES, BINS];
/// The highest bins, whose mask is used above 11 kHz.
const TOP: usize = BINS / 4;
/// Seconds of sound in one block, for measuring.
pub const BLOCK_SECONDS: f32 = (FRAMES * HOP) as f32 / SAMPLE_RATE as f32;

/// Both networks: a block of spectrogram sizes in, the voice's and the backing's out.
pub trait MaskModel: Send + Sync {
    fn name(&self) -> String;
    fn run(&self, sizes: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String>;
}

/// The vocals of a stereo track at [`SAMPLE_RATE`]. `progress` gets the share done (0–1) after
/// each block and returns false to stop (the result is then an error).
pub fn separate_vocals(
    model: &dyn MaskModel,
    left: &[f32],
    right: &[f32],
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<[Vec<f32>; 2], String> {
    let n = left.len().min(right.len());
    if n == 0 {
        return Err("no sound".into());
    }
    let (fft, window) = (Fft::new(NFFT), hann(NFFT));
    // Frame `t` has its middle at sample `t * HOP`; outside the song it is silent.
    let frames = n.div_ceil(HOP) + 1;
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    let mut weight = vec![0.0f32; n];
    for first in (0..frames).step_by(FRAMES) {
        let count = FRAMES.min(frames - first);
        let mut sizes = vec![0.0f32; LEN];
        let mut spectra = Vec::with_capacity(2 * count);
        for (c, channel) in [left, right].into_iter().enumerate() {
            for t in 0..count {
                let start = (first + t) * HOP;
                let (mut re, mut im) = (vec![0.0f32; NFFT], vec![0.0f32; NFFT]);
                for i in 0..NFFT {
                    if let Some(at) = (start + i).checked_sub(HALF).filter(|at| *at < n) {
                        re[i] = channel[at] * window[i];
                    }
                }
                fft.forward(&mut re, &mut im);
                let row = (c * FRAMES + t) * BINS;
                for (f, size) in sizes[row..row + BINS].iter_mut().enumerate() {
                    *size = re[f].hypot(im[f]);
                }
                spectra.push((re, im));
            }
        }
        let (voice, backing) = model.run(sizes)?;
        if voice.len() != LEN || backing.len() != LEN {
            return Err(format!("the model gave {} values, not {LEN}", voice.len()));
        }
        for (k, (re, im)) in spectra.iter_mut().enumerate() {
            let (c, t) = (k / count, k % count);
            let row = (c * FRAMES + t) * BINS;
            let mask: Vec<f32> = voice[row..row + BINS]
                .iter()
                .zip(&backing[row..row + BINS])
                .map(|(v, b)| (v * v + 5e-11) / (v * v + b * b + 1e-10))
                .collect();
            let high = mask[BINS - TOP..].iter().sum::<f32>() / TOP as f32;
            for f in 0..=HALF {
                let m = mask.get(f).copied().unwrap_or(high);
                re[f] *= m;
                im[f] *= m;
                if (1..HALF).contains(&f) {
                    re[NFFT - f] = re[f];
                    im[NFFT - f] = -im[f];
                }
            }
            fft.inverse(re, im);
            let start = (first + t) * HOP;
            for i in 0..NFFT {
                if let Some(at) = (start + i).checked_sub(HALF).filter(|at| *at < n) {
                    out[c][at] += re[i] * window[i];
                    if c == 0 {
                        weight[at] += window[i] * window[i];
                    }
                }
            }
        }
        if !progress((first + count) as f32 / frames as f32) {
            return Err("stopped".into());
        }
    }
    for channel in &mut out {
        for (v, w) in channel.iter_mut().zip(&weight) {
            *v /= w.max(1e-3);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says the voice is `voice` times as loud as the backing, everywhere.
    struct Share(f32);
    impl MaskModel for Share {
        fn name(&self) -> String {
            "share".into()
        }
        fn run(&self, sizes: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String> {
            assert_eq!(sizes.len(), LEN);
            Ok((vec![self.0; LEN], vec![1.0; LEN]))
        }
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 8) as f32 / 16_777_216.0 - 0.5
            })
            .collect()
    }

    #[test]
    fn a_mask_of_everything_gives_the_song_back_to_its_very_edges() {
        // Longer than one block, and not a whole number of steps.
        let n = FRAMES * HOP + 54_321;
        let (left, right) = (noise(n, 1), noise(n, 2));
        let mut shares = Vec::new();
        let [l, r] = separate_vocals(&Share(1e6), &left, &right, &mut |p| {
            shares.push(p);
            true
        })
        .unwrap();
        assert_eq!((l.len(), r.len(), shares.len()), (n, n, 2));
        assert!((shares[1] - 1.0).abs() < 1e-6);
        let worst = l
            .iter()
            .zip(&left)
            .chain(r.iter().zip(&right))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-3, "worst difference {worst}");
    }

    #[test]
    fn equal_parts_halve_the_song() {
        let song = noise(50_000, 3);
        let [l, _] = separate_vocals(&Share(1.0), &song, &song, &mut |_| true).unwrap();
        let worst = l.iter().zip(&song).map(|(a, b)| (a - b / 2.0).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-3, "worst difference {worst}");
    }

    #[test]
    fn stopping_ends_with_an_error() {
        let song = noise(10_000, 4);
        assert!(separate_vocals(&Share(1.0), &song, &song, &mut |_| false).is_err());
    }
}

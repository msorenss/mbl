//! The voice apart from the backing (karaoke K6) with HTDemucs (Meta's Demucs v4, MIT).
//!
//! The ONNX file holds only the network (`fwd(x, xt)`, the `webnn/stem-separator` export);
//! the steps around it are here, as in Demucs' `htdemucs.py` and `apply.py`:
//!
//! - the track is normalised by the mean and deviation of its mono mix;
//! - it is cut into 7.8 s pieces ([`SEGMENT`]) that overlap by a quarter and are joined with
//!   triangular weights;
//! - each piece goes in twice: as a spectrogram (STFT 4096/1024, Hann, `normalized`, the
//!   Nyquist bin dropped, real and imaginary parts as channels) and as the waveform, both
//!   normalised; the network gives four sources back in both forms, and a source is the
//!   inverse STFT of its spectrogram plus its waveform.
//!
//! Only the vocals (source 3 of drums, bass, other, vocals) are kept: the backing is the mix
//! minus the vocals.

/// The model's sample rate.
pub const SAMPLE_RATE: u32 = 44_100;
/// Samples per piece (7.8 s), fixed by the export.
pub const SEGMENT: usize = 343_980;
const NFFT: usize = 4096;
const HOP: usize = NFFT / 4;
const BINS: usize = NFFT / 2;
/// `ceil(SEGMENT / HOP)`.
const FRAMES: usize = SEGMENT.div_ceil(HOP);
const SOURCES: usize = 4;
const VOCALS: usize = 3;
/// Spectrogram values per channel.
const PLANE: usize = BINS * FRAMES;

/// The input and output sizes of the network, for checks.
pub const X_LEN: usize = 4 * PLANE;
pub const XT_LEN: usize = 2 * SEGMENT;
pub const X_OUT_LEN: usize = SOURCES * 4 * PLANE;
pub const XT_OUT_LEN: usize = SOURCES * 2 * SEGMENT;
/// `x` is `[1, 4, 2048, 336]`, `xt` `[1, 2, 343980]`.
pub const X_SHAPE: [usize; 4] = [1, 4, BINS, FRAMES];
pub const XT_SHAPE: [usize; 3] = [1, 2, SEGMENT];

/// The network: `x` `[1, 4, 2048, 336]` and `xt` `[1, 2, 343980]` in, `x_out`
/// `[1, 16, 2048, 336]` and `xt_out` `[1, 8, 343980]` out.
pub trait StemModel: Send + Sync {
    /// For the log and the AI page, e.g. `onnx-directml(htdemucs_fwd.onnx)`.
    fn name(&self) -> String;
    fn uses_gpu(&self) -> bool;
    fn run(&self, x: Vec<f32>, xt: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String>;
}

/// A complex FFT of a fixed power-of-two size.
pub(crate) struct Fft {
    n: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<usize>,
}

impl Fft {
    pub(crate) fn new(n: usize) -> Self {
        debug_assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let (cos, sin) = (0..n / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .unzip();
        let rev = (0..n).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        Self { n, cos, sin, rev }
    }

    pub(crate) fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut size = 2;
        while size <= n {
            let half = size / 2;
            let step = n / size;
            for start in (0..n).step_by(size) {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            size *= 2;
        }
    }

    /// The inverse, with the `1 / n` scale.
    pub(crate) fn inverse(&self, re: &mut [f32], im: &mut [f32]) {
        for v in im.iter_mut() {
            *v = -*v;
        }
        self.forward(re, im);
        let scale = 1.0 / self.n as f32;
        for (r, i) in re.iter_mut().zip(im.iter_mut()) {
            *r *= scale;
            *i = -*i * scale;
        }
    }
}

/// `torch.hann_window(n)` (periodic).
pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()) as f32)
        .collect()
}

/// Reflect padding as `F.pad(..., mode="reflect")` (the edge sample is not repeated).
fn reflect_pad(x: &[f32], left: usize, right: usize) -> Vec<f32> {
    let n = x.len();
    let mut out = Vec::with_capacity(left + n + right);
    out.extend((1..=left).rev().map(|i| x[i.min(n - 1)]));
    out.extend_from_slice(x);
    out.extend((0..right).map(|i| x[n.saturating_sub(2 + i)]));
    out
}

/// The STFT steps shared by every piece.
struct Spectral {
    fft: Fft,
    window: Vec<f32>,
}

impl Spectral {
    fn new() -> Self {
        Self { fft: Fft::new(NFFT), window: hann(NFFT) }
    }

    /// `HTDemucs._spec` of one channel of a piece: `[BINS][FRAMES]` real and imaginary parts.
    fn spec(&self, piece: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let pad = HOP / 2 * 3;
        let padded = reflect_pad(piece, pad, pad + FRAMES * HOP - piece.len());
        // `torch.stft(center=True, pad_mode="reflect")`.
        let x = reflect_pad(&padded, NFFT / 2, NFFT / 2);
        let norm = 1.0 / (NFFT as f32).sqrt();
        let (mut out_re, mut out_im) = (vec![0.0; PLANE], vec![0.0; PLANE]);
        let (mut re, mut im) = (vec![0.0; NFFT], vec![0.0; NFFT]);
        for t in 0..FRAMES {
            // Frames 0 and 1 of the STFT are dropped (`z[..., 2: 2 + le]`).
            let start = (t + 2) * HOP;
            for i in 0..NFFT {
                re[i] = x[start + i] * self.window[i];
                im[i] = 0.0;
            }
            self.fft.forward(&mut re, &mut im);
            for f in 0..BINS {
                out_re[f * FRAMES + t] = re[f] * norm;
                out_im[f * FRAMES + t] = im[f] * norm;
            }
        }
        (out_re, out_im)
    }

    /// `HTDemucs._ispec` back to `SEGMENT` samples.
    fn ispec(&self, z_re: &[f32], z_im: &[f32]) -> Vec<f32> {
        let pad = HOP / 2 * 3;
        let frames = FRAMES + 4;
        let length = HOP * SEGMENT.div_ceil(HOP) + 2 * pad;
        let full = (frames - 1) * HOP + NFFT;
        let mut ola = vec![0.0f32; full];
        let mut env = vec![0.0f32; full];
        let scale = (NFFT as f32).sqrt();
        let (mut re, mut im) = (vec![0.0; NFFT], vec![0.0; NFFT]);
        for t in 0..frames {
            re.fill(0.0);
            im.fill(0.0);
            // Two empty frames on each side; the Nyquist bin is empty too.
            if (2..2 + FRAMES).contains(&t) {
                let src = t - 2;
                for f in 0..BINS {
                    re[f] = z_re[f * FRAMES + src] * scale;
                    im[f] = z_im[f * FRAMES + src] * scale;
                }
                // `istft` of a one-sided spectrum: the DC bin's imaginary part is dropped.
                im[0] = 0.0;
                for f in 1..BINS {
                    re[NFFT - f] = re[f];
                    im[NFFT - f] = -im[f];
                }
            }
            self.fft.inverse(&mut re, &mut im);
            let at = t * HOP;
            for i in 0..NFFT {
                ola[at + i] += re[i] * self.window[i];
                env[at + i] += self.window[i] * self.window[i];
            }
        }
        // `center=True` starts at NFFT / 2; then `x[..., pad: pad + length]`.
        let start = NFFT / 2 + pad;
        (start..start + SEGMENT)
            .map(|i| if i < length + NFFT / 2 && env[i] > 1e-11 { ola[i] / env[i] } else { 0.0 })
            .collect()
    }
}

/// Mean and unbiased deviation, as `torch.std`.
fn mean_std(values: &[f32]) -> (f32, f32) {
    let n = values.len().max(2) as f64;
    let mean = values.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
    let var = values.iter().map(|v| (f64::from(*v) - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean as f32, var.sqrt() as f32)
}

/// One piece (two channels of `SEGMENT` samples) through the network: its vocals.
fn vocals_of_piece(
    model: &dyn StemModel,
    spectral: &Spectral,
    piece: [&[f32]; 2],
) -> Result<[Vec<f32>; 2], String> {
    let mut x = Vec::with_capacity(X_LEN);
    for channel in piece {
        let (re, im) = spectral.spec(channel);
        x.extend_from_slice(&re);
        x.extend_from_slice(&im);
    }
    let (mean, std) = mean_std(&x);
    for v in &mut x {
        *v = (*v - mean) / (1e-5 + std);
    }
    let mut xt = Vec::with_capacity(XT_LEN);
    xt.extend_from_slice(piece[0]);
    xt.extend_from_slice(piece[1]);
    let (meant, stdt) = mean_std(&xt);
    for v in &mut xt {
        *v = (*v - meant) / (1e-5 + stdt);
    }
    let (x_out, xt_out) = model.run(x, xt)?;
    if x_out.len() != X_OUT_LEN || xt_out.len() != XT_OUT_LEN {
        return Err(format!(
            "the model gave {} and {} values, not {X_OUT_LEN} and {XT_OUT_LEN}",
            x_out.len(),
            xt_out.len()
        ));
    }
    let mut out: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
    for (c, channel) in out.iter_mut().enumerate() {
        let plane = |k: usize| {
            let at = (VOCALS * 4 + c * 2 + k) * PLANE;
            x_out[at..at + PLANE].iter().map(|v| v * std + mean).collect::<Vec<f32>>()
        };
        let mut wave = spectral.ispec(&plane(0), &plane(1));
        let at = (VOCALS * 2 + c) * SEGMENT;
        for (w, t) in wave.iter_mut().zip(&xt_out[at..at + SEGMENT]) {
            *w += t * stdt + meant;
        }
        *channel = wave;
    }
    Ok(out)
}

/// The vocals of a stereo track at [`SAMPLE_RATE`]. `progress` gets the share done (0–1) after
/// each piece and returns false to stop (the result is then an error).
pub fn separate_vocals(
    model: &dyn StemModel,
    left: &[f32],
    right: &[f32],
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<[Vec<f32>; 2], String> {
    let n = left.len().min(right.len());
    if n == 0 {
        return Err("no sound".into());
    }
    // `Separator.separate_tensor`: one mean and deviation for the whole track, from its mono mix.
    let mono: Vec<f32> = left.iter().zip(right).map(|(l, r)| (l + r) / 2.0).collect();
    let (mean, std) = mean_std(&mono);
    let std = std + 1e-8;
    drop(mono);
    let norm = |x: &[f32]| x[..n].iter().map(|v| (v - mean) / std).collect::<Vec<f32>>();
    let channels = [norm(left), norm(right)];
    // `apply_model`: overlap 0.25, a triangle peaking at 1 in the middle.
    let stride = SEGMENT * 3 / 4;
    let half = SEGMENT / 2;
    let weight: Vec<f32> =
        (1..=half).chain((1..=SEGMENT - half).rev()).map(|w| w as f32 / half as f32).collect();
    let spectral = Spectral::new();
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    let mut sum = vec![0.0f32; n];
    let mut piece = [vec![0.0f32; SEGMENT], vec![0.0f32; SEGMENT]];
    let mut offset = 0;
    while offset < n {
        let len = SEGMENT.min(n - offset);
        for (p, ch) in piece.iter_mut().zip(&channels) {
            p.fill(0.0);
            p[..len].copy_from_slice(&ch[offset..offset + len]);
        }
        let vocals = vocals_of_piece(model, &spectral, [&piece[0], &piece[1]])?;
        for (o, v) in out.iter_mut().zip(&vocals) {
            for i in 0..len {
                o[offset + i] += weight[i] * v[i];
            }
        }
        for i in 0..len {
            sum[offset + i] += weight[i];
        }
        offset += stride;
        if !progress((offset.min(n)) as f32 / n as f32) {
            return Err("stopped".into());
        }
    }
    for o in &mut out {
        for (v, s) in o.iter_mut().zip(&sum) {
            *v = *v / s.max(1e-8) * std + mean;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, hz: f32, phase: f32) -> Vec<f32> {
        (0..n)
            .map(|i| {
                0.3 * (2.0 * std::f32::consts::PI * hz * i as f32 / SAMPLE_RATE as f32 + phase)
                    .sin()
                    + 0.1 * (i as f32 * 0.37).sin()
            })
            .collect()
    }

    #[test]
    fn fft_matches_a_slow_dft() {
        let n = 16;
        let fft = Fft::new(n);
        let input: Vec<f32> = (0..n).map(|i| ((i * 7 % 5) as f32) - 2.0).collect();
        let (mut re, mut im) = (input.clone(), vec![0.0; n]);
        fft.forward(&mut re, &mut im);
        for k in 0..n {
            let (mut r, mut i) = (0.0f64, 0.0f64);
            for (t, x) in input.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                r += f64::from(*x) * a.cos();
                i += f64::from(*x) * a.sin();
            }
            assert!((f64::from(re[k]) - r).abs() < 1e-4 && (f64::from(im[k]) - i).abs() < 1e-4);
        }
        fft.inverse(&mut re, &mut im);
        for (a, b) in re.iter().zip(&input) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn reflect_padding_skips_the_edge() {
        assert_eq!(
            reflect_pad(&[1.0, 2.0, 3.0, 4.0], 2, 2),
            vec![3.0, 2.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0]
        );
    }

    #[test]
    fn spectrogram_and_back_give_the_piece() {
        let spectral = Spectral::new();
        let piece = tone(SEGMENT, 440.0, 0.0);
        let (re, im) = spectral.spec(&piece);
        let back = spectral.ispec(&re, &im);
        // As in Demucs, the two frames dropped at each end leave the outer 1.5k samples
        // weaker; the triangular weights hide them when pieces are joined.
        let edge = HOP / 2 * 3;
        let worst = piece[edge..SEGMENT - edge]
            .iter()
            .zip(&back[edge..SEGMENT - edge])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-3, "worst difference {worst}");
    }

    /// Hands the input back as every source, so vocals = spectrogram part + waveform part
    /// = twice the piece.
    struct Echo;
    impl StemModel for Echo {
        fn name(&self) -> String {
            "echo".into()
        }
        fn uses_gpu(&self) -> bool {
            false
        }
        fn run(&self, x: Vec<f32>, xt: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String> {
            assert_eq!((x.len(), xt.len()), (X_LEN, XT_LEN));
            Ok((x.repeat(SOURCES), xt.repeat(SOURCES)))
        }
    }

    #[test]
    fn pieces_are_joined_back_into_the_whole_track() {
        // Longer than two pieces, so overlaps and a short last piece are covered.
        let n = SEGMENT * 2 + 12_345;
        let (left, right) = (tone(n, 330.0, 0.0), tone(n, 220.0, 1.0));
        let mut calls = Vec::new();
        let [l, r] = separate_vocals(&Echo, &left, &right, &mut |p| {
            calls.push(p);
            true
        })
        .unwrap();
        assert_eq!(calls.len(), 3);
        assert!((calls[2] - 1.0).abs() < 1e-6);
        let mean = left.iter().zip(&right).map(|(a, b)| (a + b) / 2.0).sum::<f32>() / n as f32;
        // The track's own first and last 1.5k samples are the edges of a single piece.
        let inner = HOP / 2 * 3..n - HOP / 2 * 3;
        let worst = l[inner.clone()]
            .iter()
            .zip(&left[inner.clone()])
            .chain(r[inner.clone()].iter().zip(&right[inner]))
            .map(|(v, x)| (v - (2.0 * x - mean)).abs())
            .fold(0.0, f32::max);
        assert!(worst < 2e-3, "worst difference {worst}");
    }

    #[test]
    fn stopping_ends_with_an_error() {
        let n = SEGMENT * 2;
        let x = tone(n, 330.0, 0.0);
        assert!(separate_vocals(&Echo, &x, &x, &mut |_| false).is_err());
    }
}
